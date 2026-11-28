//! Provider API keys, backed by 1Password.
//!
//! Each key is an API Credential item in vault `Dev` in env2op's layout:
//! titled `<Provider> · <label>`, value in field `credential`, tagged
//! `env2op` and `provider:<slug>`. TARS lists, adds, rotates and archives
//! those items, and keeps only validation state in `tars.db`. Validation
//! and model discovery read the key into memory per call and drop it.

use chrono::Utc;
use serde::{Deserialize, Serialize};
use std::fmt;
use tars_core::onepassword::manifest::{Manifest, ProviderEntry};
use tars_core::onepassword::{self as onepw, FullItem, ItemSummary, Op, SecretValue};
use tars_core::storage::api_keys::{validate_key, validate_label, ApiKeyStateStore, KeyState};
use tars_core::storage::model_cache::{CachedModel, ModelCache, ModelRow};
use tars_providers::{all_metadata, provider_for, ProviderId};
use tauri::State;

use super::onepassword::{
    check_item_id, item_usage, scan_roots, scan_templates, with_op, ItemUsage,
};
use crate::state::AppState;

/// A provider item, without its value.
#[derive(Debug, Clone, Serialize)]
pub struct ApiKeySummaryResponse {
    /// 1Password item id.
    pub id: String,
    /// The TARS provider (validation, models, balance) when TARS knows it.
    pub provider_id: Option<String>,
    /// env2op's provider slug, from the `provider:` tag.
    pub provider_slug: String,
    /// Title before ` · `.
    pub provider_name: String,
    /// Title after ` · `.
    pub label: String,
    pub title: String,
    /// Repos from the item's `repo:` tags.
    pub repos: Vec<String>,
    /// `op://Dev/<id>/credential`
    pub reference: String,
    pub last_validated_at: Option<String>,
    pub last_valid: Option<bool>,
    pub balance: Option<serde_json::Value>,
    pub created_at: String,
    pub updated_at: String,
}

/// Input payload for creating an API key.
///
/// `Deserialize` only — the `key` field is plaintext and must not be
/// serialized outbound. `Debug` is hand-rolled to redact the key.
#[derive(Clone, Deserialize)]
pub struct ApiKeyInputPayload {
    pub provider_id: String,
    pub label: String,
    pub key: String,
}

impl fmt::Debug for ApiKeyInputPayload {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("ApiKeyInputPayload")
            .field("provider_id", &self.provider_id)
            .field("label", &self.label)
            .field("key", &"<redacted>")
            .finish()
    }
}

/// Static provider metadata surfaced to the UI
#[derive(Debug, Clone, Serialize)]
pub struct ProviderMetadataResponse {
    pub id: String,
    pub display_name: String,
    pub docs_url: String,
    pub key_format_hint: String,
    pub supports_models: bool,
    pub supports_balance: bool,
}

/// Result of a validation attempt.
///
/// `unverifiable: true` means the provider does not expose a usable
/// auth-check endpoint (e.g. Perplexity), so no remote validation was
/// performed and the persisted `last_valid` state was left untouched. The UI
/// should surface this as a neutral message rather than a success or failure.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ValidationResponse {
    pub valid: bool,
    pub message: Option<String>,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub unverifiable: bool,
}

/// Static metadata for every supported provider
#[tauri::command]
pub fn list_providers() -> Vec<ProviderMetadataResponse> {
    all_metadata()
        .into_iter()
        .map(|m| ProviderMetadataResponse {
            id: m.id.as_str().to_string(),
            display_name: m.display_name.to_string(),
            docs_url: m.docs_url.to_string(),
            key_format_hint: m.key_format_hint.to_string(),
            supports_models: m.supports_models,
            supports_balance: m.supports_balance,
        })
        .collect()
}

/// The TARS provider whose display name slugs to env2op's provider slug
/// ("Google Gemini" -> `google_gemini`).
fn provider_for_slug(slug: &str) -> Option<ProviderId> {
    all_metadata()
        .into_iter()
        .find(|m| onepw::slug(m.display_name) == slug)
        .map(|m| m.id)
}

