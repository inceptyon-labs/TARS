//! Developer account, credential, app target, and command preset commands.
//!
//! A credential's secret lives in 1Password: file-like credentials (`.p8`,
//! service-account JSON, keystores, certificates) as Documents, the rest as
//! API Credentials. `tars.db` keeps the metadata, the item id and the
//! app-target links.

use crate::state::AppState;
use serde::{Deserialize, Serialize};
use std::fmt;
use std::path::{Path, PathBuf};
use tars_core::onepassword::{FullItem, Op, OpError, SecretBytes, SecretValue};
use tars_core::storage::developer::{
    AppTarget, AppTargetCredential, AppTargetInput, DeveloperCommandInput, DeveloperCommandPreset,
    DeveloperCredentialInput, DeveloperCredentialSummary,
};
use tars_core::storage::DeveloperStore;
use tauri::State;

use super::onepassword::{check_item_id, with_op};

/// A picked credential file. The backend reads its content when saving; the
/// webview only ever sees the path.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DeveloperCredentialFile {
    pub path: String,
    pub file_name: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct MaterializedCredentialFile {
    pub path: String,
    pub file_name: String,
}

pub type DeveloperCredentialSummaryResponse = DeveloperCredentialSummary;

/// New or updated credential. The secret comes from `source_path` (read here,
/// in the backend) or from pasted `secret` text. `Debug` redacts.
#[derive(Clone, Deserialize)]
pub struct DeveloperCredentialInputPayload {
    pub provider: String,
    pub credential_type: String,
    pub label: String,
    pub tags: Vec<String>,
    pub metadata: serde_json::Value,
    #[serde(default)]
    pub secret: Option<String>,
    #[serde(default)]
    pub source_path: Option<String>,
}

impl fmt::Debug for DeveloperCredentialInputPayload {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("DeveloperCredentialInputPayload")
            .field("provider", &self.provider)
            .field("credential_type", &self.credential_type)
            .field("label", &self.label)
            .field("tags", &self.tags)
            .field("metadata", &self.metadata)
            .field("secret", &"<redacted>")
            .field("source_path", &self.source_path)
            .finish()
    }
}

impl DeveloperCredentialInputPayload {
    fn meta(&self) -> DeveloperCredentialInput {
        DeveloperCredentialInput {
            provider: self.provider.clone(),
            credential_type: self.credential_type.clone(),
            label: self.label.clone(),
            tags: self.tags.clone(),
            metadata: self.metadata.clone(),
        }
    }

    /// The secret bytes, if the payload carries any: pasted text wins,
    /// otherwise the picked file (read here, never sent to the webview).
    fn secret_bytes(&self) -> Result<Option<SecretBytes>, String> {
        if let Some(text) = self.secret.as_deref().filter(|s| !s.trim().is_empty()) {
            return Ok(Some(SecretBytes::new(text.as_bytes().to_vec())));
        }
        let Some(path) = self.source_path.as_deref().filter(|p| !p.trim().is_empty()) else {
            return Ok(None);
        };
        let path = PathBuf::from(path);
        let meta =
            std::fs::metadata(&path).map_err(|e| format!("Failed to read credential file: {e}"))?;
        if !meta.is_file() || meta.len() > 1024 * 1024 {
            return Err("Credential file must be a regular file under 1 MB".to_string());
        }
        std::fs::read(&path)
            .map(|b| Some(SecretBytes::new(b)))
            .map_err(|e| format!("Failed to read credential file: {e}"))
    }
}

const FILE_TYPES: [&str; 4] = [
    "asc_api_key",
    "service_account_json",
    "upload_keystore",
    "p12_certificate",
];

fn stored_as_document(credential_type: &str, metadata: &serde_json::Value) -> bool {
    FILE_TYPES.contains(&credential_type) || metadata.get("file_name").is_some()
}

fn provider_display(provider: &str) -> String {
    match provider {
        "apple" => "Apple".to_string(),
        "google_play" => "Google Play".to_string(),
        "android_signing" => "Android Signing".to_string(),
        "github" => "GitHub".to_string(),
        "fastlane" => "Fastlane".to_string(),
        "firebase" => "Firebase".to_string(),
        other => other.to_string(),
    }
}

