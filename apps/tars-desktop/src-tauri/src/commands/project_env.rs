//! A project's env templates (`env.op`, `dev.vars.op`, ...): what each
//! variable points at in 1Password, whether it resolves, and edits that
//! change 1Password and the template together. Template edits get TARS's
//! usual diff preview, backup and rollback.

use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::collections::{BTreeSet, HashMap};
use std::path::{Path, PathBuf};
use tars_core::backup::{Backup, BackupFile};
use tars_core::diff::plan::generate_text_diff;
use tars_core::onepassword::import;
use tars_core::onepassword::template::{self, LineKind, OpRef, TemplateLine};
use tars_core::onepassword::{self as onepw, ItemMeta, Op, SecretValue};
use tars_core::storage::BackupStore;
use tauri::State;

use super::onepassword::{
    check_item_id, dir_name, ensure_project_item, find_project_item, project_repo, scan_roots,
    scan_templates, with_op,
};
use crate::state::AppState;

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum EnvRowKind {
    /// A provider API Credential (edit through API Keys).
    ProviderKey,
    /// A field in a project Secure Note.
    ProjectValue,
    /// Some other 1Password item.
    OtherItem,
    /// `KEY=`
    EmptyLiteral,
    /// `KEY=value`, a plain value written in the template.
    Literal,
}

#[derive(Debug, Clone, Serialize)]
pub struct EnvRow {
    /// 1-based line in the template.
    pub line: usize,
    pub variable: String,
    pub kind: EnvRowKind,
    /// A literal's text (it is in the committed template already).
    pub literal: Option<String>,
    pub reference: Option<String>,
    pub item_id: Option<String>,
    pub item_title: Option<String>,
    /// `[section/]field`
    pub field: Option<String>,
    /// Whether the reference points at an existing item and field (checked
    /// from metadata; no value is read).
    pub resolves: Option<bool>,
    pub problem: Option<String>,
}

#[derive(Debug, Clone, Serialize)]
pub struct EnvTemplate {
    pub path: String,
    pub relative_path: String,
    /// How to run with it, e.g. `opr -f apps/api/dev.vars.op <command>`.
    pub run_command: String,
    pub rows: Vec<EnvRow>,
}

#[derive(Debug, Clone, Serialize)]
pub struct ProjectEnvResponse {
    pub repo: String,
    pub project_path: String,
    pub project_item_id: Option<String>,
    pub templates: Vec<EnvTemplate>,
}

fn sha256_hex(bytes: &[u8]) -> String {
    hex::encode(Sha256::digest(bytes))
}

fn run_command(rel: &str, lines: &[TemplateLine]) -> String {
    let wrangler = lines
        .iter()
        .any(|l| l.key() == Some("CLOUDFLARE_INCLUDE_PROCESS_ENV"));
    let flag = if wrangler { "-c " } else { "" };
    if rel == "env.op" {
        format!("opr {flag}<command>")
    } else {
        format!("opr {flag}-f {rel} <command>")
    }
}

fn is_provider(meta: &ItemMeta) -> bool {
    meta.category == "API_CREDENTIAL" && meta.tags.iter().any(|t| t.starts_with("provider:"))
}

fn classify<'a>(
    r: &OpRef,
    items: &'a HashMap<String, ItemMeta>,
) -> (EnvRowKind, Option<&'a ItemMeta>, bool, Option<String>) {
    let meta = items
        .get(&r.item)
        .or_else(|| items.values().find(|m| m.title == r.item));
    let Some(meta) = meta else {
        return (
            EnvRowKind::OtherItem,
            None,
            false,
            Some("item not found in 1Password".to_string()),
        );
    };
    let kind = if is_provider(meta) {
        EnvRowKind::ProviderKey
    } else if meta.category == "SECURE_NOTE" {
        EnvRowKind::ProjectValue
    } else {
        EnvRowKind::OtherItem
    };
    let field_ok = meta.resolve_field(r.section.as_deref(), &r.field).is_some();
    let problem = (!field_ok).then(|| format!("no field {} in \"{}\"", r.path(), meta.title));
    (kind, Some(meta), field_ok, problem)
}

