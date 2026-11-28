//! "Move to 1Password": the one-time, idempotent, resumable move of TARS's
//! own encrypted secrets into 1Password.
//!
//! Per row: decrypt in-process, put the value in 1Password (reusing an
//! env2op item with the same sha256 when there is one), read it back and
//! compare hashes, and only then clear the ciphertext. Values go from decrypt
//! straight to `op` stdin; the report carries counts and names, never values.

use serde::Serialize;
use tars_core::onepassword::manifest::{Manifest, ProviderEntry};
use tars_core::onepassword::secret::sha256_hex;
use tars_core::onepassword::{self as onepw, FullItem, Op, SecretBytes, SecretValue};
use tars_core::secrets_migration::{self as legacy, LegacyCounts};
use tars_core::storage::ProjectStore;
use tars_providers::{provider_for, ProviderId};
use tauri::State;

use super::developer::{read_secret, store_secret};
use super::onepassword::{dir_name, ensure_project_item, with_op};
use crate::state::AppState;

#[derive(Debug, Clone, Default, Serialize)]
pub struct StepReport {
    /// New 1Password items or fields created.
    pub created: usize,
    /// Linked to an item that already held the same value.
    pub linked: usize,
    /// Rows verified and cleared.
    pub cleared: usize,
}

#[derive(Debug, Clone, Default, Serialize)]
pub struct MigrationReport {
    pub api_keys: StepReport,
    pub project_secrets: StepReport,
    pub developer_credentials: StepReport,
    /// Rows that could not be moved, by name (never value).
    pub errors: Vec<String>,
    /// Ciphertext rows left after this run.
    pub remaining: LegacyCounts,
}

/// Rows still holding TARS ciphertext.
#[tauri::command]
pub async fn legacy_secrets_status(state: State<'_, AppState>) -> Result<LegacyCounts, String> {
    state.with_db(|db| legacy::remaining(db.connection()).map_err(|e| e.to_string()))
}

fn verify(op: &Op, reference: &str, expected: &SecretValue) -> Result<(), String> {
    let got = op.read(reference).map_err(|e| e.to_string())?;
    if got.sha256_hex() == expected.sha256_hex() {
        Ok(())
    } else {
        Err("the value in 1Password does not match".to_string())
    }
}

/// Move everything that is still ciphertext. Safe to run again: moved rows
/// are skipped, and rows linked but not yet cleared are verified and cleared.
#[tauri::command]
pub async fn migrate_secrets_to_1password(
    state: State<'_, AppState>,
) -> Result<MigrationReport, String> {
    let mut report = MigrationReport::default();
    migrate_api_keys(&state, &mut report).await?;
    migrate_project_secrets(&state, &mut report).await?;
    migrate_developer_credentials(&state, &mut report).await?;
    report.remaining =
        state.with_db(|db| legacy::remaining(db.connection()).map_err(|e| e.to_string()))?;
    Ok(report)
}

async fn migrate_api_keys(
    state: &State<'_, AppState>,
    report: &mut MigrationReport,
) -> Result<(), String> {
    let rows =
        state.with_db(|db| legacy::legacy_api_keys(db.connection()).map_err(|e| e.to_string()))?;
    for row in rows {
        let name = format!("API key {} · {}", row.provider_id, row.label);
        let value = match state.with_db(|db| {
            legacy::decrypt_api_key(db.connection(), row.id).map_err(|e| e.to_string())
        }) {
            Ok(v) => v,
            Err(e) => {
                report.errors.push(format!("{name}: {e}"));
                continue;
            }
        };
        let display = ProviderId::parse(&row.provider_id).map_or_else(
            || row.provider_id.clone(),
            |p| provider_for(p).metadata().display_name.to_string(),
        );
        let linked_id = row.op_item_id.clone();
        let label = row.label.clone();
        let v = value.clone();
        let outcome = with_op(move |op| -> Result<(String, bool), String> {
            if let Some(id) = linked_id {
                verify(op, &format!("op://{}/{id}/credential", op.vault()), &v)?;
                return Ok((id, false));
            }
            let hash = v.sha256_hex();
            if let Some(existing) = Manifest::load_default()?.provider_by_hash(&hash) {
                let id = existing.id.clone();
                verify(op, &format!("op://{}/{id}/credential", op.vault()), &v)?;
                return Ok((id, false));
            }
            let titles: Vec<String> = op
                .list_items(&[], &[])
                .map_err(|e| e.to_string())?
                .into_iter()
                .map(|i| i.title)
                .collect();
            let mut title = format!("{display}{}{}", onepw::TITLE_SEPARATOR, label.trim());
            if titles.contains(&title) {
                title.push_str(" (tars)");
            }
            let tags = vec![
                "env2op".to_string(),
                format!("provider:{}", onepw::slug(&display)),
            ];
            let mut item = FullItem::new(&title, "API_CREDENTIAL", &tags);
            item.push_field("credential", "credential", "CONCEALED", None, &v);
            item.set_notes("Moved from TARS's own store.");
            let created = op.create_item(&item).map_err(|e| e.to_string())?;
            Manifest::update(|m| {
                m.set_provider(
                    &hash,
                    ProviderEntry {
                        id: created.id.clone(),
                        title: created.title.clone(),
                        vault: op.vault().to_string(),
                    },
                );
            })?;
            verify(
                op,
                &format!("op://{}/{}/credential", op.vault(), created.id),
                &v,
            )?;
            Ok((created.id, true))
        })
        .await;
        match outcome {
            Ok((item_id, created)) => {
                state.with_db(|db| {
                    let conn = db.connection();
                    legacy::link_api_key(conn, row.id, &item_id).map_err(|e| e.to_string())?;
                    legacy::clear_api_key_ciphertext(conn, row.id).map_err(|e| e.to_string())
                })?;
                if created {
                    report.api_keys.created += 1;
                } else if row.op_item_id.is_none() {
                    report.api_keys.linked += 1;
                }
                report.api_keys.cleared += 1;
            }
            Err(e) => report.errors.push(format!("{name}: {e}")),
        }
    }
    Ok(())
}

