//! Uranus services whose box `.env` lives in 1Password (`uranus · <name>
//! .env` Documents, listed in `~/.config/env2op/uranus.json`). The box
//! refuses a hand-edited `.env`, so editing the document here and running
//! `deploy --up <name>` is the supported way to change one.

use serde::Serialize;
use std::collections::HashMap;
use std::io::{BufRead, BufReader};
use std::path::PathBuf;
use std::process::{Command, Stdio};
use tars_core::onepassword::manifest::load_uranus;
use tars_core::onepassword::{SecretBytes, SecretValue};
use tauri::{AppHandle, Emitter};

use super::onepassword::{check_item_id, invalidate_uranus_doc, uranus_refs, with_op};

#[derive(Debug, Clone, Serialize)]
pub struct UranusService {
    pub name: String,
    pub doc_id: String,
    pub title: String,
    /// When the document last changed in 1Password.
    pub updated_at: Option<String>,
    pub imported: String,
}

#[derive(Debug, Clone, Serialize)]
pub struct ReferencedItem {
    pub id: String,
    /// Item title, or None when the item no longer exists.
    pub title: Option<String>,
}

fn valid_name(name: &str) -> bool {
    !name.is_empty()
        && name
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '_' | '.' | '-'))
}

fn doc_for(name: &str) -> Result<String, String> {
    if !valid_name(name) {
        return Err(format!("Bad service name {name:?}"));
    }
    let doc = load_uranus()?
        .remove(name)
        .map(|e| e.doc)
        .ok_or_else(|| format!("{name} is not in ~/.config/env2op/uranus.json"))?;
    check_item_id(&doc)?;
    Ok(doc)
}

#[tauri::command]
pub async fn list_uranus_services() -> Result<Vec<UranusService>, String> {
    let registry = load_uranus()?;
    if registry.is_empty() {
        return Ok(Vec::new());
    }
    with_op(move |op| {
        let docs: HashMap<String, String> = op
            .list_items(&["uranus"], &["Document"])
            .map_err(|e| e.to_string())?
            .into_iter()
            .map(|d| (d.id, d.updated_at))
            .collect();
        Ok(registry
            .into_iter()
            .map(|(name, e)| UranusService {
                updated_at: docs.get(&e.doc).cloned(),
                name,
                doc_id: e.doc,
                title: e.title,
                imported: e.imported,
            })
            .collect())
    })
    .await
}

/// For each service, the 1Password items its document references.
#[tauri::command]
pub async fn uranus_references() -> Result<HashMap<String, Vec<ReferencedItem>>, String> {
    with_op(|op| {
        let refs = uranus_refs(op)?;
        let titles: HashMap<String, String> = op
            .list_items(&[], &["API Credential"])
            .map_err(|e| e.to_string())?
            .into_iter()
            .map(|i| (i.id, i.title))
            .collect();
        Ok(refs
            .into_iter()
            .map(|(name, ids)| {
                let items = ids
                    .into_iter()
                    .map(|id| ReferencedItem {
                        title: titles.get(&id).cloned(),
                        id,
                    })
                    .collect();
                (name, items)
            })
            .collect())
    })
    .await
}

/// One variable in a service's `.env`, without its value.
#[derive(Debug, Clone, Serialize)]
pub struct UranusEnvVariable {
    pub variable: String,
    /// 1-based line in the document.
    pub line: usize,
    /// `reference` (a `{{ op://... }}` provider key), `value` or `empty`.
    pub kind: &'static str,
    pub item_id: Option<String>,
    /// Title of the referenced item; None when it no longer exists.
    pub item_title: Option<String>,
}

/// Variable names and kinds in `.env` text; values are not kept.
fn parse_env_variables(text: &str) -> Vec<UranusEnvVariable> {
    let mut rows = Vec::new();
    for (i, raw) in text.lines().enumerate() {
        let line = tars_core::onepassword::template::parse_line(raw);
        let Some(variable) = line.key() else {
            continue;
        };
        let value = raw.split_once('=').map_or("", |(_, v)| v.trim());
        let item_id = super::onepassword::referenced_items(value)
            .into_iter()
            .next();
        let kind = if item_id.is_some() {
            "reference"
        } else if value.trim_matches(|c| c == '"' || c == '\'').is_empty() {
            "empty"
        } else {
            "value"
        };
        rows.push(UranusEnvVariable {
            variable: variable.to_string(),
            line: i + 1,
            kind,
            item_id,
            item_title: None,
        });
    }
    rows
}

/// The variables in a service's `.env` and what each one is. Reads the
/// document in the backend and returns names only.
#[tauri::command]
pub async fn uranus_env_variables(name: String) -> Result<Vec<UranusEnvVariable>, String> {
    let doc = doc_for(&name)?;
    with_op(move |op| {
        let bytes = op.document_get(&doc).map_err(|e| e.to_string())?;
        let mut rows = parse_env_variables(&String::from_utf8_lossy(bytes.expose()));
        let ids: Vec<String> = rows
            .iter()
            .filter_map(|r| r.item_id.clone())
            .collect::<std::collections::BTreeSet<_>>()
            .into_iter()
            .collect();
        if !ids.is_empty() {
            let (found, _) = op.items_meta(&ids).map_err(|e| e.to_string())?;
            for r in &mut rows {
                r.item_title = r
                    .item_id
                    .as_ref()
                    .and_then(|id| found.iter().find(|m| &m.id == id))
                    .map(|m| m.title.clone());
            }
        }
        Ok(rows)
    })
    .await
}

