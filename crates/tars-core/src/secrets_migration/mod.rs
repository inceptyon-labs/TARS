//! The one-time move of TARS's own encrypted secrets into 1Password.
//!
//! Before 1Password, `api_keys`, `project_secrets` and
//! `developer_credentials` held AES-256-GCM ciphertext. This module is the
//! only reader of those columns: it decrypts a row for the move, records the
//! 1Password item it went to, and clears the ciphertext once the value in
//! 1Password has been verified. A cleared row has empty ciphertext columns
//! (the columns are `NOT NULL` in the original schema).

pub mod legacy_crypto;

use crate::onepassword::SecretValue;
use crate::storage::db::DatabaseError;
use rusqlite::{params, Connection, OptionalExtension};
use serde::Serialize;

/// Rows that still hold ciphertext.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize)]
pub struct LegacyCounts {
    pub api_keys: usize,
    pub project_secrets: usize,
    pub developer_credentials: usize,
}

impl LegacyCounts {
    pub fn total(&self) -> usize {
        self.api_keys + self.project_secrets + self.developer_credentials
    }
}

struct Table {
    name: &'static str,
    cipher: &'static str,
}

const API_KEYS: Table = Table {
    name: "api_keys",
    cipher: "legacy_ciphertext",
};
const PROJECT_SECRETS: Table = Table {
    name: "project_secrets",
    cipher: "legacy_ciphertext",
};
const DEVELOPER_CREDENTIALS: Table = Table {
    name: "developer_credentials",
    cipher: "legacy_ciphertext",
};

fn count(conn: &Connection, t: &Table) -> Result<usize, DatabaseError> {
    let n: i64 = conn.query_row(
        &format!(
            "SELECT COUNT(*) FROM {} WHERE {} IS NOT NULL AND {} <> ''",
            t.name, t.cipher, t.cipher
        ),
        [],
        |r| r.get(0),
    )?;
    Ok(usize::try_from(n).unwrap_or(0))
}

pub fn remaining(conn: &Connection) -> Result<LegacyCounts, DatabaseError> {
    Ok(LegacyCounts {
        api_keys: count(conn, &API_KEYS)?,
        project_secrets: count(conn, &PROJECT_SECRETS)?,
        developer_credentials: count(conn, &DEVELOPER_CREDENTIALS)?,
    })
}

fn decrypt_row(conn: &Connection, t: &Table, id: i64) -> Result<SecretValue, DatabaseError> {
    let row: Option<(String, String)> = conn
        .query_row(
            &format!("SELECT {}, nonce FROM {} WHERE id = ?1", t.cipher, t.name),
            params![id],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )
        .optional()?;
    let (cipher, nonce) =
        row.ok_or_else(|| DatabaseError::Migration(format!("{} row {id} not found", t.name)))?;
    if cipher.is_empty() {
        return Err(DatabaseError::Migration(format!(
            "{} row {id} has already been moved to 1Password",
            t.name
        )));
    }
    legacy_crypto::decrypt(&nonce, &cipher)
        .map(SecretValue::new)
        .map_err(|e| {
            DatabaseError::Migration(format!("Failed to decrypt {} row {id}: {e}", t.name))
        })
}

fn clear_row(conn: &Connection, t: &Table, id: i64) -> Result<(), DatabaseError> {
    conn.execute(
        &format!(
            "UPDATE {} SET {} = '', nonce = '' WHERE id = ?1",
            t.name, t.cipher
        ),
        params![id],
    )?;
    Ok(())
}

// ── api_keys ──────────────────────────────────────────────────────────

#[derive(Debug, Clone)]
pub struct LegacyApiKey {
    pub id: i64,
    pub provider_id: String,
    pub label: String,
    /// Set once the row has been linked to (or created as) a 1Password item.
    pub op_item_id: Option<String>,
}

pub fn legacy_api_keys(conn: &Connection) -> Result<Vec<LegacyApiKey>, DatabaseError> {
    let mut stmt = conn.prepare(
        "SELECT id, provider_id, label, op_item_id FROM api_keys
         WHERE legacy_ciphertext IS NOT NULL AND legacy_ciphertext <> '' ORDER BY id",
    )?;
    let rows = stmt.query_map([], |r| {
        Ok(LegacyApiKey {
            id: r.get(0)?,
            provider_id: r.get(1)?,
            label: r.get(2)?,
            op_item_id: r.get(3)?,
        })
    })?;
    rows.collect::<Result<Vec<_>, _>>().map_err(Into::into)
}