/// Every template in the project, parsed and checked against 1Password in
/// one batched metadata call.
#[tauri::command]
pub async fn project_env(
    project_id: String,
    state: State<'_, AppState>,
) -> Result<ProjectEnvResponse, String> {
    let (repo, path) = project_repo(&state, &project_id)?;
    with_op(move |op| {
        let files = template::find_templates(&path, 6);
        let parsed: Vec<(PathBuf, Vec<TemplateLine>)> = files
            .into_iter()
            .filter_map(|p| {
                std::fs::read_to_string(&p)
                    .ok()
                    .map(|t| (p, template::parse(&t)))
            })
            .collect();
        let ids: Vec<String> = parsed
            .iter()
            .flat_map(|(_, lines)| lines.iter().filter_map(TemplateLine::reference))
            .filter(|r| r.vault == op.vault())
            .map(|r| r.item.clone())
            .collect::<BTreeSet<_>>()
            .into_iter()
            .collect();
        let (found, _) = op.items_meta(&ids).map_err(|e| e.to_string())?;
        let items: HashMap<String, ItemMeta> =
            found.into_iter().map(|m| (m.id.clone(), m)).collect();
        let project_item = find_project_item(op, &repo)?;
        let templates = parsed
            .into_iter()
            .map(|(p, lines)| {
                let rel = p.strip_prefix(&path).unwrap_or(&p).display().to_string();
                let rows = lines
                    .iter()
                    .enumerate()
                    .filter_map(|(i, l)| row_for(i + 1, l, op, &items))
                    .collect();
                EnvTemplate {
                    path: p.display().to_string(),
                    run_command: run_command(&rel, &lines),
                    relative_path: rel,
                    rows,
                }
            })
            .collect();
        Ok(ProjectEnvResponse {
            repo,
            project_path: path.display().to_string(),
            project_item_id: project_item.map(|m| m.id),
            templates,
        })
    })
    .await
}

fn row_for(
    line: usize,
    l: &TemplateLine,
    op: &Op,
    items: &HashMap<String, ItemMeta>,
) -> Option<EnvRow> {
    let base = |variable: &str, kind| EnvRow {
        line,
        variable: variable.to_string(),
        kind,
        literal: None,
        reference: None,
        item_id: None,
        item_title: None,
        field: None,
        resolves: None,
        problem: None,
    };
    match &l.kind {
        LineKind::Empty { key } => Some(base(key, EnvRowKind::EmptyLiteral)),
        LineKind::Literal { key, value } => Some(EnvRow {
            literal: Some(value.clone()),
            ..base(key, EnvRowKind::Literal)
        }),
        LineKind::Reference { key, reference } => {
            let mut row = base(key, EnvRowKind::OtherItem);
            row.reference = Some(reference.to_string());
            row.field = Some(reference.path());
            if reference.vault == op.vault() {
                let (kind, meta, ok, problem) = classify(reference, items);
                row.kind = kind;
                row.item_id = meta.map(|m| m.id.clone());
                row.item_title = meta.map(|m| m.title.clone());
                row.resolves = Some(ok);
                row.problem = problem;
            } else {
                row.problem = Some(format!("vault {} is not checked by TARS", reference.vault));
            }
            Some(row)
        }
        _ => None,
    }
}

// ── changes ───────────────────────────────────────────────────────────

/// One edit. `template` is the template's path relative to the project.
#[derive(Clone, Deserialize)]
#[serde(tag = "action", rename_all = "snake_case")]
pub enum EnvChange {
    /// Set a project value (a field in a Secure Note). Provider keys are
    /// rotated from API Keys instead.
    EditValue {
        template: String,
        variable: String,
        value: String,
    },
    /// Point a variable at another item's field.
    Repoint {
        template: String,
        variable: String,
        item_id: String,
        field: String,
    },
    /// New variable: a field in the project item plus a template line. An
    /// empty value writes `KEY=` and creates no field.
    AddVariable {
        template: String,
        variable: String,
        value: String,
    },
    /// Remove a variable's line; its project field is deleted when no
    /// template uses it any more.
    RemoveVariable { template: String, variable: String },
}

