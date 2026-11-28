//! Provider key state.
//!
//! The keys themselves are 1Password API Credential items (see
//! [`crate::onepassword`]). This table keeps what TARS learns about each item
//! that 1Password doesn't store: the last validation result and balance,
//! keyed by the item id. Rows from before 1Password also carry ciphertext
//! until the one-time move ([`crate::secrets_migration`]) clears it.

use super::db::DatabaseError;
use chrono::Utc;
use rusqlite::{params, Connection, OptionalExtension};
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use thiserror::Error;

/// Maximum allowed length for a human-facing label
pub const MAX_LABEL_LEN: usize = 100;

/// Maximum allowed length for an API key (generous; real keys are ~200 chars)
pub const MAX_KEY_LEN: usize = 4096;

/// Input validation errors specific to API key records
#[derive(Error, Debug)]
pub enum ApiKeyValidationError {
    #[error("Label is empty")]
    EmptyLabel,

    #[error("Label exceeds {MAX_LABEL_LEN} characters")]
    LabelTooLong,

    #[error("Label contains null byte")]
    LabelNullByte,

    #[error("Key is empty")]
    EmptyKey,

    #[error("Key exceeds {MAX_KEY_LEN} characters")]
    KeyTooLong,

    #[error("Key contains null byte")]
    KeyNullByte,

    #[error("Provider id is empty")]
    EmptyProviderId,
}

/// Validate a label for an API key entry.
///
/// Length is checked by Unicode character count (not bytes), since the limit
/// is user-facing.
///
/// # Errors
/// Returns an [`ApiKeyValidationError`] if the label is empty, too long, or
/// contains a null byte.
pub fn validate_label(label: &str) -> Result<(), ApiKeyValidationError> {
    let trimmed = label.trim();
    if trimmed.is_empty() {
        return Err(ApiKeyValidationError::EmptyLabel);
    }
    if label.chars().count() > MAX_LABEL_LEN {
        return Err(ApiKeyValidationError::LabelTooLong);
    }
    if label.contains('\0') {
        return Err(ApiKeyValidationError::LabelNullByte);
    }
    Ok(())
}

/// Validate an API key value before it goes to 1Password.
///
/// # Errors
/// Returns an [`ApiKeyValidationError`] if the key is empty, too long, or
/// contains a null byte.
pub fn validate_key(key: &str) -> Result<(), ApiKeyValidationError> {
    if key.is_empty() {
        return Err(ApiKeyValidationError::EmptyKey);
    }
    if key.len() > MAX_KEY_LEN {
        return Err(ApiKeyValidationError::KeyTooLong);
    }
    if key.contains('\0') {
        return Err(ApiKeyValidationError::KeyNullByte);
    }
    Ok(())
}

/// What TARS knows about a provider item beyond 1Password.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct KeyState {
    pub last_validated_at: Option<String>,
    pub last_valid: Option<bool>,
    pub balance: Option<serde_json::Value>,
}

/// Validation state per 1Password item.
pub struct ApiKeyStateStore<'a> {
    conn: &'a Connection,
}

impl<'a> ApiKeyStateStore<'a> {
    #[must_use]
    pub fn new(conn: &'a Connection) -> Self {
        Self { conn }
    }

    /// State for every linked item, by item id.
    pub fn all(&self) -> Result<HashMap<String, KeyState>, DatabaseError> {
        let mut stmt = self.conn.prepare(
            "SELECT op_item_id, last_validated_at, last_valid, balance_json
             FROM api_keys WHERE op_item_id IS NOT NULL",
        )?;
        let rows = stmt.query_map([], |row| {
            Ok((
                row.get::<_, String>(0)?,
                row.get::<_, Option<String>>(1)?,
                row.get::<_, Option<i64>>(2)?,
                row.get::<_, Option<String>>(3)?,
            ))
        })?;
        let mut out = HashMap::new();
        for row in rows {
            let (id, at, valid, balance) = row?;
            out.insert(
                id,
                KeyState {
                    last_validated_at: at,
                    last_valid: valid.map(|v| v != 0),
                    balance: parse_balance(balance.as_deref())?,
                },
            );
        }
        Ok(out)
    }

    pub fn get(&self, op_item_id: &str) -> Result<Option<KeyState>, DatabaseError> {
        Ok(self.all()?.remove(op_item_id))
    }