const SECTION_ID: &str = "tars";

async fn migrate_project_secrets(
    state: &State<'_, AppState>,
    report: &mut MigrationReport,
) -> Result<(), String> {
    let rows = state
        .with_db(|db| legacy::legacy_project_secrets(db.connection()).map_err(|e| e.to_string()))?;
    for row in rows {
        let repo = state.with_db(|db| {
            let uuid = uuid::Uuid::parse_str(&row.project_id).map_err(|e| e.to_string())?;
            ProjectStore::new(db.connection())
                .get(uuid)
                .map_err(|e| e.to_string())?
                .map(|p| dir_name(&p.path))
                .ok_or_else(|| "project not found".to_string())
        });
        let name = format!("secret {} ({})", row.name, repo.as_deref().unwrap_or("?"));
        let (repo, data) = match repo.and_then(|repo| {
            state
                .with_db(|db| {
                    legacy::decrypt_project_secret(db.connection(), row.id)
                        .map_err(|e| e.to_string())
                })
                .map(|d| (repo, d))
        }) {
            Ok(x) => x,
            Err(e) => {
                report.errors.push(format!("{name}: {e}"));
                continue;
            }
        };
        let secret_name = row.name.trim().to_string();
        let linked = row.op_item_id.clone().zip(row.op_field.clone());
        let outcome =
            with_op(move |op| -> Result<(String, String, bool), String> {
                let check = |item: &FullItem, field: &str| -> Result<(), String> {
                    let same = |id: String, want: &SecretValue| {
                        item.field_value(&id)
                            .unwrap_or_else(|| SecretValue::new(""))
                            .sha256_hex()
                            == want.sha256_hex()
                    };
                    if same(field.to_string(), &data.key)
                        && same(format!("{field}__url"), &data.url)
                        && same(format!("{field}__notes"), &data.notes)
                    {
                        Ok(())
                    } else {
                        Err("the value in 1Password does not match".to_string())
                    }
                };
                if let Some((item_id, field)) = linked {
                    let item = op.item_full(&item_id).map_err(|e| e.to_string())?;
                    check(&item, &field)?;
                    return Ok((item_id, field, false));
                }
                let meta = ensure_project_item(op, &repo)?;
                let mut item = op.item_full(&meta.id).map_err(|e| e.to_string())?;
                // Already there with the same value (an earlier run that stopped
                // before recording it)?
                if let Some(f) = meta.fields.iter().find(|f| {
                    f.section_id() == Some(SECTION_ID) && f.label.eq_ignore_ascii_case(&secret_name)
                }) {
                    if check(&item, &f.id).is_ok() {
                        return Ok((meta.id.clone(), f.id.clone(), false));
                    }
                }
                let mut label = secret_name.clone();
                if meta.fields.iter().any(|f| {
                    f.section_id() == Some(SECTION_ID) && f.label.eq_ignore_ascii_case(&label)
                }) {
                    label.push_str(" (tars)");
                }
                let mut id = format!("{SECTION_ID}__{}", onepw::slug(&label));
                let mut n = 2;
                while meta.fields.iter().any(|f| f.id == id) {
                    id = format!("{SECTION_ID}__{}_{n}", onepw::slug(&label));
                    n += 1;
                }
                let section = Some((SECTION_ID, SECTION_ID));
                item.ensure_section(SECTION_ID, SECTION_ID);
                item.push_field(&id, &label, "CONCEALED", section, &data.key);
                if !data.url.is_empty() {
                    item.push_field(
                        &format!("{id}__url"),
                        &format!("{label} URL"),
                        "URL",
                        section,
                        &data.url,
                    );
                }
                if !data.notes.is_empty() {
                    item.push_field(
                        &format!("{id}__notes"),
                        &format!("{label} notes"),
                        "STRING",
                        section,
                        &data.notes,
                    );
                }
                op.edit_item(&meta.id, &item).map_err(|e| e.to_string())?;
                let back = op.item_full(&meta.id).map_err(|e| e.to_string())?;
                check(&back, &id)?;
                Ok((meta.id, id, true))
            })
            .await;
        match outcome {
            Ok((item_id, field, created)) => {
                state.with_db(|db| {
                    let conn = db.connection();
                    legacy::link_project_secret(conn, row.id, &item_id, SECTION_ID, &field)
                        .map_err(|e| e.to_string())?;
                    legacy::clear_project_secret_ciphertext(conn, row.id).map_err(|e| e.to_string())
                })?;
                if created {
                    report.project_secrets.created += 1;
                } else if row.op_item_id.is_none() {
                    report.project_secrets.linked += 1;
                }
                report.project_secrets.cleared += 1;
            }
            Err(e) => report.errors.push(format!("{name}: {e}")),
        }
    }
    Ok(())
}