impl std::fmt::Debug for EnvChange {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let (action, template, variable) = match self {
            Self::EditValue {
                template, variable, ..
            } => ("edit_value", template, variable),
            Self::Repoint {
                template, variable, ..
            } => ("repoint", template, variable),
            Self::AddVariable {
                template, variable, ..
            } => ("add_variable", template, variable),
            Self::RemoveVariable { template, variable } => ("remove_variable", template, variable),
        };
        write!(f, "EnvChange::{action}({template}, {variable})")
    }
}

impl EnvChange {
    fn template(&self) -> &str {
        match self {
            Self::EditValue { template, .. }
            | Self::Repoint { template, .. }
            | Self::AddVariable { template, .. }
            | Self::RemoveVariable { template, .. } => template,
        }
    }
}

#[derive(Debug, Clone, Serialize)]
pub struct EnvPreview {
    pub relative_path: String,
    /// Unified diff of the template; empty when the template doesn't change.
    pub diff: String,
    /// What happens in 1Password.
    pub vault_changes: Vec<String>,
    /// Repos and Uranus services that resolve to something new.
    pub affected: Vec<String>,
}

#[derive(Debug, Clone, Serialize)]
pub struct EnvApplyResult {
    pub preview: EnvPreview,
    /// Restore the template with `rollback(backup_id, project_path)`.
    pub backup_id: Option<String>,
    pub warnings: Vec<String>,
}

fn valid_variable(v: &str) -> bool {
    let mut c = v.chars();
    c.next()
        .is_some_and(|ch| ch.is_ascii_alphabetic() || ch == '_')
        && c.all(|ch| ch.is_ascii_alphanumeric() || ch == '_')
}

/// The template file, checked to be a template inside the project.
fn template_file(project: &Path, rel: &str) -> Result<PathBuf, String> {
    let path = tars_core::util::safe_join(project, Path::new(rel)).map_err(|e| e.to_string())?;
    let name = dir_name(&path);
    if !template::is_template_name(&name) || !path.is_file() {
        return Err(format!("{rel} is not an env template in this project"));
    }
    let canon = path.canonicalize().map_err(|e| e.to_string())?;
    let root = project.canonicalize().map_err(|e| e.to_string())?;
    if !canon.starts_with(&root) {
        return Err(format!("{rel} is outside the project"));
    }
    Ok(path)
}

/// env2op's section for a template: the slug of the env file it came from
/// (`apps/api/dev.vars.op` -> `apps/api/.dev.vars` -> `apps_api_dev_vars`).
fn section_for(rel: &str) -> (String, String) {
    let p = Path::new(rel);
    let name = dir_name(p);
    let env_name = format!(".{}", name.strip_suffix(".op").unwrap_or(&name));
    let env_rel = match p.parent().filter(|d| !d.as_os_str().is_empty()) {
        Some(dir) => format!("{}/{env_name}", dir.display()),
        None => env_name,
    };
    (onepw::slug(&env_rel), env_rel)
}

/// A 1Password change run as part of applying a template edit.
type Step = Box<dyn FnOnce(&Op) -> Result<(), String> + Send>;

struct Planned {
    old: String,
    new: String,
    vault_changes: Vec<String>,
    affected: Vec<String>,
    /// Runs after the template is backed up and before it is written.
    before_write: Option<Step>,
    /// Runs after the template is written; failures become warnings.
    after_write: Option<Step>,
}

fn find_line<'a>(
    lines: &'a [TemplateLine],
    variable: &str,
) -> Result<(usize, &'a TemplateLine), String> {
    lines
        .iter()
        .enumerate()
        .find(|(_, l)| l.key() == Some(variable))
        .ok_or_else(|| format!("{variable} is not in this template"))
}

