//! Project metadata and secrets Tauri commands

use crate::state::AppState;
use serde::{Deserialize, Serialize};
use std::fmt;
use tars_core::onepassword::{self as onepw, FullItem, ItemMeta, Op, SecretValue};
use tars_core::storage::metadata::ProjectMetadata;
use tars_core::storage::MetadataStore;
use tauri::State;

use super::onepassword::{ensure_project_item, find_project_item, project_repo, with_op};

use std::collections::HashMap;

// ── Metadata commands ──────────────────────────────────────────────

/// Get project metadata
#[tauri::command]
pub async fn get_project_metadata(
    project_id: String,
    state: State<'_, AppState>,
) -> Result<Option<ProjectMetadata>, String> {
    let uuid = uuid::Uuid::parse_str(&project_id).map_err(|e| format!("Invalid UUID: {e}"))?;

    state.with_db(|db| {
        let store = MetadataStore::new(db.connection());
        store
            .get(uuid)
            .map_err(|e| format!("Failed to get metadata: {e}"))
    })
}

/// Save project metadata
#[tauri::command]
pub async fn save_project_metadata(
    project_id: String,
    metadata: ProjectMetadata,
    state: State<'_, AppState>,
) -> Result<(), String> {
    let uuid = uuid::Uuid::parse_str(&project_id).map_err(|e| format!("Invalid UUID: {e}"))?;

    state.with_db(|db| {
        let store = MetadataStore::new(db.connection());
        store
            .save(uuid, &metadata)
            .map_err(|e| format!("Failed to save metadata: {e}"))
    })
}

/// Get categories for all projects: path → "Apps" | "Websites" | "Tools"
#[tauri::command]
pub async fn get_project_categories(
    state: State<'_, AppState>,
) -> Result<HashMap<String, String>, String> {
    state.with_db(|db| {
        let project_store = tars_core::storage::projects::ProjectStore::new(db.connection());
        let meta_store = MetadataStore::new(db.connection());
        let projects = project_store
            .list()
            .map_err(|e| format!("Failed to list projects: {e}"))?;

        let mut result = HashMap::new();
        for proj in projects {
            let category = match meta_store.get(proj.id) {
                Ok(Some(meta)) => {
                    let has_app = meta
                        .platforms
                        .iter()
                        .any(|p| p == "iOS" || p == "Android" || p == "macOS");
                    let has_web = meta.platforms.iter().any(|p| p == "Web");
                    if has_app {
                        "Apps"
                    } else if has_web {
                        "Websites"
                    } else {
                        "Tools"
                    }
                }
                _ => "Tools",
            };
            result.insert(proj.path.display().to_string(), category.to_string());
        }
        Ok(result)
    })
}

/// Fetch description from a GitHub repo URL using the `gh` CLI (supports private repos)
#[tauri::command]
pub async fn fetch_github_description(github_url: String) -> Result<Option<String>, String> {
    // Parse owner/repo from URL like https://github.com/owner/repo
    let path = github_url
        .trim_end_matches('/')
        .strip_prefix("https://github.com/")
        .or_else(|| {
            github_url
                .trim_end_matches('/')
                .strip_prefix("http://github.com/")
        })
        .ok_or_else(|| "Not a GitHub URL".to_string())?;

    let parts: Vec<&str> = path.splitn(3, '/').collect();
    if parts.len() < 2 {
        return Err("Could not parse owner/repo from URL".to_string());
    }
    let (owner, repo) = (parts[0], parts[1]);
    let nwo = format!("{owner}/{repo}");

    let nwo_clone = nwo.clone();
    let output = tokio::task::spawn_blocking(move || {
        std::process::Command::new("gh")
            .args([
                "repo",
                "view",
                &nwo_clone,
                "--json",
                "description",
                "-q",
                ".description",
            ])
            .output()
    })
    .await
    .map_err(|e| format!("Task failed: {e}"))?
    .map_err(|e| format!("Failed to run gh CLI: {e}"))?;

    if !output.status.success() {
        let stderr = String::from_utf8_lossy(&output.stderr);
        return Err(format!("gh repo view failed: {stderr}"));
    }

    let desc = String::from_utf8_lossy(&output.stdout).trim().to_string();
    if desc.is_empty() {
        Ok(None)
    } else {
        Ok(Some(desc))
    }
}

