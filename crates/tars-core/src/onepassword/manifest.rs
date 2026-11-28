//! env2op's local state, read and written so TARS and env2op stay
//! interoperable: either can create a provider item the other later reuses by
//! the sha256 of its value.
//!
//! - `~/.config/env2op/manifest.json`: `providers` (value sha256 -> item) and
//!   `projects` (repo -> Secure Note id). Holds hashes and ids, no values.
//! - `~/.config/env2op/uranus.json`: Uranus service -> Document id.

use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};
use std::collections::BTreeMap;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::{Mutex, PoisonError};

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ProviderEntry {
    pub id: String,
    pub title: String,
    #[serde(default = "default_vault")]
    pub vault: String,
}

fn default_vault() -> String {
    super::VAULT.to_string()
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct Manifest {
    /// value sha256 -> provider item
    #[serde(default)]
    pub providers: BTreeMap<String, ProviderEntry>,
    /// repo name -> project Secure Note id
    #[serde(default)]
    pub projects: BTreeMap<String, String>,
    /// Keys TARS doesn't know, kept as they are.
    #[serde(flatten)]
    pub extra: Map<String, Value>,
}

/// Serializes read-modify-write cycles within this process.
static MANIFEST_LOCK: Mutex<()> = Mutex::new(());

fn config_dir() -> Option<PathBuf> {
    dirs::home_dir().map(|h| h.join(".config").join("env2op"))
}

/// `$ENV2OP_MANIFEST` or `~/.config/env2op/manifest.json`.
pub fn manifest_path() -> Option<PathBuf> {
    std::env::var_os("ENV2OP_MANIFEST")
        .map(PathBuf::from)
        .or_else(|| config_dir().map(|d| d.join("manifest.json")))
}

/// `$ENV2OP_URANUS` or `~/.config/env2op/uranus.json`.
pub fn uranus_path() -> Option<PathBuf> {
    std::env::var_os("ENV2OP_URANUS")
        .map(PathBuf::from)
        .or_else(|| config_dir().map(|d| d.join("uranus.json")))
}

impl Manifest {
    /// Load from `path`; a missing file is an empty manifest.
    pub fn load(path: &Path) -> Result<Self, String> {
        match std::fs::read(path) {
            Ok(bytes) => serde_json::from_slice(&bytes)
                .map_err(|e| format!("{} is not valid JSON: {e}", path.display())),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(Self::default()),
            Err(e) => Err(format!("Failed to read {}: {e}", path.display())),
        }
    }

    pub fn load_default() -> Result<Self, String> {
        match manifest_path() {
            Some(p) => Self::load(&p),
            None => Ok(Self::default()),
        }
    }

    /// Write atomically with mode 0600 (directory 0700), as env2op does.
    pub fn save(&self, path: &Path) -> Result<(), String> {
        let bytes = serde_json::to_vec_pretty(self)
            .map_err(|e| format!("Failed to serialize env2op manifest: {e}"))?;
        write_private(path, &bytes)
    }

    /// Load, apply `f`, save: one locked cycle against the default path.
    pub fn update<T>(f: impl FnOnce(&mut Self) -> T) -> Result<T, String> {
        let _guard = MANIFEST_LOCK.lock().unwrap_or_else(PoisonError::into_inner);
        let path = manifest_path().ok_or("Cannot find the home directory")?;
        let mut manifest = Self::load(&path)?;
        let out = f(&mut manifest);
        manifest.save(&path)?;
        Ok(out)
    }

    /// The provider item already holding a value with this sha256.
    pub fn provider_by_hash(&self, sha256: &str) -> Option<&ProviderEntry> {
        self.providers.get(sha256)
    }

    /// Record a provider item under its value's hash, replacing whatever the
    /// item was recorded under before (a rotated value).
    pub fn set_provider(&mut self, sha256: &str, entry: ProviderEntry) {
        self.providers.retain(|_, e| e.id != entry.id);
        self.providers.insert(sha256.to_string(), entry);
    }

    pub fn remove_provider_item(&mut self, item_id: &str) {
        self.providers.retain(|_, e| e.id != item_id);
    }

    pub fn rename_provider_item(&mut self, item_id: &str, title: &str) {
        for e in self.providers.values_mut() {
            if e.id == item_id {
                e.title = title.to_string();
            }
        }
    }
}

fn write_private(path: &Path, bytes: &[u8]) -> Result<(), String> {
    let dir = path.parent().ok_or("Bad manifest path")?;
    std::fs::create_dir_all(dir).map_err(|e| format!("Failed to create {}: {e}", dir.display()))?;
    let tmp = path.with_extension("json.tmp");
    {
        let mut opts = std::fs::OpenOptions::new();
        opts.write(true).create(true).truncate(true);
        #[cfg(unix)]
        {
            use std::os::unix::fs::{OpenOptionsExt, PermissionsExt};
            opts.mode(0o600);
            let _ = std::fs::set_permissions(dir, std::fs::Permissions::from_mode(0o700));
        }
        let mut f = opts
            .open(&tmp)
            .map_err(|e| format!("Failed to write {}: {e}", tmp.display()))?;
        f.write_all(bytes)
            .map_err(|e| format!("Failed to write {}: {e}", tmp.display()))?;
    }
    std::fs::rename(&tmp, path).map_err(|e| format!("Failed to replace {}: {e}", path.display()))
}

/// One Uranus service in `uranus.json`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct UranusEntry {
    pub doc: String,
    #[serde(default)]
    pub title: String,
    #[serde(default)]
    pub imported: String,
}