#[allow(clippy::too_many_lines)]
fn plan(
    op: &Op,
    repo: &str,
    path: &Path,
    rel: &str,
    change: EnvChange,
    roots: &[(PathBuf, bool)],
    applying: bool,
) -> Result<Planned, String> {
    let old = std::fs::read_to_string(path).map_err(|e| format!("Failed to read {rel}: {e}"))?;
    let mut lines = template::parse(&old);
    match change {
        EnvChange::EditValue {
            variable, value, ..
        } => {
            let (_, line) = find_line(&lines, &variable)?;
            let r = line
                .reference()
                .ok_or_else(|| format!("{variable} is not a 1Password reference"))?
                .clone();
            check_item_id(&r.item)?;
            let meta = op.item_meta(&r.item).map_err(|e| e.to_string())?;
            if is_provider(&meta) {
                return Err(format!(
                    "{variable} is the provider key \"{}\"; rotate it from API Keys",
                    meta.title
                ));
            }
            let field = meta
                .resolve_field(r.section.as_deref(), &r.field)
                .ok_or_else(|| format!("no field {} in \"{}\"", r.path(), meta.title))?
                .id
                .clone();
            let templates = scan_templates(roots);
            let mut affected: BTreeSet<String> = BTreeSet::new();
            for (other_repo, _, other_path, other_lines) in &templates {
                for l in other_lines {
                    if let Some(o) = l.reference() {
                        if (o.item == meta.id || o.item == meta.title)
                            && meta
                                .resolve_field(o.section.as_deref(), &o.field)
                                .map(|f| &f.id)
                                == Some(&field)
                        {
                            affected.insert(format!("{other_repo}/{}", dir_name(other_path)));
                        }
                    }
                }
            }
            let item_id = meta.id.clone();
            let value = SecretValue::new(value);
            Ok(Planned {
                new: old.clone(),
                old,
                vault_changes: vec![format!("Set {} in \"{}\"", r.path(), meta.title)],
                affected: affected.into_iter().collect(),
                before_write: Some(Box::new(move |op: &Op| {
                    let mut item = op.item_full(&item_id).map_err(|e| e.to_string())?;
                    item.set_field_value(&field, &value);
                    op.edit_item(&item_id, &item)
                        .map(|_| ())
                        .map_err(|e| e.to_string())
                })),
                after_write: None,
            })
        }
        EnvChange::Repoint {
            variable,
            item_id,
            field,
            ..
        } => {
            check_item_id(&item_id)?;
            let (idx, _) = find_line(&lines, &variable)?;
            let target = op.item_meta(&item_id).map_err(|e| e.to_string())?;
            let field_path = if field.trim().is_empty() {
                "credential".to_string()
            } else {
                field
            };
            let reference =
                OpRef::parse(&format!("op://{}/{}/{field_path}", op.vault(), target.id))
                    .ok_or_else(|| format!("Bad field path {field_path:?}"))?;
            if target
                .resolve_field(reference.section.as_deref(), &reference.field)
                .is_none()
            {
                return Err(format!("no field {field_path} in \"{}\"", target.title));
            }
            lines[idx] = template::reference_line(&variable, &reference);
            let new = template::render(&lines);
            Ok(Planned {
                old,
                new,
                vault_changes: Vec::new(),
                affected: vec![format!("{repo}/{rel} {variable} -> \"{}\"", target.title)],
                before_write: None,
                after_write: None,
            })
        }
        EnvChange::AddVariable {
            variable, value, ..
        } => {
            if !valid_variable(&variable) {
                return Err(format!("{variable:?} is not a valid variable name"));
            }
            if lines.iter().any(|l| l.key() == Some(variable.as_str())) {
                return Err(format!("{variable} is already in {rel}"));
            }
            if value.is_empty() {
                lines.push(template::parse_line(&format!("{variable}=")));
                let new = template::render(&lines);
                return Ok(Planned {
                    old,
                    new,
                    vault_changes: Vec::new(),
                    affected: Vec::new(),
                    before_write: None,
                    after_write: None,
                });
            }
            // A preview never writes: without a project item yet, it shows a
            // placeholder and says the item will be created on apply.
            let existing = find_project_item(op, repo)?;
            let mut vault_changes = Vec::new();
            let meta = match existing {
                Some(meta) => meta,
                None if applying => ensure_project_item(op, repo)?,
                None => {
                    let (sid, _) = section_for(rel);
                    let reference = OpRef::parse(&format!(
                        "op://{}/(new item {repo})/{sid}/{variable}",
                        op.vault()
                    ))
                    .ok_or("Bad reference")?;
                    lines.push(template::reference_line(&variable, &reference));
                    let new = template::render(&lines);
                    return Ok(Planned {
                        old,
                        new,
                        vault_changes: vec![
                            format!("Create Secure Note \"{repo}\" in {}", op.vault()),
                            format!("Add field {sid}/{variable} to it"),
                        ],
                        affected: Vec::new(),
                        before_write: None,
                        after_write: None,
                    });
                }
            };
            let (sid, slabel) = section_for(rel);
            let field_id = format!("{sid}__{variable}");
            if meta.fields.iter().any(|f| f.id == field_id) {
                return Err(format!(
                    "\"{}\" already has a field {sid}/{variable}",
                    meta.title
                ));
            }
            let reference =
                OpRef::parse(&format!("op://{}/{}/{sid}/{variable}", op.vault(), meta.id))
                    .ok_or("Bad reference")?;
            lines.push(template::reference_line(&variable, &reference));
            let new = template::render(&lines);
            let item_id = meta.id.clone();
            let value = SecretValue::new(value);
            vault_changes.push(format!("Add field {sid}/{variable} to \"{}\"", meta.title));
            Ok(Planned {
                old,
                new,
                vault_changes,
                affected: Vec::new(),
                before_write: Some(Box::new(move |op: &Op| {
                    let mut item = op.item_full(&item_id).map_err(|e| e.to_string())?;
                    item.ensure_section(&sid, &slabel);
                    item.push_field(
                        &field_id,
                        &variable,
                        "CONCEALED",
                        Some((&sid, &slabel)),
                        &value,
                    );
                    op.edit_item(&item_id, &item)
                        .map(|_| ())
                        .map_err(|e| e.to_string())
                })),
                after_write: None,
            })
        }
        EnvChange::RemoveVariable { variable, .. } => {
            let (idx, line) = find_line(&lines, &variable)?;
            let reference = line.reference().cloned();
            lines.remove(idx);
            let new = template::render(&lines);
            let mut vault_changes = Vec::new();
            let mut after_write: Option<Step> = None;
            if let Some(r) =
                reference.filter(|r| r.vault == op.vault() && check_item_id(&r.item).is_ok())
            {
                if let Ok(meta) = op.item_meta(&r.item) {
                    if meta.category == "SECURE_NOTE"
                        && meta.tags.iter().any(|t| t == &format!("repo:{repo}"))
                    {
                        if let Some(field) = meta
                            .resolve_field(r.section.as_deref(), &r.field)
                            .map(|f| f.id.clone())
                        {
                            // Still used by another template (this one minus the line)?
                            let templates = scan_templates(roots);
                            let used = templates.iter().any(|(_, _, p, other)| {
                                let other_lines: &[TemplateLine] =
                                    if p.as_path() == path { &lines } else { other };
                                other_lines
                                    .iter()
                                    .filter_map(TemplateLine::reference)
                                    .any(|o| {
                                        (o.item == meta.id || o.item == meta.title)
                                            && meta
                                                .resolve_field(o.section.as_deref(), &o.field)
                                                .map(|f| &f.id)
                                                == Some(&field)
                                    })
                            });
                            if !used {
                                vault_changes.push(format!(
                                    "Delete field {} from \"{}\" (no other template uses it). \
                                     Undo restores only the template; 1Password keeps the old \
                                     value in the item's history.",
                                    r.path(),
                                    meta.title
                                ));
                                let item_id = meta.id.clone();
                                let section = r.section.clone();
                                after_write = Some(Box::new(move |op: &Op| {
                                    let mut item =
                                        op.item_full(&item_id).map_err(|e| e.to_string())?;
                                    item.remove_fields(&[field.as_str()]);
                                    if let Some(s) = section {
                                        item.remove_section_if_empty(&s);
                                    }
                                    op.edit_item(&item_id, &item)
                                        .map(|_| ())
                                        .map_err(|e| e.to_string())
                                }));
                            }
                        }
                    }
                }
            }
            Ok(Planned {
                old,
                new,
                vault_changes,
                affected: Vec::new(),
                before_write: None,
                after_write,
            })
        }
    }
}

