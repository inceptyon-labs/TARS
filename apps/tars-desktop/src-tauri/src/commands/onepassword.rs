//! 1Password status, plus what the key, secret, env and Uranus commands share:
//! running `op` off the async runtime, and finding where an item is used
//! (env templates in repos, Uranus env documents).

use serde::Serialize;
use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::path::{Path, PathBuf};
use std::sync::{Mutex, OnceLock, PoisonError};
use tars_core::onepassword::manifest::{load_uranus, Manifest};
use tars_core::onepassword::template::{self, OpRef, TemplateLine};
use tars_core::onepassword::{FullItem, ItemMeta, Op, OpError, OpStatus};
use tars_core::storage::ProjectStore;
use tauri::State;

use crate::state::AppState;

/// Run blocking `op` work on a worker thread (a call can wait on Touch ID).
pub(crate) async fn with_op<T, F>(f: F) -> Result<T, String>
where
    T: Send + 'static,
    F: FnOnce(&Op) -> Result<T, String> + Send + 'static,
{
    tokio::task::spawn_blocking(move || {
        let op = Op::locate().map_err(|e| e.to_string())?;
        f(&op)
    })
    .await
    .map_err(|e| format!("Task failed: {e}"))?
}

/// 1Password item ids are short lowercase alphanumerics. Checked before an
/// id goes into an `op://` reference or an argument.
pub(crate) fn check_item_id(id: &str) -> Result<(), String> {
    if !id.is_empty() && id.len() <= 64 && id.chars().all(|c| c.is_ascii_alphanumeric()) {
        Ok(())
    } else {
        Err(format!("Not a 1Password item id: {id:?}"))
    }
}

/// Status from the last `op` call; never prompts.
#[tauri::command]
pub fn op_status() -> OpStatus {
    Op::passive_status()
}

/// Make an authorized call (Touch ID when needed) and report the status.
#[tauri::command]
pub async fn op_connect() -> Result<OpStatus, String> {
    tokio::task::spawn_blocking(|| match Op::locate() {
        Ok(op) => op.connect(),
        Err(_) => OpStatus::Missing,
    })
    .await
    .map_err(|e| format!("Task failed: {e}"))
}

// ── project items ────────────────────────────────────────────────────

/// A TARS project's repo name (its directory name) and path.
pub(crate) fn project_repo(
    state: &State<'_, AppState>,
    project_id: &str,
) -> Result<(String, PathBuf), String> {
    let uuid = uuid::Uuid::parse_str(project_id).map_err(|e| format!("Invalid UUID: {e}"))?;
    let project = state.with_db(|db| {
        ProjectStore::new(db.connection())
            .get(uuid)
            .map_err(|e| format!("Failed to load project: {e}"))?
            .ok_or_else(|| format!("Project not found: {project_id}"))
    })?;
    let repo = dir_name(&project.path);
    if repo.is_empty() {
        return Err("Project path has no directory name".to_string());
    }
    Ok((repo, project.path))
}

/// The repo's Secure Note (env2op's project item): the manifest's entry, else
/// a Secure Note titled `<repo>` tagged `repo:<repo>`.
pub(crate) fn find_project_item(op: &Op, repo: &str) -> Result<Option<ItemMeta>, String> {
    if let Some(id) = Manifest::load_default()?.projects.get(repo) {
        match op.item_meta(id) {
            Ok(meta) => return Ok(Some(meta)),
            Err(OpError::NotFound(_)) => {}
            Err(e) => return Err(e.to_string()),
        }
    }
    let tag = format!("repo:{repo}");
    let found = op
        .list_items(&[tag.as_str()], &["Secure Note"])
        .map_err(|e| e.to_string())?
        .into_iter()
        .find(|i| i.title == repo);
    match found {
        Some(i) => op.item_meta(&i.id).map(Some).map_err(|e| e.to_string()),
        None => Ok(None),
    }
}

/// The repo's Secure Note, created (and recorded in the manifest) when
/// missing.
pub(crate) fn ensure_project_item(op: &Op, repo: &str) -> Result<ItemMeta, String> {
    if let Some(meta) = find_project_item(op, repo)? {
        return Ok(meta);
    }
    let tags = vec!["env2op".to_string(), format!("repo:{repo}")];
    let mut item = FullItem::new(repo, "SECURE_NOTE", &tags);
    item.set_notes(&format!(
        "Created by TARS on {}.",
        chrono::Utc::now().format("%Y-%m-%d")
    ));
    let meta = op.create_item(&item).map_err(|e| e.to_string())?;
    Manifest::update(|m| {
        m.projects.insert(repo.to_string(), meta.id.clone());
    })?;
    Ok(meta)
}