/// The document's text, for editing on the user's own screen. Provider keys
/// inside it stay `{{ op://... }}` references.
#[tauri::command]
pub async fn reveal_uranus_env(name: String) -> Result<SecretValue, String> {
    let doc = doc_for(&name)?;
    with_op(move |op| {
        op.document_get(&doc)
            .map_err(|e| e.to_string())?
            .into_text()
            .ok_or_else(|| format!("{name}'s .env is not UTF-8"))
    })
    .await
}

/// Replace the document's content.
#[tauri::command]
pub async fn save_uranus_env(name: String, content: String) -> Result<(), String> {
    let doc = doc_for(&name)?;
    if content.contains('\0') {
        return Err("The .env contains a NUL byte".to_string());
    }
    with_op(move |op| {
        op.document_edit(&doc, &SecretBytes::new(content.into_bytes()))
            .map_err(|e| e.to_string())?;
        invalidate_uranus_doc(&doc);
        Ok(())
    })
    .await
}

#[derive(Debug, Clone, Serialize)]
struct DeployLine {
    name: String,
    stream: &'static str,
    line: String,
}

#[derive(Debug, Clone, Serialize)]
pub struct DeployResult {
    pub success: bool,
    pub exit_code: Option<i32>,
}

fn find_deploy() -> Option<PathBuf> {
    let home = dirs::home_dir()?;
    [home.join("bin/deploy"), home.join(".local/bin/deploy")]
        .into_iter()
        .find(|p| p.is_file())
}

/// Run `deploy --up <name>`: the env document is resolved on this Mac and
/// sent to the box, then the service restarts. Output streams as
/// `uranus-deploy` events (`{name, stream, line}`).
#[tauri::command]
pub async fn deploy_uranus_env(app: AppHandle, name: String) -> Result<DeployResult, String> {
    doc_for(&name)?;
    let deploy = find_deploy().ok_or("~/bin/deploy not found")?;
    tokio::task::spawn_blocking(move || {
        let home = dirs::home_dir().unwrap_or_default();
        let path = format!(
            "{}:/opt/homebrew/bin:/usr/local/bin:/usr/bin:/bin:/usr/sbin:/sbin:{}",
            home.join("bin").display(),
            std::env::var("PATH").unwrap_or_default()
        );
        let mut child = Command::new(&deploy)
            .args(["--up", &name])
            .env("PATH", path)
            // deploy runs op itself; same macOS workaround as every op call.
            .env(
                tars_core::onepassword::cli::FORCE_APP_INTEGRATION.0,
                tars_core::onepassword::cli::FORCE_APP_INTEGRATION.1,
            )
            .env_remove("OP_SERVICE_ACCOUNT_TOKEN")
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .map_err(|e| format!("Failed to run deploy: {e}"))?;
        let stdout = child.stdout.take();
        let stderr = child.stderr.take();
        let pump = |reader: Option<Box<dyn std::io::Read + Send>>, stream: &'static str| {
            let app = app.clone();
            let name = name.clone();
            std::thread::spawn(move || {
                if let Some(r) = reader {
                    for line in BufReader::new(r).lines().map_while(Result::ok) {
                        let _ = app.emit(
                            "uranus-deploy",
                            DeployLine {
                                name: name.clone(),
                                stream,
                                line,
                            },
                        );
                    }
                }
            })
        };
        let out = pump(
            stdout.map(|s| Box::new(s) as Box<dyn std::io::Read + Send>),
            "stdout",
        );
        let err = pump(
            stderr.map(|s| Box::new(s) as Box<dyn std::io::Read + Send>),
            "stderr",
        );
        let status = child
            .wait()
            .map_err(|e| format!("deploy did not finish: {e}"))?;
        let _ = out.join();
        let _ = err.join();
        Ok(DeployResult {
            success: status.success(),
            exit_code: status.code(),
        })
    })
    .await
    .map_err(|e| format!("Task failed: {e}"))?
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn env_variables_keep_names_and_kinds_only() {
        let rows = parse_env_variables(
            "# box\nexport API_KEY=\"{{ op://Dev/abc123/credential }}\"\nDB=postgres://secret\nEMPTY=\nQ=''\n",
        );
        let got: Vec<(&str, &str, Option<&str>)> = rows
            .iter()
            .map(|r| (r.variable.as_str(), r.kind, r.item_id.as_deref()))
            .collect();
        assert_eq!(
            got,
            vec![
                ("API_KEY", "reference", Some("abc123")),
                ("DB", "value", None),
                ("EMPTY", "empty", None),
                ("Q", "empty", None),
            ]
        );
        assert!(!serde_json::to_string(&rows).unwrap().contains("secret"));
    }
}