/// What a change would do: the template diff and the 1Password changes.
#[tauri::command]
pub async fn preview_project_env_change(
    project_id: String,
    change: EnvChange,
    state: State<'_, AppState>,
) -> Result<EnvPreview, String> {
    let (repo, project_path) = project_repo(&state, &project_id)?;
    let rel = change.template().to_string();
    let path = template_file(&project_path, &rel)?;
    let roots = scan_roots(&state);
    with_op(move |op| {
        let planned = plan(op, &repo, &path, &rel, change, &roots, false)?;
        Ok(EnvPreview {
            relative_path: rel,
            diff: if planned.old == planned.new {
                String::new()
            } else {
                generate_text_diff(&planned.old, &planned.new)
            },
            vault_changes: planned.vault_changes,
            affected: planned.affected,
        })
    })
    .await
}

/// Apply a change: back up the template, change 1Password, write the
/// template.
#[tauri::command]
pub async fn apply_project_env_change(
    project_id: String,
    change: EnvChange,
    state: State<'_, AppState>,
) -> Result<EnvApplyResult, String> {
    let (repo, project_path) = project_repo(&state, &project_id)?;
    let project_uuid = uuid::Uuid::parse_str(&project_id).map_err(|e| e.to_string())?;
    let rel = change.template().to_string();
    let path = template_file(&project_path, &rel)?;
    let roots = scan_roots(&state);
    let backup_dir = state.data_dir().join("backups");

    let (preview, backup) = with_op(move |op| {
        let mut planned = plan(op, &repo, &path, &rel, change, &roots, true)?;
        let changes_template = planned.old != planned.new;
        let backup = if changes_template {
            std::fs::create_dir_all(&backup_dir)
                .map_err(|e| format!("Failed to create backup directory: {e}"))?;
            let archive_path = backup_dir.join(format!(
                "backup-env-{}.json",
                chrono::Utc::now().format("%Y%m%d-%H%M%S%f")
            ));
            let mut backup = Backup::new(project_uuid, archive_path.clone())
                .with_description(format!("Before editing {rel} in TARS"));
            backup.add_file(BackupFile::existing(
                PathBuf::from(&rel),
                planned.old.as_bytes().to_vec(),
                sha256_hex(planned.old.as_bytes()),
            ));
            let json = serde_json::to_string_pretty(&backup)
                .map_err(|e| format!("Failed to serialize backup: {e}"))?;
            std::fs::write(&archive_path, json)
                .map_err(|e| format!("Failed to write backup: {e}"))?;
            Some(backup)
        } else {
            None
        };
        if let Some(step) = planned.before_write.take() {
            step(op)?;
        }
        let mut warnings = Vec::new();
        if changes_template {
            std::fs::write(&path, &planned.new)
                .map_err(|e| format!("Failed to write {rel}: {e}"))?;
        }
        if let Some(step) = planned.after_write.take() {
            if let Err(e) = step(op) {
                warnings.push(format!("Template updated, but 1Password was not: {e}"));
            }
        }
        Ok((
            (
                EnvPreview {
                    relative_path: rel,
                    diff: if changes_template {
                        generate_text_diff(&planned.old, &planned.new)
                    } else {
                        String::new()
                    },
                    vault_changes: planned.vault_changes,
                    affected: planned.affected,
                },
                warnings,
            ),
            backup,
        ))
    })
    .await?;

    let backup_id = match backup {
        Some(b) => {
            let id = b.id.to_string();
            state.with_db(|db| {
                BackupStore::new(db.connection())
                    .create(&b)
                    .map_err(|e| format!("Failed to save backup record: {e}"))
            })?;
            Some(id)
        }
        None => None,
    };
    let (preview, warnings) = preview;
    Ok(EnvApplyResult {
        preview,
        backup_id,
        warnings,
    })
}