// ── where items are used ─────────────────────────────────────────────

/// A template line that points at an item.
#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
pub struct TemplateUse {
    /// Repo the template belongs to (directory name).
    pub repo: String,
    /// Template path, absolute.
    pub path: String,
    /// Path relative to the repo.
    pub relative_path: String,
    pub variable: String,
    /// `[section/]field` of the reference.
    pub field: String,
}

#[derive(Debug, Clone, Default, Serialize)]
pub struct ItemUsage {
    /// Repos from the item's `repo:` tags and from templates, sorted.
    pub repos: Vec<String>,
    pub templates: Vec<TemplateUse>,
    /// Uranus services whose env document references the item.
    pub uranus_services: Vec<String>,
}

/// Roots that hold repos: `~/Development` plus every TARS project outside it.
pub(crate) fn scan_roots(state: &State<'_, AppState>) -> Vec<(PathBuf, bool)> {
    let mut roots = Vec::new();
    let dev = dirs::home_dir().map(|h| h.join("Development"));
    if let Some(dev) = dev.as_ref().filter(|d| d.is_dir()) {
        roots.push((dev.clone(), true));
    }
    let projects = state
        .with_db(|db| {
            ProjectStore::new(db.connection())
                .list()
                .map_err(|e| e.to_string())
        })
        .unwrap_or_default();
    for p in projects {
        let inside_dev = dev.as_ref().is_some_and(|d| p.path.starts_with(d));
        if !inside_dev && p.path.is_dir() {
            roots.push((p.path.clone(), false));
        }
    }
    roots
}

/// Every template under the roots, parsed. `(repo, repo_dir, path, lines)`.
pub(crate) type ParsedTemplate = (String, PathBuf, PathBuf, Vec<TemplateLine>);

pub(crate) fn scan_templates(roots: &[(PathBuf, bool)]) -> Vec<ParsedTemplate> {
    let mut out = Vec::new();
    for (root, is_container) in roots {
        for path in template::find_templates(root, if *is_container { 7 } else { 6 }) {
            let (repo, repo_dir) = if *is_container {
                match path
                    .strip_prefix(root)
                    .ok()
                    .and_then(|r| r.components().next())
                {
                    Some(c) => {
                        let name = c.as_os_str().to_string_lossy().into_owned();
                        (name.clone(), root.join(name))
                    }
                    None => continue,
                }
            } else {
                (dir_name(root), root.clone())
            };
            if let Ok(text) = std::fs::read_to_string(&path) {
                out.push((repo, repo_dir, path, template::parse(&text)));
            }
        }
    }
    out
}

pub(crate) fn dir_name(path: &Path) -> String {
    match path.file_name() {
        Some(n) => n.to_string_lossy().into_owned(),
        None => String::new(),
    }
}

fn ref_points_at(r: &OpRef, item_id: &str, title: &str) -> bool {
    r.item == item_id || (!title.is_empty() && r.item == title)
}

pub(crate) fn template_uses(
    templates: &[ParsedTemplate],
    item_id: &str,
    title: &str,
) -> Vec<TemplateUse> {
    let mut uses = Vec::new();
    for (repo, repo_dir, path, lines) in templates {
        for line in lines {
            if let (Some(key), Some(r)) = (line.key(), line.reference()) {
                if ref_points_at(r, item_id, title) {
                    uses.push(TemplateUse {
                        repo: repo.clone(),
                        path: path.display().to_string(),
                        relative_path: path
                            .strip_prefix(repo_dir)
                            .unwrap_or(path)
                            .display()
                            .to_string(),
                        variable: key.to_string(),
                        field: r.path(),
                    });
                }
            }
        }
    }
    uses
}

/// Item ids referenced (`op://...` or `{{ op://... }}`) in a document's text.
pub(crate) fn referenced_items(text: &str) -> BTreeSet<String> {
    let mut out = BTreeSet::new();
    let mut rest = text;
    while let Some(start) = rest.find("op://") {
        let tail = &rest[start..];
        let end = tail
            .find(|c: char| c.is_whitespace() || matches!(c, '}' | '"' | '\''))
            .unwrap_or(tail.len());
        if let Some(r) = OpRef::parse(&tail[..end]) {
            out.insert(r.item);
        }
        rest = &tail[end..];
    }
    out
}

/// Document id -> (`updated_at`, referenced item ids). Ids, never values.
type RefCache = HashMap<String, (String, BTreeSet<String>)>;

fn uranus_cache() -> &'static Mutex<RefCache> {
    static CACHE: OnceLock<Mutex<RefCache>> = OnceLock::new();
    CACHE.get_or_init(|| Mutex::new(HashMap::new()))
}