fn provider_slug(tags: &[String]) -> Option<String> {
    tags.iter()
        .find_map(|t| t.strip_prefix("provider:"))
        .map(str::to_string)
}

fn credential_ref(op: &Op, id: &str) -> String {
    format!("op://{}/{id}/credential", op.vault())
}

fn summarize(
    op: &Op,
    item: &ItemSummary,
    state: Option<&KeyState>,
) -> Option<ApiKeySummaryResponse> {
    let slug = provider_slug(&item.tags)?;
    let (provider_name, label) = item.title.split_once(onepw::TITLE_SEPARATOR).map_or_else(
        || (slug.clone(), item.title.clone()),
        |(p, l)| (p.to_string(), l.to_string()),
    );
    let state = state.cloned().unwrap_or_default();
    Some(ApiKeySummaryResponse {
        id: item.id.clone(),
        provider_id: provider_for_slug(&slug).map(|p| p.as_str().to_string()),
        provider_slug: slug,
        provider_name,
        label,
        title: item.title.clone(),
        repos: item.tag_values("repo:"),
        reference: credential_ref(op, &item.id),
        last_validated_at: state.last_validated_at,
        last_valid: state.last_valid,
        balance: state.balance,
        created_at: item.created_at.clone(),
        updated_at: item.updated_at.clone(),
    })
}

fn list_provider_items(op: &Op) -> Result<Vec<ItemSummary>, String> {
    Ok(op
        .list_items(&[], &["API Credential"])
        .map_err(|e| e.to_string())?
        .into_iter()
        .filter(|i| provider_slug(&i.tags).is_some())
        .collect())
}

fn key_states(
    state: &State<'_, AppState>,
) -> Result<std::collections::HashMap<String, KeyState>, String> {
    state.with_db(|db| {
        ApiKeyStateStore::new(db.connection())
            .all()
            .map_err(|e| format!("Failed to read key state: {e}"))
    })
}

/// Add a key: a new `<Provider> · <label>` item, recorded in the env2op
/// manifest by its value's sha256 so env2op imports reuse it.
#[tauri::command]
pub async fn add_api_key(input: ApiKeyInputPayload) -> Result<ApiKeySummaryResponse, String> {
    let provider = ProviderId::parse(&input.provider_id)
        .ok_or_else(|| format!("Unknown provider: {}", input.provider_id))?;
    validate_label(&input.label).map_err(|e| format!("Invalid label: {e}"))?;
    validate_key(&input.key).map_err(|e| format!("Invalid key: {e}"))?;
    let display = provider_for(provider).metadata().display_name.to_string();
    let title = format!("{display}{}{}", onepw::TITLE_SEPARATOR, input.label.trim());
    let value = SecretValue::new(input.key);

    let summary = with_op(move |op| {
        let hash = value.sha256_hex();
        if let Some(existing) = Manifest::load_default()?.provider_by_hash(&hash) {
            return Err(format!(
                "This key is already in 1Password as \"{}\"",
                existing.title
            ));
        }
        if op
            .list_items(&[], &[])
            .map_err(|e| e.to_string())?
            .iter()
            .any(|i| i.title == title)
        {
            return Err(format!(
                "An item titled \"{title}\" already exists in {}",
                op.vault()
            ));
        }
        let tags = vec![
            "env2op".to_string(),
            format!("provider:{}", onepw::slug(&display)),
        ];
        let mut item = FullItem::new(&title, "API_CREDENTIAL", &tags);
        item.push_field("credential", "credential", "CONCEALED", None, &value);
        item.set_notes(&format!(
            "Added by TARS on {}.",
            Utc::now().format("%Y-%m-%d")
        ));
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
        let summary = ItemSummary {
            id: created.id,
            title: created.title,
            tags: created.tags,
            category: created.category,
            vault: created.vault,
            version: created.version,
            created_at: created.created_at,
            updated_at: created.updated_at,
        };
        summarize(op, &summary, None).ok_or_else(|| "Created item has no provider tag".to_string())
    })
    .await?;
    Ok(summary)
}