fn item_title(provider: &str, label: &str) -> String {
    format!("{} · {}", provider_display(provider), label.trim())
}

fn item_tags(provider: &str) -> Vec<String> {
    vec![
        "tars".to_string(),
        "developer".to_string(),
        format!("developer:{}", tars_core::onepassword::slug(provider)),
    ]
}

/// Store a credential's secret in 1Password. Returns `(item id, kind)`.
pub(crate) fn store_secret(
    op: &Op,
    provider: &str,
    credential_type: &str,
    label: &str,
    metadata: &serde_json::Value,
    secret: &SecretBytes,
) -> Result<(String, &'static str), String> {
    let title = item_title(provider, label);
    let tags = item_tags(provider);
    if stored_as_document(credential_type, metadata) {
        let file_name = credential_file_name(label, metadata);
        let id = op
            .document_create(&title, &file_name, &tags, secret)
            .map_err(|e| e.to_string())?;
        Ok((id, "document"))
    } else {
        let text = secret
            .clone()
            .into_text()
            .ok_or("This credential is binary; pick a file credential type for it")?;
        let mut item = FullItem::new(&title, "API_CREDENTIAL", &tags);
        item.push_field("credential", "credential", "CONCEALED", None, &text);
        let meta = op.create_item(&item).map_err(|e| e.to_string())?;
        Ok((meta.id, "credential"))
    }
}

/// Read a credential's secret from 1Password.
pub(crate) fn read_secret(op: &Op, op_item_id: &str, kind: &str) -> Result<SecretBytes, String> {
    check_item_id(op_item_id)?;
    if kind == "document" {
        op.document_get(op_item_id).map_err(|e| e.to_string())
    } else {
        op.read(&format!("op://{}/{op_item_id}/credential", op.vault()))
            .map(|v| SecretBytes::new(v.expose().as_bytes().to_vec()))
            .map_err(|e| e.to_string())
    }
}

fn load_credential(
    state: &State<'_, AppState>,
    id: i64,
) -> Result<DeveloperCredentialSummary, String> {
    state.with_db(|db| {
        DeveloperStore::new(db.connection())
            .get_credential(id)
            .map_err(|e| format!("Failed to load developer credential: {e}"))?
            .ok_or_else(|| format!("Developer credential {id} not found"))
    })
}

/// The credential's 1Password item, or an error telling the user to run the
/// one-time move first.
fn linked_item(cred: &DeveloperCredentialSummary) -> Result<(String, String), String> {
    match (&cred.op_item_id, &cred.op_kind) {
        (Some(id), Some(kind)) if !cred.legacy => Ok((id.clone(), kind.clone())),
        _ => Err(format!(
            "\"{}\" is still in TARS's old store. Run Move to 1Password in Settings first.",
            cred.label
        )),
    }
}

#[tauri::command]
pub async fn read_developer_credential_file(
    path: String,
) -> Result<DeveloperCredentialFile, String> {
    let path_buf = PathBuf::from(&path);
    if !path_buf.is_file() {
        return Err("Not a file".to_string());
    }
    let file_name = path_buf
        .file_name()
        .and_then(|name| name.to_str())
        .unwrap_or("credential")
        .to_string();
    Ok(DeveloperCredentialFile { path, file_name })
}

#[tauri::command]
pub async fn list_developer_credentials(
    state: State<'_, AppState>,
) -> Result<Vec<DeveloperCredentialSummaryResponse>, String> {
    state.with_db(|db| {
        DeveloperStore::new(db.connection())
            .list_credentials()
            .map_err(|e| format!("Failed to list developer credentials: {e}"))
    })
}

