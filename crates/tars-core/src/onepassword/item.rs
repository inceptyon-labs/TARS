//! 1Password item shapes.
//!
//! [`ItemSummary`] and [`ItemMeta`] are what TARS caches and sends to the
//! webview. Neither has a `value` (or `additional_information`, which can
//! hold a username or note text) field, so deserializing `op` output into
//! them discards every value. [`FullItem`] is the complete item JSON, values
//! included, for read-modify-write edits inside the backend only.

use super::secret::SecretValue;
use serde::{Deserialize, Serialize};
use serde_json::{json, Map, Value};
use std::fmt;

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct VaultRef {
    #[serde(default)]
    pub id: String,
    #[serde(default)]
    pub name: String,
}

/// One row of `op item list`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ItemSummary {
    pub id: String,
    #[serde(default)]
    pub title: String,
    #[serde(default)]
    pub tags: Vec<String>,
    #[serde(default)]
    pub category: String,
    #[serde(default)]
    pub vault: VaultRef,
    #[serde(default)]
    pub version: u64,
    #[serde(default)]
    pub created_at: String,
    #[serde(default)]
    pub updated_at: String,
}

impl ItemSummary {
    /// Values of the tags that start with `prefix` (`"repo:"` -> repo names).
    pub fn tag_values(&self, prefix: &str) -> Vec<String> {
        tag_values(&self.tags, prefix)
    }
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct SectionMeta {
    #[serde(default)]
    pub id: String,
    #[serde(default)]
    pub label: String,
}

/// A field without its value.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct FieldMeta {
    pub id: String,
    #[serde(rename = "type", default)]
    pub kind: String,
    #[serde(default)]
    pub purpose: Option<String>,
    #[serde(default)]
    pub label: String,
    #[serde(default)]
    pub section: Option<SectionMeta>,
    #[serde(default)]
    pub reference: Option<String>,
}

impl FieldMeta {
    pub fn section_id(&self) -> Option<&str> {
        self.section.as_ref().map(|s| s.id.as_str())
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct FileMeta {
    pub id: String,
    #[serde(default)]
    pub name: String,
    #[serde(default)]
    pub size: u64,
}

/// `op item get` without values.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ItemMeta {
    pub id: String,
    #[serde(default)]
    pub title: String,
    #[serde(default)]
    pub tags: Vec<String>,
    #[serde(default)]
    pub category: String,
    #[serde(default)]
    pub vault: VaultRef,
    #[serde(default)]
    pub version: u64,
    #[serde(default)]
    pub created_at: String,
    #[serde(default)]
    pub updated_at: String,
    #[serde(default)]
    pub sections: Vec<SectionMeta>,
    #[serde(default)]
    pub fields: Vec<FieldMeta>,
    #[serde(default)]
    pub files: Vec<FileMeta>,
}

impl ItemMeta {
    pub fn tag_values(&self, prefix: &str) -> Vec<String> {
        tag_values(&self.tags, prefix)
    }

    /// The field a reference's `[section/]field` part points at. `op` matches
    /// a section by id or label and a field by id or label.
    pub fn resolve_field(&self, section: Option<&str>, field: &str) -> Option<&FieldMeta> {
        self.fields.iter().find(|f| {
            let section_ok = match section {
                None => true,
                Some(s) => f
                    .section
                    .as_ref()
                    .is_some_and(|fs| fs.id == s || fs.label == s),
            };
            section_ok && (f.id == field || f.label == field)
        })
    }
}

fn tag_values(tags: &[String], prefix: &str) -> Vec<String> {
    tags.iter()
        .filter_map(|t| t.strip_prefix(prefix))
        .map(str::to_string)
        .collect()
}

/// A complete item, values included. Lives in backend memory only: no
/// `Serialize`, redacted `Debug`.
#[derive(Clone)]
pub struct FullItem(Value);

impl fmt::Debug for FullItem {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("FullItem(<redacted>)")
    }
}

impl FullItem {
    pub fn from_value(value: Value) -> Self {
        Self(value)
    }

    /// A new item in env2op's shape.
    pub fn new(title: &str, category: &str, tags: &[String]) -> Self {
        Self(json!({
            "title": title,
            "category": category,
            "tags": tags,
            "sections": [],
            "fields": [],
        }))
    }