/// Service name -> document, sorted by name.
pub fn load_uranus() -> Result<BTreeMap<String, UranusEntry>, String> {
    let Some(path) = uranus_path() else {
        return Ok(BTreeMap::new());
    };
    match std::fs::read(&path) {
        Ok(bytes) => serde_json::from_slice(&bytes)
            .map_err(|e| format!("{} is not valid JSON: {e}", path.display())),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(BTreeMap::new()),
        Err(e) => Err(format!("Failed to read {}: {e}", path.display())),
    }
}

/// Write `uranus.json` (atomic, 0600), as env2op does.
pub fn save_uranus(registry: &BTreeMap<String, UranusEntry>) -> Result<(), String> {
    let path = uranus_path().ok_or("Cannot find the home directory")?;
    let bytes = serde_json::to_vec_pretty(registry)
        .map_err(|e| format!("Failed to serialize uranus.json: {e}"))?;
    write_private(&path, &bytes)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn round_trip_keeps_unknown_keys() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("env2op").join("manifest.json");
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(
            &path,
            r#"{"providers": {"abc": {"id": "i1", "title": "Anthropic · main", "vault": "Dev"}},
                "projects": {"memento": "p1"}, "future": [1, 2]}"#,
        )
        .unwrap();
        let mut m = Manifest::load(&path).unwrap();
        assert_eq!(m.provider_by_hash("abc").unwrap().id, "i1");
        m.set_provider(
            "def",
            ProviderEntry {
                id: "i1".into(),
                title: "Anthropic · main".into(),
                vault: "Dev".into(),
            },
        );
        assert!(
            m.provider_by_hash("abc").is_none(),
            "rotation drops the old hash"
        );
        m.save(&path).unwrap();
        let back = Manifest::load(&path).unwrap();
        assert_eq!(back.extra.get("future"), Some(&serde_json::json!([1, 2])));
        assert_eq!(back.projects.get("memento").map(String::as_str), Some("p1"));
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let mode = std::fs::metadata(&path).unwrap().permissions().mode() & 0o777;
            assert_eq!(mode, 0o600);
        }
    }

    #[test]
    fn missing_file_is_empty() {
        let dir = tempfile::tempdir().unwrap();
        let m = Manifest::load(&dir.path().join("nope.json")).unwrap();
        assert!(m.providers.is_empty() && m.projects.is_empty());
    }
}