// ── importing .env files ──────────────────────────────────────────────

/// An env file in the project, read in the backend: key count or why it was
/// refused, never values.
#[derive(Debug, Clone, Serialize)]
pub struct EnvFileStatus {
    pub relative_path: String,
    /// The template an import writes, relative to the project.
    pub template: String,
    pub template_exists: bool,
    pub is_symlink: bool,
    pub keys: usize,
    pub errors: Vec<String>,
    /// Whether the npm dotenv cross-check ran (needs node).
    pub cross_checked: bool,
}

fn project_env_entries(
    project_path: &Path,
    repo: &str,
    files: &[String],
) -> Result<Vec<import::EnvEntry>, String> {
    let found: BTreeSet<String> = import::find_env_files(project_path, 6)
        .into_iter()
        .filter_map(|p| {
            p.strip_prefix(project_path)
                .ok()
                .map(|r| r.display().to_string())
        })
        .collect();
    files
        .iter()
        .map(|rel| {
            if found.contains(rel) {
                Ok(import::EnvEntry {
                    repo: repo.to_string(),
                    repo_dir: project_path.to_path_buf(),
                    sub: rel.clone(),
                    keep: false,
                })
            } else {
                Err(format!("{rel} is not an env file in this project"))
            }
        })
        .collect()
}