    pub(crate) fn to_json_bytes(&self) -> Vec<u8> {
        serde_json::to_vec(&self.0).unwrap_or_default()
    }

    /// The value-free view of this item.
    pub fn meta(&self) -> Option<ItemMeta> {
        serde_json::from_value(self.0.clone()).ok()
    }

    /// Every string value in the item, for redacting error messages.
    pub fn secret_strings(&self) -> Vec<String> {
        self.fields()
            .iter()
            .filter_map(|f| f.get("value").and_then(Value::as_str))
            .filter(|v| !v.is_empty())
            .map(str::to_string)
            .collect()
    }

    fn fields(&self) -> Vec<Value> {
        self.0
            .get("fields")
            .and_then(Value::as_array)
            .cloned()
            .unwrap_or_default()
    }

    fn fields_mut(&mut self) -> &mut Vec<Value> {
        self.array_mut("fields")
    }

    fn array_mut(&mut self, key: &str) -> &mut Vec<Value> {
        let entry = self
            .object_mut()
            .entry(key)
            .or_insert_with(|| Value::Array(Vec::new()));
        if !entry.is_array() {
            *entry = Value::Array(Vec::new());
        }
        entry.as_array_mut().expect("just made it an array")
    }

    fn object_mut(&mut self) -> &mut Map<String, Value> {
        if !self.0.is_object() {
            self.0 = Value::Object(Map::new());
        }
        self.0.as_object_mut().expect("item is an object")
    }

    /// Value of the field with this id.
    pub fn field_value(&self, field_id: &str) -> Option<SecretValue> {
        self.fields()
            .iter()
            .find(|f| f.get("id").and_then(Value::as_str) == Some(field_id))
            .map(|f| SecretValue::new(f.get("value").and_then(Value::as_str).unwrap_or("")))
    }

    /// Value of the field a reference's `[section/]field` part points at.
    pub fn resolve_value(&self, section: Option<&str>, field: &str) -> Option<SecretValue> {
        let meta = self.meta()?;
        let id = meta.resolve_field(section, field)?.id.clone();
        self.field_value(&id)
    }

    pub fn has_field(&self, field_id: &str) -> bool {
        self.fields()
            .iter()
            .any(|f| f.get("id").and_then(Value::as_str) == Some(field_id))
    }

    /// Set an existing field's value. Returns false when there is no such field.
    pub fn set_field_value(&mut self, field_id: &str, value: &SecretValue) -> bool {
        for f in self.fields_mut() {
            if f.get("id").and_then(Value::as_str) == Some(field_id) {
                f["value"] = Value::String(value.expose().to_string());
                return true;
            }
        }
        false
    }

    /// Set an existing field's label.
    pub fn set_field_label(&mut self, field_id: &str, label: &str) -> bool {
        for f in self.fields_mut() {
            if f.get("id").and_then(Value::as_str) == Some(field_id) {
                f["label"] = Value::String(label.to_string());
                if let Some(obj) = f.as_object_mut() {
                    // op derives the reference from the label; drop the stale one.
                    obj.remove("reference");
                }
                return true;
            }
        }
        false
    }

    /// Add a section unless one with this id exists.
    pub fn ensure_section(&mut self, id: &str, label: &str) {
        let list = self.array_mut("sections");
        if !list
            .iter()
            .any(|s| s.get("id").and_then(Value::as_str) == Some(id))
        {
            list.push(json!({ "id": id, "label": label }));
        }
    }

    /// Append a field. `kind` is an op field type (`CONCEALED`, `STRING`, `URL`).
    pub fn push_field(
        &mut self,
        id: &str,
        label: &str,
        kind: &str,
        section: Option<(&str, &str)>,
        value: &SecretValue,
    ) {
        let mut field = json!({
            "id": id,
            "label": label,
            "type": kind,
            "value": value.expose(),
        });
        if let Some((sid, slabel)) = section {
            field["section"] = json!({ "id": sid, "label": slabel });
        }
        self.fields_mut().push(field);
    }

    /// Remove fields by id. Returns how many were removed.
    pub fn remove_fields(&mut self, ids: &[&str]) -> usize {
        let fields = self.fields_mut();
        let before = fields.len();
        fields.retain(|f| {
            !f.get("id")
                .and_then(Value::as_str)
                .is_some_and(|id| ids.contains(&id))
        });
        before - fields.len()
    }