pub fn decrypt_api_key(conn: &Connection, id: i64) -> Result<SecretValue, DatabaseError> {
    decrypt_row(conn, &API_KEYS, id)
}

/// Link a row to its 1Password item. Returns false when another row already
/// holds that item (two TARS keys with the same value): the row is then a
/// duplicate whose ciphertext can simply be cleared.
pub fn link_api_key(conn: &Connection, id: i64, op_item_id: &str) -> Result<bool, DatabaseError> {
    let updated = conn.execute(
        "UPDATE api_keys SET op_item_id = ?1 WHERE id = ?2
           AND NOT EXISTS (SELECT 1 FROM api_keys WHERE op_item_id = ?1 AND id <> ?2)",
        params![op_item_id, id],
    )?;
    Ok(updated > 0)
}

pub fn clear_api_key_ciphertext(conn: &Connection, id: i64) -> Result<(), DatabaseError> {
    clear_row(conn, &API_KEYS, id)
}

// ── project_secrets ───────────────────────────────────────────────────

#[derive(Debug, Clone)]
pub struct LegacyProjectSecret {
    pub id: i64,
    pub project_id: String,
    pub name: String,
    pub op_item_id: Option<String>,
    pub op_field: Option<String>,
}

/// A decrypted project secret: `{key, url, notes}`.
#[derive(Debug, Clone)]
pub struct LegacySecretData {
    pub key: SecretValue,
    pub url: SecretValue,
    pub notes: SecretValue,
}

pub fn legacy_project_secrets(
    conn: &Connection,
) -> Result<Vec<LegacyProjectSecret>, DatabaseError> {
    let mut stmt = conn.prepare(
        "SELECT id, project_id, name, op_item_id, op_field FROM project_secrets
         WHERE legacy_ciphertext IS NOT NULL AND legacy_ciphertext <> '' ORDER BY id",
    )?;
    let rows = stmt.query_map([], |r| {
        Ok(LegacyProjectSecret {
            id: r.get(0)?,
            project_id: r.get(1)?,
            name: r.get(2)?,
            op_item_id: r.get(3)?,
            op_field: r.get(4)?,
        })
    })?;
    rows.collect::<Result<Vec<_>, _>>().map_err(Into::into)
}

/// How many of a project's secrets are still in the old store.
pub fn legacy_project_secret_count(
    conn: &Connection,
    project_id: &str,
) -> Result<usize, DatabaseError> {
    let n: i64 = conn.query_row(
        "SELECT COUNT(*) FROM project_secrets
         WHERE project_id = ?1 AND legacy_ciphertext IS NOT NULL AND legacy_ciphertext <> ''",
        params![project_id],
        |r| r.get(0),
    )?;
    Ok(usize::try_from(n).unwrap_or(0))
}

pub fn decrypt_project_secret(
    conn: &Connection,
    id: i64,
) -> Result<LegacySecretData, DatabaseError> {
    let json = decrypt_row(conn, &PROJECT_SECRETS, id)?;
    let v: serde_json::Value = serde_json::from_str(json.expose())
        .map_err(|_| DatabaseError::Migration(format!("project secret {id} is not JSON")))?;
    let get = |k: &str| SecretValue::new(v.get(k).and_then(|x| x.as_str()).unwrap_or(""));
    Ok(LegacySecretData {
        key: get("key"),
        url: get("url"),
        notes: get("notes"),
    })
}

pub fn link_project_secret(
    conn: &Connection,
    id: i64,
    op_item_id: &str,
    op_section_id: &str,
    op_field: &str,
) -> Result<(), DatabaseError> {
    conn.execute(
        "UPDATE project_secrets SET op_item_id = ?1, op_section_id = ?2, op_field = ?3 WHERE id = ?4",
        params![op_item_id, op_section_id, op_field, id],
    )?;
    Ok(())
}

pub fn clear_project_secret_ciphertext(conn: &Connection, id: i64) -> Result<(), DatabaseError> {
    clear_row(conn, &PROJECT_SECRETS, id)
}

// ── developer_credentials ─────────────────────────────────────────────

#[derive(Debug, Clone)]
pub struct LegacyDeveloperCredential {
    pub id: i64,
    pub provider: String,
    pub credential_type: String,
    pub label: String,
    pub metadata: serde_json::Value,
    pub op_item_id: Option<String>,
    pub op_kind: Option<String>,
}