/// The project's `.env*` / `.dev.vars*` files and whether each can be
/// imported.
#[tauri::command]
pub async fn project_env_files(
    project_id: String,
    state: State<'_, AppState>,
) -> Result<Vec<EnvFileStatus>, String> {
    let (_, path) = project_repo(&state, &project_id)?;
    tokio::task::spawn_blocking(move || {
        import::find_env_files(&path, 6)
            .into_iter()
            .map(|file| {
                let read = tars_core::onepassword::dotenv::read_env(&file);
                let rel = file
                    .strip_prefix(&path)
                    .unwrap_or(&file)
                    .display()
                    .to_string();
                let name = dir_name(&file);
                let template = file.with_file_name(import::template_name(&name));
                EnvFileStatus {
                    template: template
                        .strip_prefix(&path)
                        .unwrap_or(&template)
                        .display()
                        .to_string(),
                    template_exists: template.exists(),
                    is_symlink: file
                        .symlink_metadata()
                        .is_ok_and(|m| m.file_type().is_symlink()),
                    keys: read.pairs.len(),
                    errors: read.errors,
                    cross_checked: read.cross_checked,
                    relative_path: rel,
                }
            })
            .collect()
    })
    .await
    .map_err(|e| format!("Task failed: {e}"))
}

/// What importing these files would create (names only). Changes nothing.
#[tauri::command]
pub async fn plan_project_env_import(
    project_id: String,
    files: Vec<String>,
    state: State<'_, AppState>,
) -> Result<import::PlanSummary, String> {
    let (repo, path) = project_repo(&state, &project_id)?;
    tokio::task::spawn_blocking(move || {
        let entries = project_env_entries(&path, &repo, &files)?;
        let manifest = tars_core::onepassword::manifest::Manifest::load_default()?;
        Ok(import::build_plan(entries, &manifest, None).summary())
    })
    .await
    .map_err(|e| format!("Task failed: {e}"))?
}