#[tauri::command]
pub async fn add_developer_credential(
    input: DeveloperCredentialInputPayload,
    state: State<'_, AppState>,
) -> Result<i64, String> {
    let meta = input.meta();
    if meta.label.trim().is_empty() {
        return Err("Label is required".to_string());
    }
    let duplicate = state
        .with_db(|db| {
            DeveloperStore::new(db.connection())
                .list_credentials()
                .map_err(|e| format!("Failed to list developer credentials: {e}"))
        })?
        .iter()
        .any(|c| {
            c.provider == meta.provider.trim()
                && c.credential_type == meta.credential_type.trim()
                && c.label == meta.label.trim()
        });
    if duplicate {
        return Err(format!(
            "A credential labelled \"{}\" already exists",
            meta.label.trim()
        ));
    }
    let secret = input
        .secret_bytes()?
        .ok_or("A secret or a credential file is required")?;
    let m = meta.clone();
    let (item_id, kind) = with_op(move |op| {
        store_secret(
            op,
            &m.provider,
            &m.credential_type,
            &m.label,
            &m.metadata,
            &secret,
        )
    })
    .await?;
    let saved = state.with_db(|db| {
        DeveloperStore::new(db.connection())
            .save_credential(&meta, &item_id, kind)
            .map_err(|e| format!("Failed to save developer credential: {e}"))
    });
    if saved.is_err() {
        // Don't leave an untracked item behind.
        let orphan = item_id.clone();
        let _ = with_op(move |op| op.archive_item(&orphan).map_err(|e| e.to_string())).await;
    }
    saved
}

#[tauri::command]
pub async fn update_developer_credential(
    id: i64,
    input: DeveloperCredentialInputPayload,
    state: State<'_, AppState>,
) -> Result<bool, String> {
    let current = load_credential(&state, id)?;
    let meta = input.meta();
    let secret = input.secret_bytes()?;
    let renamed = current.label.trim() != meta.label.trim() || current.provider != meta.provider;
    if secret.is_some() || renamed {
        let (item_id, kind) = linked_item(&current)?;
        let title = item_title(&meta.provider, &meta.label);
        with_op(move |op| {
            if let Some(secret) = secret {
                if kind == "document" {
                    op.document_edit(&item_id, &secret)
                        .map_err(|e| e.to_string())?;
                } else {
                    let text = secret
                        .into_text()
                        .ok_or("This credential is binary; pick a file credential type for it")?;
                    let mut item = op.item_full(&item_id).map_err(|e| e.to_string())?;
                    if !item.set_field_value("credential", &text) {
                        item.push_field("credential", "credential", "CONCEALED", None, &text);
                    }
                    op.edit_item(&item_id, &item).map_err(|e| e.to_string())?;
                }
            }
            if renamed {
                op.set_title(&item_id, &title).map_err(|e| e.to_string())?;
            }
            Ok(())
        })
        .await?;
    }
    state.with_db(|db| {
        DeveloperStore::new(db.connection())
            .update_credential(id, &meta)
            .map_err(|e| format!("Failed to update developer credential: {e}"))
    })
}

/// Delete a credential; its 1Password item goes to the Archive.
#[tauri::command]
pub async fn delete_developer_credential(
    id: i64,
    state: State<'_, AppState>,
) -> Result<bool, String> {
    let current = load_credential(&state, id)?;
    if let (Some(item_id), false) = (current.op_item_id.clone(), current.legacy) {
        check_item_id(&item_id)?;
        with_op(move |op| match op.archive_item(&item_id) {
            Ok(()) | Err(OpError::NotFound(_)) => Ok(()),
            Err(e) => Err(e.to_string()),
        })
        .await?;
    }
    state.with_db(|db| {
        DeveloperStore::new(db.connection())
            .delete_credential(id)
            .map_err(|e| format!("Failed to delete developer credential: {e}"))
    })
}

/// Reveal a text credential. One of the few commands that returns a value.
#[tauri::command]
pub async fn reveal_developer_credential(
    id: i64,
    state: State<'_, AppState>,
) -> Result<SecretValue, String> {
    let (item_id, kind) = linked_item(&load_credential(&state, id)?)?;
    with_op(move |op| {
        read_secret(op, &item_id, &kind)?
            .into_text()
            .ok_or_else(|| "This credential is binary; use Materialize file instead".to_string())
    })
    .await
}