/// Every provider item (API Credential with a `provider:` tag), with TARS's
/// validation state. Never returns a value.
#[tauri::command]
pub async fn list_api_keys(
    state: State<'_, AppState>,
) -> Result<Vec<ApiKeySummaryResponse>, String> {
    let states = key_states(&state)?;
    with_op(move |op| {
        let mut keys: Vec<ApiKeySummaryResponse> = list_provider_items(op)?
            .iter()
            .filter_map(|i| summarize(op, i, states.get(&i.id)))
            .collect();
        keys.sort_by(|a, b| {
            (
                a.provider_id.is_none(),
                a.provider_name.to_lowercase(),
                a.label != "main",
                a.label.to_lowercase(),
            )
                .cmp(&(
                    b.provider_id.is_none(),
                    b.provider_name.to_lowercase(),
                    b.label != "main",
                    b.label.to_lowercase(),
                ))
        });
        Ok(keys)
    })
    .await
}

/// Where a key is used: repo tags, env templates, Uranus env documents.
#[tauri::command]
pub async fn api_key_usage(id: String, state: State<'_, AppState>) -> Result<ItemUsage, String> {
    check_item_id(&id)?;
    let roots = scan_roots(&state);
    with_op(move |op| {
        let meta = op.item_meta(&id).map_err(|e| e.to_string())?;
        let templates = scan_templates(&roots);
        item_usage(op, &templates, &meta.id, &meta.title, &meta.tags)
    })
    .await
}

/// Replace a key's value in place. Every template that references the item
/// resolves to the new value on its next run. Returns where it is used.
#[tauri::command]
pub async fn rotate_api_key(
    id: String,
    key: String,
    state: State<'_, AppState>,
) -> Result<ItemUsage, String> {
    check_item_id(&id)?;
    validate_key(&key).map_err(|e| format!("Invalid key: {e}"))?;
    let value = SecretValue::new(key);
    let roots = scan_roots(&state);
    let item_id = id.clone();
    let usage = with_op(move |op| {
        let mut item = op.item_full(&id).map_err(|e| e.to_string())?;
        let meta = item.meta().ok_or("Unexpected item shape")?;
        if provider_slug(&meta.tags).is_none() {
            return Err(format!("\"{}\" is not a provider key", meta.title));
        }
        let hash = value.sha256_hex();
        if let Some(existing) = Manifest::load_default()?.provider_by_hash(&hash) {
            if existing.id != id {
                return Err(format!(
                    "That value is already stored as \"{}\"; repoint templates to it instead",
                    existing.title
                ));
            }
        }
        if !item.set_field_value("credential", &value) {
            item.push_field("credential", "credential", "CONCEALED", None, &value);
        }
        let edited = op.edit_item(&id, &item).map_err(|e| e.to_string())?;
        Manifest::update(|m| {
            m.set_provider(
                &hash,
                ProviderEntry {
                    id: edited.id.clone(),
                    title: edited.title.clone(),
                    vault: op.vault().to_string(),
                },
            );
        })?;
        let templates = scan_templates(&roots);
        item_usage(op, &templates, &edited.id, &edited.title, &edited.tags)
    })
    .await?;
    state.with_db(|db| {
        ApiKeyStateStore::new(db.connection())
            .reset(&item_id)
            .map_err(|e| e.to_string())
    })?;
    Ok(usage)
}