/// Import: create the items, write and verify the templates, and (with
/// `quarantine`) move the originals to `~/.secrets-quarantine`.
#[tauri::command]
pub async fn apply_project_env_import(
    project_id: String,
    files: Vec<String>,
    quarantine: bool,
    state: State<'_, AppState>,
) -> Result<import::ApplyReport, String> {
    let (repo, path) = project_repo(&state, &project_id)?;
    with_op(move |op| {
        let entries = project_env_entries(&path, &repo, &files)?;
        let manifest = tars_core::onepassword::manifest::Manifest::load_default()?;
        let plan = import::build_plan(entries, &manifest, None);
        let opts = import::ApplyOptions {
            vault: op.vault().to_string(),
            quarantine,
            force: false,
            skip_refused: false,
            paths: import::Paths::from_env(),
        };
        import::apply(op, plan, &opts, &mut |_| {})
    })
    .await
}

/// Items a variable can be repointed to: provider keys and Secure Notes.
#[derive(Debug, Clone, Serialize)]
pub struct RepointTarget {
    pub id: String,
    pub title: String,
    pub category: String,
}

#[tauri::command]
pub async fn list_repoint_targets() -> Result<Vec<RepointTarget>, String> {
    with_op(|op| {
        let mut items: Vec<RepointTarget> = op
            .list_items(&[], &["API Credential", "Secure Note"])
            .map_err(|e| e.to_string())?
            .into_iter()
            .map(|i| RepointTarget {
                id: i.id,
                title: i.title,
                category: i.category,
            })
            .collect();
        items.sort_by_key(|i| i.title.to_lowercase());
        Ok(items)
    })
    .await
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn section_matches_env2op() {
        assert_eq!(section_for("apps/api/dev.vars.op").0, "apps_api_dev_vars");
        assert_eq!(
            section_for("env.op"),
            ("env".to_string(), ".env".to_string())
        );
        assert_eq!(
            section_for("apps/web/env.production.op").0,
            "apps_web_env_production"
        );
    }

    #[test]
    fn run_command_uses_clean_env_for_wrangler() {
        let lines =
            template::parse("A=op://Dev/x/credential\nCLOUDFLARE_INCLUDE_PROCESS_ENV=true\n");
        assert_eq!(
            run_command("dev.vars.op", &lines),
            "opr -c -f dev.vars.op <command>"
        );
        assert_eq!(run_command("env.op", &[]), "opr <command>");
    }

    /// Acceptance check against the real vault: gulfcoasthackers has seven
    /// templates and every reference resolves. Run with
    /// `cargo test -p tars-app -- --ignored real_gulfcoasthackers`.
    #[test]
    #[ignore = "needs 1Password and ~/Development/gulfcoasthackers"]
    fn real_gulfcoasthackers_templates_resolve() {
        let root = dirs::home_dir()
            .unwrap()
            .join("Development/gulfcoasthackers");
        let op = Op::locate().unwrap();
        let files = template::find_templates(&root, 6);
        assert_eq!(files.len(), 7, "{files:?}");
        let parsed: Vec<Vec<TemplateLine>> = files
            .iter()
            .map(|p| template::parse(&std::fs::read_to_string(p).unwrap()))
            .collect();
        let ids: Vec<String> = parsed
            .iter()
            .flatten()
            .filter_map(TemplateLine::reference)
            .map(|r| r.item.clone())
            .collect::<BTreeSet<_>>()
            .into_iter()
            .collect();
        let (found, missing) = op.items_meta(&ids).unwrap();
        assert!(missing.is_empty(), "missing items: {missing:?}");
        let items: HashMap<String, ItemMeta> =
            found.into_iter().map(|m| (m.id.clone(), m)).collect();
        let mut checked = 0;
        for lines in &parsed {
            for (i, l) in lines.iter().enumerate() {
                if let Some(row) = row_for(i + 1, l, &op, &items) {
                    if row.reference.is_some() {
                        assert_eq!(
                            row.resolves,
                            Some(true),
                            "{}: {:?}",
                            row.variable,
                            row.problem
                        );
                        checked += 1;
                    }
                }
            }
        }
        assert!(checked > 20, "only {checked} references");
    }
}