/// For every Uranus service, the items its env document references. Reads
/// each document that changed since the last call (in parallel), keeps only
/// the item ids, drops the text.
pub(crate) fn uranus_refs(op: &Op) -> Result<BTreeMap<String, BTreeSet<String>>, String> {
    let registry = load_uranus()?;
    if registry.is_empty() {
        return Ok(BTreeMap::new());
    }
    let docs: HashMap<String, String> = op
        .list_items(&["uranus"], &["Document"])
        .map_err(|e| e.to_string())?
        .into_iter()
        .map(|d| (d.id, d.updated_at))
        .collect();
    let stale: Vec<(String, String)> = {
        let cache = uranus_cache()
            .lock()
            .unwrap_or_else(PoisonError::into_inner);
        registry
            .values()
            .filter_map(|e| {
                let updated = docs.get(&e.doc)?;
                match cache.get(&e.doc) {
                    Some((at, _)) if at == updated => None,
                    _ => Some((e.doc.clone(), updated.clone())),
                }
            })
            .collect()
    };
    let fetched: Vec<(String, String, Result<BTreeSet<String>, String>)> =
        std::thread::scope(|scope| {
            stale
                .chunks(6)
                .flat_map(|chunk| {
                    let handles: Vec<_> = chunk
                        .iter()
                        .map(|(doc, at)| {
                            scope.spawn(move || {
                                let refs = op
                                    .document_get(doc)
                                    .map(|bytes| {
                                        referenced_items(&String::from_utf8_lossy(bytes.expose()))
                                    })
                                    .map_err(|e| e.to_string());
                                (doc.clone(), at.clone(), refs)
                            })
                        })
                        .collect();
                    handles
                        .into_iter()
                        .filter_map(|h| h.join().ok())
                        .collect::<Vec<_>>()
                })
                .collect()
        });
    let mut cache = uranus_cache()
        .lock()
        .unwrap_or_else(PoisonError::into_inner);
    for (doc, at, refs) in fetched {
        cache.insert(doc, (at, refs?));
    }
    Ok(registry
        .into_iter()
        .filter_map(|(name, e)| cache.get(&e.doc).map(|(_, refs)| (name, refs.clone())))
        .collect())
}

/// Forget a document's cached references (after TARS edits it).
pub(crate) fn invalidate_uranus_doc(doc_id: &str) {
    uranus_cache()
        .lock()
        .unwrap_or_else(PoisonError::into_inner)
        .remove(doc_id);
}

/// Where an item is used: its `repo:` tags, templates, Uranus documents.
pub(crate) fn item_usage(
    op: &Op,
    templates: &[ParsedTemplate],
    item_id: &str,
    title: &str,
    tags: &[String],
) -> Result<ItemUsage, String> {
    let templates = template_uses(templates, item_id, title);
    let uranus_services = uranus_refs(op)?
        .into_iter()
        .filter(|(_, refs)| refs.contains(item_id))
        .map(|(name, _)| name)
        .collect();
    let mut repos: BTreeSet<String> = tags
        .iter()
        .filter_map(|t| t.strip_prefix("repo:"))
        .map(str::to_string)
        .collect();
    repos.extend(templates.iter().map(|t| t.repo.clone()));
    Ok(ItemUsage {
        repos: repos.into_iter().collect(),
        templates,
        uranus_services,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn finds_references_in_documents() {
        let text =
            "A=1\nKEY={{ op://Dev/abc123/credential }}\nB=\"op://Dev/def456/s/f\"\nC=op://bad\n";
        let refs = referenced_items(text);
        assert_eq!(
            refs.into_iter().collect::<Vec<_>>(),
            vec!["abc123".to_string(), "def456".to_string()]
        );
    }

    #[test]
    fn template_uses_match_by_id_or_title() {
        let lines = template::parse(
            "ANTHROPIC_API_KEY=op://Dev/abc123/credential\nOTHER=op://Dev/Anthropic · main/credential\nX=op://Dev/zzz/credential\n",
        );
        let templates = vec![(
            "lensing".to_string(),
            PathBuf::from("/d/lensing"),
            PathBuf::from("/d/lensing/env.op"),
            lines,
        )];
        let uses = template_uses(&templates, "abc123", "Anthropic · main");
        assert_eq!(uses.len(), 2);
        assert_eq!(uses[0].relative_path, "env.op");
        assert_eq!(uses[0].field, "credential");
    }

    #[test]
    fn item_ids_are_checked() {
        assert!(check_item_id("7gmsftmiuwru2ssxjrw5rpcokq").is_ok());
        assert!(check_item_id("../x").is_err());
        assert!(check_item_id("").is_err());
    }
}