/// Archive a key (recoverable from 1Password's Archive). Refused while any
/// template or Uranus document still references it.
#[tauri::command]
pub async fn delete_api_key(id: String, state: State<'_, AppState>) -> Result<(), String> {
    check_item_id(&id)?;
    let roots = scan_roots(&state);
    let item_id = id.clone();
    with_op(move |op| {
        let meta = op.item_meta(&id).map_err(|e| e.to_string())?;
        if provider_slug(&meta.tags).is_none() {
            return Err(format!("\"{}\" is not a provider key", meta.title));
        }
        let templates = scan_templates(&roots);
        let usage = item_usage(op, &templates, &meta.id, &meta.title, &meta.tags)?;
        let mut users: Vec<String> = usage
            .templates
            .iter()
            .map(|t| format!("{}/{} {}", t.repo, t.relative_path, t.variable))
            .collect();
        users.extend(usage.uranus_services.iter().map(|s| format!("Uranus {s}")));
        if !users.is_empty() {
            return Err(format!(
                "\"{}\" is still referenced by {}. Repoint or remove those first.",
                meta.title,
                users.join(", ")
            ));
        }
        op.archive_item(&id).map_err(|e| e.to_string())?;
        Manifest::update(|m| m.remove_provider_item(&id))?;
        Ok(())
    })
    .await?;
    state.with_db(|db| {
        ApiKeyStateStore::new(db.connection())
            .delete(&item_id)
            .map_err(|e| e.to_string())
    })
}

/// Read a provider item's value and its TARS provider.
fn read_key(op: &Op, id: &str) -> Result<(ProviderId, SecretValue), String> {
    let meta = op.item_meta(id).map_err(|e| e.to_string())?;
    let slug = provider_slug(&meta.tags)
        .ok_or_else(|| format!("\"{}\" is not a provider key", meta.title))?;
    let provider =
        provider_for_slug(&slug).ok_or_else(|| format!("TARS can't check {slug} keys"))?;
    let key = op
        .read(&credential_ref(op, id))
        .map_err(|e| e.to_string())?;
    Ok((provider, key))
}

/// Validate a key against its provider.
///
/// Reads the value from 1Password, calls the provider's `validate_key`
/// endpoint and — for providers that support it (currently `DeepSeek`) —
/// fetches the balance on success. The result is stored as the item's
/// validation state.
#[tauri::command]
pub async fn validate_api_key(
    id: String,
    state: State<'_, AppState>,
) -> Result<ValidationResponse, String> {
    check_item_id(&id)?;
    let lookup_id = id.clone();
    let (provider_id, key) = with_op(move |op| read_key(op, &lookup_id)).await?;
    let previous_balance = state
        .with_db(|db| {
            ApiKeyStateStore::new(db.connection())
                .get(&id)
                .map_err(|e| e.to_string())
        })?
        .and_then(|s| s.balance);
    let provider = provider_for(provider_id);

    let result = match provider.validate_key(key.expose()).await {
        Ok(r) => r,
        // Providers that expose no auth-check endpoint (e.g. Perplexity) short
        // circuit here: the existing `last_valid` state is preserved and the
        // response is flagged so the UI renders a neutral badge.
        Err(tars_providers::ProviderError::Unsupported) => {
            return Ok(ValidationResponse {
                valid: false,
                message: Some(
                    "This provider does not expose an auth-check endpoint — key stored but not verified."
                        .to_string(),
                ),
                unverifiable: true,
            });
        }
        Err(e) => return Err(format!("Validation failed: {e}")),
    };

    // Balance policy: transient errors keep the last known value;
    // Unauthorized or "no balance" clears it.
    let balance_value = if result.valid && provider.metadata().supports_balance {
        match provider.get_balance(key.expose()).await {
            Ok(Some(b)) => Some(b.raw),
            Ok(None) | Err(tars_providers::ProviderError::Unauthorized { .. }) => None,
            Err(_) => previous_balance,
        }
    } else {
        None
    };
    drop(key);

    state.with_db(|db| {
        ApiKeyStateStore::new(db.connection())
            .record_validation(
                &id,
                provider_id.as_str(),
                result.valid,
                balance_value.as_ref(),
            )
            .map_err(|e| format!("Failed to persist validation: {e}"))
    })?;

    Ok(ValidationResponse {
        valid: result.valid,
        message: result.message,
        unverifiable: false,
    })
}