/// Write a credential to a `0600` file for tools that need a path
/// (fastlane). The caller deletes it with
/// `delete_materialized_developer_credential_file`.
#[tauri::command]
pub async fn materialize_developer_credential_file(
    id: i64,
    state: State<'_, AppState>,
) -> Result<MaterializedCredentialFile, String> {
    let credential = load_credential(&state, id)?;
    let (item_id, kind) = linked_item(&credential)?;
    let secret = with_op(move |op| read_secret(op, &item_id, &kind)).await?;

    let file_name = credential_file_name(&credential.label, &credential.metadata);
    let output_dir = state.data_dir().join("tmp-credentials");
    std::fs::create_dir_all(&output_dir)
        .map_err(|e| format!("Failed to create credential export directory: {e}"))?;
    set_mode(&output_dir, 0o700)?;

    let path = output_dir.join(&file_name);
    write_private_file(&path, secret.expose())?;

    Ok(MaterializedCredentialFile {
        path: path.display().to_string(),
        file_name,
    })
}

#[tauri::command]
pub async fn delete_materialized_developer_credential_file(
    path: String,
    state: State<'_, AppState>,
) -> Result<bool, String> {
    let requested = PathBuf::from(&path);
    let export_dir = state.data_dir().join("tmp-credentials");
    let requested_parent = requested
        .parent()
        .ok_or_else(|| "Invalid credential file path".to_string())?;
    let canonical_parent = requested_parent
        .canonicalize()
        .map_err(|e| format!("Failed to inspect credential file path: {e}"))?;
    let canonical_export_dir = export_dir
        .canonicalize()
        .map_err(|e| format!("Failed to inspect credential export directory: {e}"))?;

    if canonical_parent != canonical_export_dir {
        return Err(
            "Refusing to delete a file outside the credential export directory".to_string(),
        );
    }

    if !requested.exists() {
        return Ok(false);
    }

    std::fs::remove_file(&requested)
        .map_err(|e| format!("Failed to delete credential file: {e}"))?;
    Ok(true)
}

#[tauri::command]
pub async fn list_app_targets(state: State<'_, AppState>) -> Result<Vec<AppTarget>, String> {
    state.with_db(|db| {
        let store = DeveloperStore::new(db.connection());
        store
            .list_app_targets()
            .map_err(|e| format!("Failed to list app targets: {e}"))
    })
}

fn credential_file_name(label: &str, metadata: &serde_json::Value) -> String {
    if let Some(file_name) = metadata
        .get("file_name")
        .and_then(serde_json::Value::as_str)
    {
        return sanitize_file_name(file_name, "credential");
    }

    let extension = match metadata
        .get("credential_extension")
        .and_then(serde_json::Value::as_str)
    {
        Some("json") => "json",
        Some("p12") => "p12",
        Some("jks") => "jks",
        Some("keystore") => "keystore",
        _ => "p8",
    };
    let key_id = metadata
        .get("key_id")
        .and_then(serde_json::Value::as_str)
        .filter(|value| !value.trim().is_empty());
    let base = key_id.map_or_else(
        || label.to_string(),
        |value| format!("AuthKey_{}", value.trim()),
    );

    sanitize_file_name(&format!("{base}.{extension}"), "credential.p8")
}

fn sanitize_file_name(value: &str, fallback: &str) -> String {
    let sanitized = value
        .chars()
        .map(|ch| {
            if ch.is_ascii_alphanumeric() || matches!(ch, '.' | '-' | '_') {
                ch
            } else {
                '_'
            }
        })
        .collect::<String>()
        .trim_matches('.')
        .to_string();

    if sanitized.is_empty() {
        fallback.to_string()
    } else {
        sanitized
    }
}

#[cfg(unix)]
fn set_mode(path: &Path, mode: u32) -> Result<(), String> {
    use std::os::unix::fs::PermissionsExt;
    std::fs::set_permissions(path, std::fs::Permissions::from_mode(mode))
        .map_err(|e| format!("Failed to restrict permissions on {}: {e}", path.display()))
}

#[cfg(not(unix))]
fn set_mode(_path: &Path, _mode: u32) -> Result<(), String> {
    Ok(())
}