    /// Drop sections that no field uses any more.
    pub fn prune_empty_sections(&mut self) {
        let used: Vec<String> = self
            .fields()
            .iter()
            .filter_map(|f| f.pointer("/section/id").and_then(Value::as_str))
            .map(str::to_string)
            .collect();
        if let Some(sections) = self
            .object_mut()
            .get_mut("sections")
            .and_then(Value::as_array_mut)
        {
            sections.retain(|s| {
                s.get("id")
                    .and_then(Value::as_str)
                    .is_some_and(|id| used.iter().any(|u| u == id))
            });
        }
    }

    /// Set the notes field (`notesPlain`), creating it when missing.
    pub fn set_notes(&mut self, text: &str) {
        let value = SecretValue::new(text);
        if !self.set_field_value("notesPlain", &value) {
            let mut field = json!({
                "id": "notesPlain",
                "type": "STRING",
                "purpose": "NOTES",
                "label": "notesPlain",
            });
            field["value"] = Value::String(text.to_string());
            self.fields_mut().push(field);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample_get_output() -> &'static str {
        r#"{
          "id": "wiarbww4go4rramcnwlh4owtca",
          "title": "gulfcoasthackers",
          "tags": ["env2op", "repo:gulfcoasthackers"],
          "version": 1,
          "vault": {"id": "hftk", "name": "Dev"},
          "category": "SECURE_NOTE",
          "additional_information": "Imported by env2op",
          "sections": [{"id": "common", "label": "common"}, {"id": "apps_api_env", "label": "apps/api/.env"}],
          "fields": [
            {"id": "notesPlain", "type": "STRING", "purpose": "NOTES", "label": "notesPlain", "value": "note text"},
            {"id": "common__JWT_SECRET", "section": {"id": "common", "label": "common"},
             "type": "CONCEALED", "label": "JWT_SECRET", "value": "super-secret-jwt",
             "reference": "op://Dev/gulfcoasthackers/common/JWT_SECRET"}
          ]
        }"#
    }

    #[test]
    fn meta_parse_drops_every_value() {
        let meta: ItemMeta = serde_json::from_str(sample_get_output()).unwrap();
        let back = serde_json::to_string(&meta).unwrap();
        assert!(!back.contains("super-secret-jwt"));
        assert!(!back.contains("note text"));
        assert!(!back.contains("Imported by env2op"));
        assert_eq!(meta.fields.len(), 2);
        assert_eq!(meta.tag_values("repo:"), vec!["gulfcoasthackers"]);
    }

    #[test]
    fn resolve_field_by_section_id_or_label() {
        let meta: ItemMeta = serde_json::from_str(sample_get_output()).unwrap();
        assert!(meta.resolve_field(Some("common"), "JWT_SECRET").is_some());
        assert!(meta
            .resolve_field(Some("common"), "common__JWT_SECRET")
            .is_some());
        assert!(meta
            .resolve_field(Some("apps_api_env"), "JWT_SECRET")
            .is_none());
        assert!(meta.resolve_field(None, "notesPlain").is_some());
    }

    #[test]
    fn full_item_edits() {
        let mut item = FullItem::from_value(serde_json::from_str(sample_get_output()).unwrap());
        assert_eq!(
            item.resolve_value(Some("common"), "JWT_SECRET")
                .unwrap()
                .expose(),
            "super-secret-jwt"
        );
        assert!(item.set_field_value("common__JWT_SECRET", &SecretValue::new("rotated")));
        item.ensure_section("tars", "tars");
        item.ensure_section("tars", "tars");
        item.push_field(
            "tars__api",
            "API",
            "CONCEALED",
            Some(("tars", "tars")),
            &SecretValue::new("v"),
        );
        let meta = item.meta().unwrap();
        assert_eq!(meta.sections.iter().filter(|s| s.id == "tars").count(), 1);
        assert!(item.secret_strings().contains(&"rotated".to_string()));
        assert_eq!(item.remove_fields(&["tars__api"]), 1);
        item.prune_empty_sections();
        let meta = item.meta().unwrap();
        assert!(meta.sections.iter().all(|s| s.id != "tars"));
        assert!(meta.sections.iter().all(|s| s.id != "apps_api_env"));
        assert!(format!("{item:?}").contains("redacted"));
    }
}