// ── Secrets commands ───────────────────────────────────────────────
//
// A project's secrets are fields in its 1Password Secure Note (env2op's
// project item, titled after the repo), in section `tars`. Each secret is a
// concealed field `tars__<slug>` labelled with its name, plus optional
// `<id>__url` and `<id>__notes` fields.

const SECTION_ID: &str = "tars";
const SECTION_LABEL: &str = "tars";

/// A secret, without its value.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SecretSummaryResponse {
    /// Field id in the project item.
    pub id: String,
    pub name: String,
    pub has_url: bool,
    pub has_notes: bool,
    /// `op://Dev/<item>/tars/<field id>`
    pub reference: String,
}

/// A field env2op imported from one of the repo's env files.
#[derive(Debug, Clone, Serialize)]
pub struct NoteFieldResponse {
    pub id: String,
    /// The variable name.
    pub name: String,
    /// `op://Dev/<item>/<section>/<name>`, as the env templates use it.
    pub reference: String,
}

/// One section of the project's Secure Note other than `tars`.
#[derive(Debug, Clone, Serialize)]
pub struct NoteSectionResponse {
    pub id: String,
    /// The env file it came from (e.g. `apps/api/.dev.vars`), or `common`.
    pub label: String,
    pub fields: Vec<NoteFieldResponse>,
}

#[derive(Debug, Clone, Serialize)]
pub struct ProjectSecretsResponse {
    /// The project's Secure Note, once it exists.
    pub item_id: Option<String>,
    pub item_title: Option<String>,
    /// Secrets added in TARS (section `tars`); editable here.
    pub secrets: Vec<SecretSummaryResponse>,
    /// Values imported from the repo's env files; edited from the
    /// Environment panel.
    pub env_sections: Vec<NoteSectionResponse>,
    /// This project's secrets still in TARS's old store (not yet moved).
    pub legacy_count: usize,
}

/// A revealed secret. Returned only by `get_project_secret`.
#[derive(Debug, Clone, Serialize)]
pub struct RevealedSecretResponse {
    pub id: String,
    pub name: String,
    pub key: SecretValue,
    pub url: SecretValue,
    pub notes: SecretValue,
}

/// Input for saving/updating a secret. `Deserialize` only; `Debug` redacts.
#[derive(Clone, Deserialize)]
pub struct SecretInputPayload {
    pub name: String,
    pub key: String,
    pub url: String,
    pub notes: String,
}

impl fmt::Debug for SecretInputPayload {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("SecretInputPayload")
            .field("name", &self.name)
            .field("key", &"<redacted>")
            .finish_non_exhaustive()
    }
}

fn is_companion(id: &str) -> bool {
    id.ends_with("__url") || id.ends_with("__notes")
}

fn secret_summaries(op: &Op, meta: &ItemMeta) -> Vec<SecretSummaryResponse> {
    meta.fields
        .iter()
        .filter(|f| f.section_id() == Some(SECTION_ID) && !is_companion(&f.id))
        .map(|f| SecretSummaryResponse {
            id: f.id.clone(),
            name: f.label.clone(),
            has_url: meta.fields.iter().any(|c| c.id == format!("{}__url", f.id)),
            has_notes: meta
                .fields
                .iter()
                .any(|c| c.id == format!("{}__notes", f.id)),
            // The field id, not the editable label, so renaming keeps it working.
            reference: format!("op://{}/{}/{SECTION_ID}/{}", op.vault(), meta.id, f.id),
        })
        .collect()
}

fn env_sections(op: &Op, meta: &ItemMeta) -> Vec<NoteSectionResponse> {
    meta.sections
        .iter()
        .filter(|sec| sec.id != SECTION_ID)
        .map(|sec| NoteSectionResponse {
            id: sec.id.clone(),
            label: sec.label.clone(),
            fields: meta
                .fields
                .iter()
                .filter(|f| f.section_id() == Some(sec.id.as_str()))
                .map(|f| NoteFieldResponse {
                    id: f.id.clone(),
                    name: f.label.clone(),
                    reference: format!("op://{}/{}/{}/{}", op.vault(), meta.id, sec.id, f.label),
                })
                .collect(),
        })
        .filter(|sec| !sec.fields.is_empty())
        .collect()
}