    /// Record a validation result for an item, creating its row when needed.
    pub fn record_validation(
        &self,
        op_item_id: &str,
        provider_id: &str,
        valid: bool,
        balance: Option<&serde_json::Value>,
    ) -> Result<(), DatabaseError> {
        let balance_json = balance
            .map(serde_json::to_string)
            .transpose()
            .map_err(|e| DatabaseError::Migration(format!("Failed to serialize balance: {e}")))?;
        let now = Utc::now().to_rfc3339();
        let updated = self.conn.execute(
            "UPDATE api_keys SET last_validated_at = ?1, last_valid = ?2, balance_json = ?3,
                    updated_at = ?1
             WHERE op_item_id = ?4",
            params![now, i64::from(valid), balance_json, op_item_id],
        )?;
        if updated == 0 {
            // A state-only row: no ciphertext, label = item id (unique).
            self.conn.execute(
                "INSERT INTO api_keys (provider_id, label, legacy_ciphertext, nonce, op_item_id,
                                       last_validated_at, last_valid, balance_json,
                                       created_at, updated_at)
                 VALUES (?1, ?2, '', '', ?2, ?3, ?4, ?5, ?3, ?3)",
                params![provider_id, op_item_id, now, i64::from(valid), balance_json],
            )?;
        }
        Ok(())
    }

    /// Forget the validation result (the value changed).
    pub fn reset(&self, op_item_id: &str) -> Result<(), DatabaseError> {
        self.conn.execute(
            "UPDATE api_keys SET last_validated_at = NULL, last_valid = NULL, balance_json = NULL
             WHERE op_item_id = ?1",
            params![op_item_id],
        )?;
        Ok(())
    }

    /// Drop an item's state row.
    pub fn delete(&self, op_item_id: &str) -> Result<(), DatabaseError> {
        self.conn.execute(
            "DELETE FROM api_keys WHERE op_item_id = ?1",
            params![op_item_id],
        )?;
        Ok(())
    }

    /// The provider stored for an item's row, if any.
    pub fn provider_of(&self, op_item_id: &str) -> Result<Option<String>, DatabaseError> {
        self.conn
            .query_row(
                "SELECT provider_id FROM api_keys WHERE op_item_id = ?1",
                params![op_item_id],
                |r| r.get(0),
            )
            .optional()
            .map_err(Into::into)
    }
}

fn parse_balance(raw: Option<&str>) -> Result<Option<serde_json::Value>, DatabaseError> {
    match raw {
        None => Ok(None),
        Some(s) => serde_json::from_str(s)
            .map(Some)
            .map_err(|e| DatabaseError::Migration(format!("Failed to parse balance_json: {e}"))),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::storage::db::Database;

    #[test]
    fn validate_label_rules() {
        assert!(validate_label("work").is_ok());
        assert!(matches!(
            validate_label("   "),
            Err(ApiKeyValidationError::EmptyLabel)
        ));
        assert!(matches!(
            validate_label("a\0b"),
            Err(ApiKeyValidationError::LabelNullByte)
        ));
        let long = "x".repeat(MAX_LABEL_LEN + 1);
        assert!(matches!(
            validate_label(&long),
            Err(ApiKeyValidationError::LabelTooLong)
        ));
    }

    #[test]
    fn validate_key_rules() {
        assert!(validate_key("sk-test-123").is_ok());
        assert!(matches!(
            validate_key(""),
            Err(ApiKeyValidationError::EmptyKey)
        ));
        assert!(matches!(
            validate_key("a\0b"),
            Err(ApiKeyValidationError::KeyNullByte)
        ));
    }

    #[test]
    fn state_round_trip() {
        let db = Database::in_memory().unwrap();
        let store = ApiKeyStateStore::new(db.connection());
        assert!(store.get("item1").unwrap().is_none());
        let balance = serde_json::json!({"total": "1.00"});
        store
            .record_validation("item1", "deepseek", true, Some(&balance))
            .unwrap();
        let st = store.get("item1").unwrap().unwrap();
        assert_eq!(st.last_valid, Some(true));
        assert_eq!(st.balance, Some(balance));
        store
            .record_validation("item1", "deepseek", false, None)
            .unwrap();
        assert_eq!(store.get("item1").unwrap().unwrap().last_valid, Some(false));
        assert_eq!(
            store.provider_of("item1").unwrap().as_deref(),
            Some("deepseek")
        );
        store.reset("item1").unwrap();
        assert_eq!(store.get("item1").unwrap().unwrap().last_valid, None);
        store.delete("item1").unwrap();
        assert!(store.all().unwrap().is_empty());
    }
}