/// Cached model row exposed to the frontend.
///
/// Mirrors `tars_core::storage::model_cache::CachedModel` but uses an RFC 3339
/// string for `fetched_at` so the value round-trips cleanly through JSON.
#[derive(Debug, Clone, Serialize, PartialEq)]
pub struct CachedModelResponse {
    pub provider_id: String,
    pub model_id: String,
    pub display_name: Option<String>,
    pub context_window: Option<u32>,
    pub input_price: Option<f64>,
    pub output_price: Option<f64>,
    pub fetched_at: String,
}

impl From<CachedModel> for CachedModelResponse {
    fn from(m: CachedModel) -> Self {
        Self {
            provider_id: m.provider_id,
            model_id: m.model_id,
            display_name: m.display_name,
            context_window: m.context_window,
            input_price: m.input_price,
            output_price: m.output_price,
            fetched_at: m.fetched_at.to_rfc3339(),
        }
    }
}

/// Return a key's value for click-to-reveal and copy. One of the few
/// commands that returns a value; the frontend holds it only briefly.
#[tauri::command]
pub async fn reveal_api_key(id: String) -> Result<SecretValue, String> {
    check_item_id(&id)?;
    with_op(move |op| op.read(&credential_ref(op, &id)).map_err(|e| e.to_string())).await
}

/// List the cached model catalog for a provider.
///
/// Returns the rows previously written by `refresh_models`. Empty result is
/// valid (no refresh has run yet, or the provider has no models). The UI is
/// responsible for prompting the user to refresh when this is empty.
#[tauri::command]
pub async fn list_provider_models(
    provider_id: String,
    state: State<'_, AppState>,
) -> Result<Vec<CachedModelResponse>, String> {
    if ProviderId::parse(&provider_id).is_none() {
        return Err(format!("Unknown provider: {provider_id}"));
    }
    state.with_db(|db| {
        let cache = ModelCache::new(db.connection());
        let rows = cache
            .list_for_provider(&provider_id)
            .map_err(|e| format!("Failed to list models: {e}"))?;
        Ok(rows.into_iter().map(CachedModelResponse::from).collect())
    })
}

/// Refresh the cached model list for the given provider.
///
/// Picks one of the provider's 1Password items (preferring one last
/// validated as good), calls `list_models`, and replaces the cached rows
/// atomically. Returns the number of models written.
#[tauri::command]
pub async fn refresh_models(
    provider_id: String,
    state: State<'_, AppState>,
) -> Result<usize, String> {
    let pid = ProviderId::parse(&provider_id)
        .ok_or_else(|| format!("Unknown provider: {provider_id}"))?;

    // Pick one of the provider's items: one last validated as good, else
    // the first.
    let states = key_states(&state)?;
    let slug = onepw::slug(provider_for(pid).metadata().display_name);
    let models = {
        let key = with_op(move |op| {
            let items: Vec<ItemSummary> = list_provider_items(op)?
                .into_iter()
                .filter(|i| provider_slug(&i.tags).as_deref() == Some(slug.as_str()))
                .collect();
            let chosen = items
                .iter()
                .find(|i| states.get(&i.id).and_then(|s| s.last_valid) == Some(true))
                .or_else(|| items.first())
                .ok_or_else(|| {
                    format!("No {slug} key in 1Password. Add a key before refreshing.")
                })?;
            op.read(&credential_ref(op, &chosen.id))
                .map_err(|e| e.to_string())
        })
        .await?;
        provider_for(pid)
            .list_models(key.expose())
            .await
            .map_err(|e| format!("Model list fetch failed: {e}"))?
    };

    let rows: Vec<ModelRow> = models
        .into_iter()
        .map(|m| ModelRow {
            model_id: m.id,
            display_name: m.display_name,
            context_window: m.context_window,
            input_price: m.input_price_per_million,
            output_price: m.output_price_per_million,
        })
        .collect();

    let now = Utc::now();
    let provider_key = pid.as_str().to_string();
    let written = state.with_db(|db| {
        let cache = ModelCache::new(db.connection());
        cache
            .upsert_all(&provider_key, &rows, now)
            .map_err(|e| format!("Failed to cache models: {e}"))
    })?;

    // Pricing refresh on startup runs before any provider models exist,
    // producing zero priced rows. Re-fetching LiteLLM after the model cache
    // is populated is what makes the price columns light up for first-time
    // users. Best-effort so a LiteLLM outage doesn't fail the model refresh.
    let _ = super::pricing::refresh_pricing(state).await;

    Ok(written)
}