pub fn legacy_developer_credentials(
    conn: &Connection,
) -> Result<Vec<LegacyDeveloperCredential>, DatabaseError> {
    let mut stmt = conn.prepare(
        "SELECT id, provider, credential_type, label, metadata_json, op_item_id, op_kind
         FROM developer_credentials
         WHERE legacy_ciphertext IS NOT NULL AND legacy_ciphertext <> '' ORDER BY id",
    )?;
    let rows = stmt.query_map([], |r| {
        let metadata: String = r.get(4)?;
        Ok(LegacyDeveloperCredential {
            id: r.get(0)?,
            provider: r.get(1)?,
            credential_type: r.get(2)?,
            label: r.get(3)?,
            metadata: serde_json::from_str(&metadata).unwrap_or_default(),
            op_item_id: r.get(5)?,
            op_kind: r.get(6)?,
        })
    })?;
    rows.collect::<Result<Vec<_>, _>>().map_err(Into::into)
}

pub fn decrypt_developer_credential(
    conn: &Connection,
    id: i64,
) -> Result<SecretValue, DatabaseError> {
    decrypt_row(conn, &DEVELOPER_CREDENTIALS, id)
}

pub fn link_developer_credential(
    conn: &Connection,
    id: i64,
    op_item_id: &str,
    op_kind: &str,
) -> Result<(), DatabaseError> {
    conn.execute(
        "UPDATE developer_credentials SET op_item_id = ?1, op_kind = ?2 WHERE id = ?3",
        params![op_item_id, op_kind, id],
    )?;
    Ok(())
}

pub fn clear_developer_credential_ciphertext(
    conn: &Connection,
    id: i64,
) -> Result<(), DatabaseError> {
    clear_row(conn, &DEVELOPER_CREDENTIALS, id)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::storage::db::Database;

    #[test]
    fn decrypt_link_and_clear_round_trip() {
        let db = Database::in_memory().unwrap();
        let conn = db.connection();
        let (nonce, cipher) = legacy_crypto::encrypt("sk-legacy-123").unwrap();
        conn.execute(
            "INSERT INTO api_keys (provider_id, label, legacy_ciphertext, nonce, created_at, updated_at)
             VALUES ('openai', 'work', ?1, ?2, 'now', 'now')",
            params![cipher, nonce],
        )
        .unwrap();
        assert_eq!(remaining(conn).unwrap().api_keys, 1);
        let rows = legacy_api_keys(conn).unwrap();
        assert_eq!(rows.len(), 1);
        assert_eq!(
            decrypt_api_key(conn, rows[0].id).unwrap().expose(),
            "sk-legacy-123"
        );
        assert!(link_api_key(conn, rows[0].id, "opitem1").unwrap());
        assert_eq!(
            legacy_api_keys(conn).unwrap()[0].op_item_id.as_deref(),
            Some("opitem1")
        );
        clear_api_key_ciphertext(conn, rows[0].id).unwrap();
        assert_eq!(remaining(conn).unwrap().total(), 0);
        assert!(decrypt_api_key(conn, rows[0].id).is_err());
    }

    #[test]
    fn project_secret_json_is_split() {
        let db = Database::in_memory().unwrap();
        let conn = db.connection();
        conn.execute(
            "INSERT INTO projects (id, name, path, data, created_at, updated_at) VALUES ('p1', 'x', '/x', '{}', 'now', 'now')",
            [],
        )
        .unwrap();
        let (nonce, cipher) =
            legacy_crypto::encrypt(r#"{"key":"k1","url":"https://u","notes":"n"}"#).unwrap();
        conn.execute(
            "INSERT INTO project_secrets (project_id, name, legacy_ciphertext, nonce, created_at, updated_at)
             VALUES ('p1', 'Stripe', ?1, ?2, 'now', 'now')",
            params![cipher, nonce],
        )
        .unwrap();
        assert_eq!(legacy_project_secret_count(conn, "p1").unwrap(), 1);
        assert_eq!(legacy_project_secret_count(conn, "p2").unwrap(), 0);
        let row = &legacy_project_secrets(conn).unwrap()[0];
        let data = decrypt_project_secret(conn, row.id).unwrap();
        assert_eq!(data.key.expose(), "k1");
        assert_eq!(data.url.expose(), "https://u");
        assert_eq!(data.notes.expose(), "n");
    }
}