/// Create the file `0600` from the start, so the secret is never readable by
/// others even briefly.
fn write_private_file(path: &Path, bytes: &[u8]) -> Result<(), String> {
    use std::io::Write;
    let _ = std::fs::remove_file(path);
    let mut opts = std::fs::OpenOptions::new();
    opts.write(true).create_new(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        opts.mode(0o600);
    }
    let mut f = opts
        .open(path)
        .map_err(|e| format!("Failed to write credential file: {e}"))?;
    f.write_all(bytes)
        .map_err(|e| format!("Failed to write credential file: {e}"))
}

#[tauri::command]
pub async fn add_app_target(
    input: AppTargetInput,
    state: State<'_, AppState>,
) -> Result<i64, String> {
    state.with_db(|db| {
        let store = DeveloperStore::new(db.connection());
        store
            .save_app_target(&input)
            .map_err(|e| format!("Failed to save app target: {e}"))
    })
}

#[tauri::command]
pub async fn update_app_target(
    id: i64,
    input: AppTargetInput,
    state: State<'_, AppState>,
) -> Result<bool, String> {
    state.with_db(|db| {
        let store = DeveloperStore::new(db.connection());
        store
            .update_app_target(id, &input)
            .map_err(|e| format!("Failed to update app target: {e}"))
    })
}

#[tauri::command]
pub async fn delete_app_target(id: i64, state: State<'_, AppState>) -> Result<bool, String> {
    state.with_db(|db| {
        let store = DeveloperStore::new(db.connection());
        store
            .delete_app_target(id)
            .map_err(|e| format!("Failed to delete app target: {e}"))
    })
}

#[tauri::command]
pub async fn list_app_target_credentials(
    app_target_id: i64,
    state: State<'_, AppState>,
) -> Result<Vec<AppTargetCredential>, String> {
    state.with_db(|db| {
        let store = DeveloperStore::new(db.connection());
        store
            .list_app_target_credentials(app_target_id)
            .map_err(|e| format!("Failed to list app target credentials: {e}"))
    })
}

#[tauri::command]
pub async fn link_app_target_credential(
    app_target_id: i64,
    credential_id: i64,
    role: String,
    state: State<'_, AppState>,
) -> Result<(), String> {
    state.with_db(|db| {
        let store = DeveloperStore::new(db.connection());
        store
            .link_credential(app_target_id, credential_id, &role)
            .map_err(|e| format!("Failed to link credential: {e}"))
    })
}

#[tauri::command]
pub async fn unlink_app_target_credential(
    app_target_id: i64,
    credential_id: i64,
    role: String,
    state: State<'_, AppState>,
) -> Result<bool, String> {
    state.with_db(|db| {
        let store = DeveloperStore::new(db.connection());
        store
            .unlink_credential(app_target_id, credential_id, &role)
            .map_err(|e| format!("Failed to unlink credential: {e}"))
    })
}

#[tauri::command]
pub async fn list_developer_commands(
    state: State<'_, AppState>,
) -> Result<Vec<DeveloperCommandPreset>, String> {
    state.with_db(|db| {
        let store = DeveloperStore::new(db.connection());
        store
            .list_command_presets()
            .map_err(|e| format!("Failed to list developer commands: {e}"))
    })
}

#[tauri::command]
pub async fn add_developer_command(
    input: DeveloperCommandInput,
    state: State<'_, AppState>,
) -> Result<i64, String> {
    state.with_db(|db| {
        let store = DeveloperStore::new(db.connection());
        store
            .save_command_preset(&input)
            .map_err(|e| format!("Failed to save developer command: {e}"))
    })
}

#[tauri::command]
pub async fn update_developer_command(
    id: i64,
    input: DeveloperCommandInput,
    state: State<'_, AppState>,
) -> Result<bool, String> {
    state.with_db(|db| {
        let store = DeveloperStore::new(db.connection());
        store
            .update_command_preset(id, &input)
            .map_err(|e| format!("Failed to update developer command: {e}"))
    })
}

#[tauri::command]
pub async fn delete_developer_command(id: i64, state: State<'_, AppState>) -> Result<bool, String> {
    state.with_db(|db| {
        let store = DeveloperStore::new(db.connection());
        store
            .delete_command_preset(id)
            .map_err(|e| format!("Failed to delete developer command: {e}"))
    })
}