#[cfg(test)]
mod tests {
    use super::*;
    use chrono::TimeZone;

    #[test]
    fn cached_model_response_from_cached_model_preserves_fields() {
        let fetched = Utc.with_ymd_and_hms(2026, 4, 17, 12, 0, 0).unwrap();
        let m = CachedModel {
            provider_id: "openai".into(),
            model_id: "gpt-4o".into(),
            display_name: Some("GPT-4o".into()),
            context_window: Some(128_000),
            input_price: Some(2.5),
            output_price: Some(10.0),
            fetched_at: fetched,
        };
        let resp: CachedModelResponse = m.into();
        assert_eq!(resp.provider_id, "openai");
        assert_eq!(resp.model_id, "gpt-4o");
        assert_eq!(resp.display_name.as_deref(), Some("GPT-4o"));
        assert_eq!(resp.context_window, Some(128_000));
        assert_eq!(resp.input_price, Some(2.5));
        assert_eq!(resp.output_price, Some(10.0));
        // RFC 3339 round-trip — must be parseable back to the same instant.
        let parsed = chrono::DateTime::parse_from_rfc3339(&resp.fetched_at)
            .expect("fetched_at must serialize as RFC 3339");
        assert_eq!(parsed.with_timezone(&Utc), fetched);
    }

    #[test]
    fn cached_model_response_handles_optional_fields() {
        let m = CachedModel {
            provider_id: "anthropic".into(),
            model_id: "claude-3-haiku".into(),
            display_name: None,
            context_window: None,
            input_price: None,
            output_price: None,
            fetched_at: Utc.with_ymd_and_hms(2026, 1, 1, 0, 0, 0).unwrap(),
        };
        let resp: CachedModelResponse = m.into();
        assert!(resp.display_name.is_none());
        assert!(resp.context_window.is_none());
        assert!(resp.input_price.is_none());
        assert!(resp.output_price.is_none());
    }

    #[test]
    fn validation_response_omits_unverifiable_when_false() {
        let resp = ValidationResponse {
            valid: true,
            message: None,
            unverifiable: false,
        };
        let json = serde_json::to_value(&resp).unwrap();
        assert!(
            json.get("unverifiable").is_none(),
            "unverifiable=false must be omitted so old clients ignore it"
        );
        assert_eq!(json["valid"], true);
    }

    #[test]
    fn validation_response_serializes_unverifiable_when_true() {
        let resp = ValidationResponse {
            valid: false,
            message: Some("not checked".into()),
            unverifiable: true,
        };
        let json = serde_json::to_value(&resp).unwrap();
        assert_eq!(json["unverifiable"], true);
        assert_eq!(json["valid"], false);
        assert_eq!(json["message"], "not checked");
    }

    #[test]
    fn cached_model_response_serializes_to_camel_case_compatible_json() {
        // The frontend expects snake_case on the wire (matches the existing
        // ApiKeySummaryResponse convention).
        let resp = CachedModelResponse {
            provider_id: "openai".into(),
            model_id: "gpt-4o".into(),
            display_name: None,
            context_window: Some(8000),
            input_price: None,
            output_price: None,
            fetched_at: "2026-04-17T12:00:00+00:00".into(),
        };
        let json = serde_json::to_value(&resp).unwrap();
        assert_eq!(json["provider_id"], "openai");
        assert_eq!(json["model_id"], "gpt-4o");
        assert_eq!(json["context_window"], 8000);
        assert!(json["display_name"].is_null());
    }
}