fn validate_secret_name(name: &str) -> Result<String, String> {
    let name = name.trim();
    if name.is_empty() {
        return Err("Secret name is required".to_string());
    }
    if name.chars().count() > 100 || name.contains(['/', '\0', '\n']) {
        return Err(
            "Secret name must be under 100 characters, without / or line breaks".to_string(),
        );
    }
    Ok(name.to_string())
}

/// Set (or add, or drop when empty) a secret's companion field.
fn set_companion(
    item: &mut FullItem,
    primary: &str,
    suffix: &str,
    label: &str,
    kind: &str,
    value: &str,
) {
    let id = format!("{primary}__{suffix}");
    if value.is_empty() {
        item.remove_fields(&[id.as_str()]);
    } else if !item.set_field_value(&id, &SecretValue::new(value)) {
        item.push_field(
            &id,
            label,
            kind,
            Some((SECTION_ID, SECTION_LABEL)),
            &SecretValue::new(value),
        );
    } else {
        item.set_field_label(&id, label);
    }
}

fn name_taken(meta: &ItemMeta, name: &str, except: Option<&str>) -> bool {
    meta.fields.iter().any(|f| {
        f.section_id() == Some(SECTION_ID)
            && !is_companion(&f.id)
            && Some(f.id.as_str()) != except
            && f.label.eq_ignore_ascii_case(name)
    })
}

/// The project's secrets (names only).
#[tauri::command]
pub async fn list_project_secrets(
    project_id: String,
    state: State<'_, AppState>,
) -> Result<ProjectSecretsResponse, String> {
    let (repo, _) = project_repo(&state, &project_id)?;
    let legacy_count = state.with_db(|db| {
        tars_core::secrets_migration::legacy_project_secret_count(db.connection(), &project_id)
            .map_err(|e| e.to_string())
    })?;
    with_op(move |op| {
        Ok(match find_project_item(op, &repo)? {
            Some(meta) => ProjectSecretsResponse {
                item_id: Some(meta.id.clone()),
                item_title: Some(meta.title.clone()),
                secrets: secret_summaries(op, &meta),
                env_sections: env_sections(op, &meta),
                legacy_count,
            },
            None => ProjectSecretsResponse {
                item_id: None,
                item_title: None,
                secrets: Vec::new(),
                env_sections: Vec::new(),
                legacy_count,
            },
        })
    })
    .await
}

/// Reveal one secret, or one imported env value (any field of the project's
/// note): an explicit, per-field read.
#[tauri::command]
pub async fn get_project_secret(
    project_id: String,
    secret_id: String,
    state: State<'_, AppState>,
) -> Result<RevealedSecretResponse, String> {
    let (repo, _) = project_repo(&state, &project_id)?;
    with_op(move |op| {
        let meta = find_project_item(op, &repo)?.ok_or("This project has no secrets yet")?;
        let item = op.item_full(&meta.id).map_err(|e| e.to_string())?;
        let field = meta
            .fields
            .iter()
            .find(|f| f.id == secret_id && f.section.is_some())
            .ok_or_else(|| format!("Secret not found: {secret_id}"))?;
        let empty = || SecretValue::new("");
        Ok(RevealedSecretResponse {
            id: field.id.clone(),
            name: field.label.clone(),
            key: item.field_value(&field.id).unwrap_or_else(empty),
            url: item
                .field_value(&format!("{}__url", field.id))
                .unwrap_or_else(empty),
            notes: item
                .field_value(&format!("{}__notes", field.id))
                .unwrap_or_else(empty),
        })
    })
    .await
}