async fn migrate_developer_credentials(
    state: &State<'_, AppState>,
    report: &mut MigrationReport,
) -> Result<(), String> {
    let rows = state.with_db(|db| {
        legacy::legacy_developer_credentials(db.connection()).map_err(|e| e.to_string())
    })?;
    for row in rows {
        let name = format!("developer credential {}", row.label);
        let secret = match state.with_db(|db| {
            legacy::decrypt_developer_credential(db.connection(), row.id).map_err(|e| e.to_string())
        }) {
            Ok(v) => SecretBytes::new(v.expose().as_bytes().to_vec()),
            Err(e) => {
                report.errors.push(format!("{name}: {e}"));
                continue;
            }
        };
        let mut linked = row.op_item_id.clone().zip(row.op_kind.clone());
        let mut created = false;
        if linked.is_none() {
            // Create, then record the item at once, so a failed verification
            // is retried against this item instead of creating another.
            let r = row.clone();
            let s = secret.clone();
            match with_op(move |op| {
                store_secret(
                    op,
                    &r.provider,
                    &r.credential_type,
                    &r.label,
                    &r.metadata,
                    &s,
                )
                .map(|(id, kind)| (id, kind.to_string()))
            })
            .await
            {
                Ok((item_id, kind)) => {
                    state.with_db(|db| {
                        legacy::link_developer_credential(db.connection(), row.id, &item_id, &kind)
                            .map_err(|e| e.to_string())
                    })?;
                    linked = Some((item_id, kind));
                    created = true;
                }
                Err(e) => {
                    report.errors.push(format!("{name}: {e}"));
                    continue;
                }
            }
        }
        let Some((item_id, kind)) = linked else {
            continue;
        };
        let verify_id = item_id.clone();
        let verified = with_op(move |op| {
            let back = read_secret(op, &verify_id, &kind)?;
            if sha256_hex(back.expose()) == secret.sha256_hex() {
                Ok(())
            } else {
                Err("the value in 1Password does not match".to_string())
            }
        })
        .await;
        match verified {
            Ok(()) => {
                state.with_db(|db| {
                    legacy::clear_developer_credential_ciphertext(db.connection(), row.id)
                        .map_err(|e| e.to_string())
                })?;
                if created {
                    report.developer_credentials.created += 1;
                }
                report.developer_credentials.cleared += 1;
            }
            Err(e) => report.errors.push(format!("{name}: {e}")),
        }
    }
    Ok(())
}

/// Delete the keychain master key once no ciphertext is left. Returns whether
/// a key was deleted.
#[tauri::command]
pub async fn delete_legacy_master_key(state: State<'_, AppState>) -> Result<bool, String> {
    let left = state.with_db(|db| legacy::remaining(db.connection()).map_err(|e| e.to_string()))?;
    if left.total() > 0 {
        return Err(format!(
            "{} secrets are still in TARS's old store; move them first",
            left.total()
        ));
    }
    legacy::legacy_crypto::delete_master_key().map_err(|e| e.to_string())
}