/// Add a secret to the project's Secure Note (created on first use).
#[tauri::command]
pub async fn save_project_secret(
    project_id: String,
    input: SecretInputPayload,
    state: State<'_, AppState>,
) -> Result<SecretSummaryResponse, String> {
    let (repo, _) = project_repo(&state, &project_id)?;
    let name = validate_secret_name(&input.name)?;
    with_op(move |op| {
        let meta = ensure_project_item(op, &repo)?;
        if name_taken(&meta, &name, None) {
            return Err(format!("A secret named \"{name}\" already exists"));
        }
        let mut id = format!("{SECTION_ID}__{}", onepw::slug(&name));
        let mut n = 2;
        while meta.fields.iter().any(|f| f.id == id) {
            id = format!("{SECTION_ID}__{}_{n}", onepw::slug(&name));
            n += 1;
        }
        let mut item = op.item_full(&meta.id).map_err(|e| e.to_string())?;
        item.ensure_section(SECTION_ID, SECTION_LABEL);
        item.push_field(
            &id,
            &name,
            "CONCEALED",
            Some((SECTION_ID, SECTION_LABEL)),
            &SecretValue::new(input.key),
        );
        set_companion(
            &mut item,
            &id,
            "url",
            &format!("{name} URL"),
            "URL",
            &input.url,
        );
        set_companion(
            &mut item,
            &id,
            "notes",
            &format!("{name} notes"),
            "STRING",
            &input.notes,
        );
        let edited = op.edit_item(&meta.id, &item).map_err(|e| e.to_string())?;
        secret_summaries(op, &edited)
            .into_iter()
            .find(|s| s.id == id)
            .ok_or_else(|| "1Password did not keep the new field".to_string())
    })
    .await
}

/// Update a secret's name, value, URL and notes.
#[tauri::command]
pub async fn update_project_secret(
    project_id: String,
    secret_id: String,
    input: SecretInputPayload,
    state: State<'_, AppState>,
) -> Result<SecretSummaryResponse, String> {
    let (repo, _) = project_repo(&state, &project_id)?;
    let name = validate_secret_name(&input.name)?;
    with_op(move |op| {
        let meta = find_project_item(op, &repo)?.ok_or("This project has no secrets yet")?;
        if !meta
            .fields
            .iter()
            .any(|f| f.id == secret_id && f.section_id() == Some(SECTION_ID))
        {
            return Err(format!("Secret not found: {secret_id}"));
        }
        if name_taken(&meta, &name, Some(&secret_id)) {
            return Err(format!("A secret named \"{name}\" already exists"));
        }
        let mut item = op.item_full(&meta.id).map_err(|e| e.to_string())?;
        item.set_field_value(&secret_id, &SecretValue::new(input.key));
        item.set_field_label(&secret_id, &name);
        set_companion(
            &mut item,
            &secret_id,
            "url",
            &format!("{name} URL"),
            "URL",
            &input.url,
        );
        set_companion(
            &mut item,
            &secret_id,
            "notes",
            &format!("{name} notes"),
            "STRING",
            &input.notes,
        );
        let edited = op.edit_item(&meta.id, &item).map_err(|e| e.to_string())?;
        secret_summaries(op, &edited)
            .into_iter()
            .find(|s| s.id == secret_id)
            .ok_or_else(|| "1Password did not keep the field".to_string())
    })
    .await
}

/// Delete a secret (its field and companions).
#[tauri::command]
pub async fn delete_project_secret(
    project_id: String,
    secret_id: String,
    state: State<'_, AppState>,
) -> Result<bool, String> {
    let (repo, _) = project_repo(&state, &project_id)?;
    with_op(move |op| {
        let Some(meta) = find_project_item(op, &repo)? else {
            return Ok(false);
        };
        if !meta
            .fields
            .iter()
            .any(|f| f.id == secret_id && f.section_id() == Some(SECTION_ID))
        {
            return Ok(false);
        }
        let mut item = op.item_full(&meta.id).map_err(|e| e.to_string())?;
        let url = format!("{secret_id}__url");
        let notes = format!("{secret_id}__notes");
        item.remove_fields(&[secret_id.as_str(), url.as_str(), notes.as_str()]);
        item.remove_section_if_empty(SECTION_ID);
        op.edit_item(&meta.id, &item).map_err(|e| e.to_string())?;
        Ok(true)
    })
    .await
}
