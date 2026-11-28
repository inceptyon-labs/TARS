//! Importing `.env` files into 1Password: what `env2op` did, ported so TARS
//! and `tars env` share one implementation.
//!
//! Layout in the vault (unchanged from env2op):
//! - every `<PROVIDER>_API_KEY` from a known provider (plus a few named
//!   tokens) becomes one API Credential item per distinct value,
//!   `<Provider> · main` for the most used one; every template that uses the
//!   same key points at the same item;
//! - everything else goes in one Secure Note per repo, one section per source
//!   file, plus a `common` section for keys with the same value in several of
//!   the repo's files.
//!
//! Differences from env2op: an existing project item is merged into (env2op
//! refused), and the npm dotenv cross-check is skipped when `node` is absent.
//! Output is limited to key names, item ids/titles, references and
//! match/mismatch; values never reach argv, temp files or a log.

use super::dotenv::{self, Pairs};
use super::manifest::{load_uranus, save_uranus, Manifest, ProviderEntry, UranusEntry};
use super::template;
use super::{slug, FullItem, Op, OpError, SecretBytes, SecretValue, TITLE_SEPARATOR, VAULT};
use serde::Serialize;
use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::path::{Path, PathBuf};

/// `<PREFIX>_API_KEY` -> provider.
pub const PROVIDERS: [(&str, &str); 23] = [
    ("ANTHROPIC", "Anthropic"),
    ("OPENAI", "OpenAI"),
    ("DEEPSEEK", "DeepSeek"),
    ("GEMINI", "Google Gemini"),
    ("GOOGLE_AI", "Google Gemini"),
    ("GROQ", "Groq"),
    ("MISTRAL", "Mistral"),
    ("CEREBRAS", "Cerebras"),
    ("TOGETHER", "Together AI"),
    ("ELEVENLABS", "ElevenLabs"),
    ("AGENTMAIL", "AgentMail"),
    ("RESEND", "Resend"),
    ("USPTO", "USPTO"),
    ("OPENSEA", "OpenSea"),
    ("ETHERSCAN", "Etherscan"),
    ("OPTIMISTIC_ETHERSCAN", "Optimistic Etherscan"),
    ("ARBISCAN", "Arbiscan"),
    ("BASESCAN", "Basescan"),
    ("BLOCKSCOUT", "Blockscout"),
    ("PINATA", "Pinata"),
    ("OPENCAGE", "OpenCage"),
    ("GOLF_COURSE", "GolfCourseAPI"),
    ("UPROCK", "UpRock"),
];

/// Exact key -> (provider, label).
pub const NAMED: [(&str, &str, &str); 4] = [
    ("OPENSEA_PAT", "OpenSea", "PAT"),
    ("STRIPE_RESTRICTED_KEY", "Stripe", "restricted key"),
    ("CLOUDFLARE_API_TOKEN", "Cloudflare", "API token"),
    ("NEXT_PUBLIC_ALCHEMY_KEY", "Alchemy", "public key"),
];

/// The provider item a key belongs to, as `(provider, label)`.
pub fn provider_of(key: &str) -> Option<(&'static str, &'static str)> {
    if let Some((_, p, l)) = NAMED.iter().find(|(k, _, _)| *k == key) {
        return Some((p, l));
    }
    let prefix = key.strip_suffix("_API_KEY")?;
    PROVIDERS
        .iter()
        .find(|(k, _)| *k == prefix)
        .map(|(_, p)| (*p, "main"))
}

/// `PRIVATE_KEY` / `*_PRIVATE_KEY`, except Apple's signing keys.
pub fn is_wallet(key: &str) -> bool {
    (key == "PRIVATE_KEY" || key.ends_with("_PRIVATE_KEY")) && !key.starts_with("APPLE_")
}

/// Where repos and quarantined files live (env2op's overrides kept).
#[derive(Debug, Clone)]
pub struct Paths {
    pub dev_root: PathBuf,
    pub quarantine: PathBuf,
}

impl Paths {
    pub fn from_env() -> Self {
        let home = dirs::home_dir().unwrap_or_default();
        let var =
            |name: &str, default: PathBuf| std::env::var_os(name).map_or(default, PathBuf::from);
        Self {
            dev_root: var("ENV2OP_ROOT", home.join("Development")),
            quarantine: var("ENV2OP_QUARANTINE", home.join(".secrets-quarantine")),
        }
    }
}

/// One env file to import.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct EnvEntry {
    /// Repo name (its directory name).
    pub repo: String,
    pub repo_dir: PathBuf,
    /// Path relative to the repo, e.g. `apps/api/.dev.vars`.
    pub sub: String,
    /// Import but don't quarantine.
    pub keep: bool,
}

impl EnvEntry {
    pub fn path(&self) -> PathBuf {
        self.repo_dir.join(&self.sub)
    }

    /// `repo/sub`
    pub fn label(&self) -> String {
        format!("{}/{}", self.repo, self.sub)
    }

    /// The template next to the file: `.dev.vars` -> `dev.vars.op`.
    pub fn template_path(&self) -> PathBuf {
        let path = self.path();
        let name = path
            .file_name()
            .map(|n| n.to_string_lossy().into_owned())
            .unwrap_or_default();
        path.with_file_name(template_name(&name))
    }
}

/// `.env.production` -> `env.production.op`
pub fn template_name(env_file_name: &str) -> String {
    format!("{}.op", env_file_name.trim_start_matches('.'))
}

/// True for names env2op imports: `.env*` and `.dev.vars*`, but not
/// examples, samples or templates.
pub fn is_env_file_name(name: &str) -> bool {
    let candidate = name.starts_with(".env") || name.starts_with(".dev.vars");
    let excluded = [".example", ".sample", ".template", ".dist", ".op"]
        .iter()
        .any(|s| name.ends_with(s));
    candidate && !excluded
}

/// `.env*` / `.dev.vars*` files under `root` (including symlinks to files),
/// skipping dependency and build output, sorted.
pub fn find_env_files(root: &Path, max_depth: usize) -> Vec<PathBuf> {
    let mut found: Vec<PathBuf> = walkdir::WalkDir::new(root)
        .max_depth(max_depth)
        .follow_links(false)
        .into_iter()
        .filter_entry(|e| {
            e.depth() == 0
                || !(e.file_type().is_dir()
                    && super::template::SKIP_DIRS
                        .contains(&e.file_name().to_string_lossy().as_ref()))
        })
        .filter_map(Result::ok)
        .filter(|e| e.file_type().is_file() || (e.file_type().is_symlink() && e.path().is_file()))
        .filter(|e| is_env_file_name(&e.file_name().to_string_lossy()))
        .map(walkdir::DirEntry::into_path)
        .collect();
    found.sort();
    found
}

/// An entry from a path relative to the dev root (`repo/sub`).
pub fn entry_for_rel(rel: &str, dev_root: &Path, keep: bool) -> Result<EnvEntry, String> {
    let (repo, sub) = rel
        .split_once('/')
        .ok_or_else(|| format!("{rel}: expected <repo>/<path>"))?;
    let normal = |p: &str| {
        !p.is_empty()
            && Path::new(p)
                .components()
                .all(|c| matches!(c, std::path::Component::Normal(_)))
    };
    if !normal(repo) || !normal(sub) || repo.contains('/') {
        return Err(format!(
            "{rel}: expected <repo>/<relative path> inside the dev root"
        ));
    }
    Ok(EnvEntry {
        repo: repo.to_string(),
        repo_dir: dev_root.join(repo),
        sub: sub.to_string(),
        keep,
    })
}

/// An entry for a file anywhere: under the dev root it is `repo/sub`;
/// elsewhere the repo is the nearest directory holding `.git`.
pub fn entry_for_file(path: &Path, dev_root: &Path, keep: bool) -> Result<EnvEntry, String> {
    let abs = if path.is_absolute() {
        path.to_path_buf()
    } else {
        std::env::current_dir()
            .map_err(|e| e.to_string())?
            .join(path)
    };
    if let Ok(rel) = abs.strip_prefix(dev_root) {
        return entry_for_rel(&rel.to_string_lossy(), dev_root, keep);
    }
    let mut dir = abs.parent();
    while let Some(d) = dir {
        if d.join(".git").exists() {
            let sub = abs.strip_prefix(d).map_err(|e| e.to_string())?;
            return Ok(EnvEntry {
                repo: d
                    .file_name()
                    .map(|n| n.to_string_lossy().into_owned())
                    .unwrap_or_default(),
                repo_dir: d.to_path_buf(),
                sub: sub.to_string_lossy().into_owned(),
                keep,
            });
        }
        dir = d.parent();
    }
    Err(format!(
        "{}: not under {} and not in a git repo",
        abs.display(),
        dev_root.display()
    ))
}

/// A batch file: env files relative to the dev root, one per line; ` keep`
/// imports without quarantining; `#` starts a comment.
pub fn read_batch(path: &Path, dev_root: &Path) -> Result<Vec<EnvEntry>, String> {
    let text = std::fs::read_to_string(path).map_err(|e| format!("{}: {e}", path.display()))?;
    let mut out = Vec::new();
    for line in text.lines() {
        let line = line.split('#').next().unwrap_or("").trim();
        if line.is_empty() {
            continue;
        }
        let mut parts = line.split_whitespace();
        let rel = parts.next().unwrap_or_default();
        let keep = parts.any(|p| p == "keep");
        out.push(entry_for_rel(rel, dev_root, keep)?);
    }
    Ok(out)
}

// ── plan ─────────────────────────────────────────────────────────────

#[derive(Debug, Clone)]
pub struct PlannedFile {
    pub entry: EnvEntry,
    pairs: Pairs,
}

impl PlannedFile {
    pub fn keys(&self) -> Vec<String> {
        self.pairs.iter().map(|(k, _)| k.clone()).collect()
    }
}

#[derive(Debug, Clone)]
pub struct PlannedProvider {
    pub hash: String,
    /// Provider display name, or `wallet`.
    pub name: String,
    pub title: String,
    pub vault: String,
    /// Set when the manifest already knows this value.
    pub id: Option<String>,
    /// `(file label, key)`
    pub uses: Vec<(String, String)>,
    pub repos: Vec<String>,
    value: SecretValue,
}

impl PlannedProvider {
    fn is_wallet(&self) -> bool {
        self.name == "wallet"
    }
}

#[derive(Debug, Clone)]
pub struct PlannedSection {
    pub id: String,
    pub label: String,
    fields: Vec<(String, SecretValue)>,
}

#[derive(Debug, Clone)]
pub struct PlannedProject {
    pub repo: String,
    pub id: Option<String>,
    pub sections: Vec<PlannedSection>,
    pub files: Vec<String>,
    pub common: BTreeSet<String>,
    /// File (relative to the repo) -> its section id. Usually
    /// `slug(file)`, with a suffix when two paths slug the same.
    section_ids: BTreeMap<String, String>,
}

#[derive(Debug, Clone, Default)]
pub struct ImportPlan {
    pub files: Vec<PlannedFile>,
    /// `(file label, errors)`
    pub refused: Vec<(String, Vec<String>)>,
    pub providers: Vec<PlannedProvider>,
    pub projects: Vec<PlannedProject>,
    /// Files parsed without the npm dotenv cross-check (no `node`).
    pub not_cross_checked: Vec<String>,
    prov_by_hash: HashMap<String, usize>,
}

impl ImportPlan {
    /// True when this key's value lives in a provider or wallet item.
    fn handled(&self, key: &str, value: &SecretValue) -> Option<&PlannedProvider> {
        let p = &self.providers[*self.prov_by_hash.get(&value.sha256_hex())?];
        let ok = if p.is_wallet() {
            is_wallet(key)
        } else {
            provider_of(key).is_some()
        };
        ok.then_some(p)
    }

    /// The template line value for a key.
    fn reference_for(
        &self,
        file: &PlannedFile,
        key: &str,
        value: &SecretValue,
        vault: &str,
    ) -> String {
        if value.is_empty() {
            return String::new();
        }
        if let Some(p) = self.handled(key, value) {
            return format!(
                "op://{}/{}/credential",
                p.vault,
                p.id.as_deref().unwrap_or("?")
            );
        }
        let Some(pr) = self.projects.iter().find(|p| p.repo == file.entry.repo) else {
            return String::new();
        };
        let sid = if pr.common.contains(key) {
            "common".to_string()
        } else {
            pr.section_ids
                .get(&file.entry.sub)
                .cloned()
                .unwrap_or_else(|| slug(&file.entry.sub))
        };
        format!(
            "op://{vault}/{}/{sid}/{key}",
            pr.id.as_deref().unwrap_or("?")
        )
    }
}

fn distinct_repos(plan_files: &[PlannedFile], uses: &[(usize, String)]) -> Vec<String> {
    uses.iter()
        .map(|(fi, _)| plan_files[*fi].entry.repo.clone())
        .collect::<BTreeSet<_>>()
        .into_iter()
        .collect()
}

/// Work out the items and fields an import would create. Reads the files
/// (values stay in the plan, in memory) and the manifest; changes nothing.
pub fn build_plan(
    entries: Vec<EnvEntry>,
    manifest: &Manifest,
    wallet_vault: Option<&str>,
) -> ImportPlan {
    let mut plan = ImportPlan::default();
    for entry in entries {
        let read = dotenv::read_env(&entry.path());
        if !read.errors.is_empty() {
            plan.refused.push((entry.label(), read.errors));
            continue;
        }
        if !read.cross_checked {
            plan.not_cross_checked.push(entry.label());
        }
        plan.files.push(PlannedFile {
            entry,
            pairs: read.pairs,
        });
    }

    // provider values: (name, label, hash) -> uses, in first-seen order
    type Key = (&'static str, &'static str, String);
    let mut prov: Vec<(Key, Vec<(usize, String)>)> = Vec::new();
    let mut wallets: Vec<(String, Vec<(usize, String)>)> = Vec::new();
    for (fi, f) in plan.files.iter().enumerate() {
        for (k, v) in &f.pairs {
            if v.is_empty() {
                continue;
            }
            if let Some((name, label)) = provider_of(k) {
                let key = (name, label, v.sha256_hex());
                match prov.iter_mut().find(|(pk, _)| *pk == key) {
                    Some((_, uses)) => uses.push((fi, k.clone())),
                    None => prov.push((key, vec![(fi, k.clone())])),
                }
            }
            if wallet_vault.is_some() && is_wallet(k) {
                let h = v.sha256_hex();
                match wallets.iter_mut().find(|(wh, _)| *wh == h) {
                    Some((_, uses)) => uses.push((fi, k.clone())),
                    None => wallets.push((h, vec![(fi, k.clone())])),
                }
            }
        }
    }
    let value_of = |files: &[PlannedFile], (fi, k): &(usize, String)| -> SecretValue {
        files[*fi]
            .pairs
            .iter()
            .find(|(pk, _)| pk == k)
            .map_or_else(|| SecretValue::new(""), |(_, v)| v.clone())
    };
    let label_of = |files: &[PlannedFile], uses: &[(usize, String)]| -> Vec<(String, String)> {
        uses.iter()
            .map(|(fi, k)| (files[*fi].entry.label(), k.clone()))
            .collect()
    };

    type Group = Vec<(String, Vec<(usize, String)>)>;
    let mut by_label: Vec<((&str, &str), Group)> = Vec::new();
    for ((name, label, h), uses) in prov {
        match by_label.iter_mut().find(|(nl, _)| *nl == (name, label)) {
            Some((_, group)) => group.push((h, uses)),
            None => by_label.push(((name, label), vec![(h, uses)])),
        }
    }
    let mut providers = Vec::new();
    let mut taken: BTreeSet<String> = manifest
        .providers
        .values()
        .map(|e| e.title.clone())
        .collect();
    for ((name, label), mut group) in by_label {
        group.sort_by_key(|(_, uses)| {
            (
                std::cmp::Reverse(distinct_repos(&plan.files, uses).len()),
                plan.files[uses[0].0].entry.label(),
            )
        });
        for (i, (h, uses)) in group.iter().enumerate() {
            let repos = distinct_repos(&plan.files, uses);
            let specific = if label == "main" {
                format!("{name}{TITLE_SEPARATOR}{}", repos.join(", "))
            } else {
                format!("{name}{TITLE_SEPARATOR}{label} ({})", repos.join(", "))
            };
            let mut title = if i == 0 {
                format!("{name}{TITLE_SEPARATOR}{label}")
            } else {
                specific.clone()
            };
            // A title an earlier import gave another value: use the
            // repo-specific one (then a counter) so incremental imports work.
            let known = manifest.provider_by_hash(h);
            if known.is_none() {
                if taken.contains(&title) {
                    title = specific;
                }
                let base = title.clone();
                let mut n = 2;
                while taken.contains(&title) {
                    title = format!("{base} {n}");
                    n += 1;
                }
                taken.insert(title.clone());
            }
            providers.push(PlannedProvider {
                hash: h.clone(),
                name: name.to_string(),
                title: known.map_or(title, |k| k.title.clone()),
                vault: known.map_or_else(|| VAULT.to_string(), |k| k.vault.clone()),
                id: known.map(|k| k.id.clone()),
                uses: label_of(&plan.files, uses),
                repos,
                value: value_of(&plan.files, &uses[0]),
            });
        }
    }
    if let Some(wv) = wallet_vault {
        for (h, uses) in &wallets {
            let repos = distinct_repos(&plan.files, uses);
            let known = manifest.provider_by_hash(h);
            providers.push(PlannedProvider {
                hash: h.clone(),
                name: "wallet".to_string(),
                title: known.map_or_else(
                    || format!("Wallet key{TITLE_SEPARATOR}{} {}", repos[0], uses[0].1),
                    |k| k.title.clone(),
                ),
                vault: wv.to_string(),
                id: known.map(|k| k.id.clone()),
                uses: label_of(&plan.files, uses),
                repos,
                value: value_of(&plan.files, &uses[0]),
            });
        }
    }
    plan.prov_by_hash = providers
        .iter()
        .enumerate()
        .map(|(i, p)| (p.hash.clone(), i))
        .collect();
    plan.providers = providers;

    // project items: repo -> sections
    let mut repos: Vec<String> = Vec::new();
    for f in &plan.files {
        if !repos.contains(&f.entry.repo) {
            repos.push(f.entry.repo.clone());
        }
    }
    let mut projects = Vec::new();
    for repo in repos {
        let files: Vec<&PlannedFile> = plan.files.iter().filter(|f| f.entry.repo == repo).collect();
        let rest: Vec<(&PlannedFile, &String, &SecretValue)> = files
            .iter()
            .flat_map(|f| f.pairs.iter().map(move |(k, v)| (*f, k, v)))
            .filter(|(_, k, v)| !v.is_empty() && plan.handled(k, v).is_none())
            .collect();
        let mut seen: BTreeMap<&str, BTreeSet<String>> = BTreeMap::new();
        let mut counts: BTreeMap<&str, usize> = BTreeMap::new();
        for (_, k, v) in &rest {
            seen.entry(k.as_str()).or_default().insert(v.sha256_hex());
            *counts.entry(k.as_str()).or_default() += 1;
        }
        let common: BTreeSet<String> = counts
            .iter()
            .filter(|(k, n)| **n > 1 && seen[*k].len() == 1)
            .map(|(k, _)| (*k).to_string())
            .collect();
        let mut section_ids: BTreeMap<String, String> = BTreeMap::new();
        for f in &files {
            let base = slug(&f.entry.sub);
            let mut sid = base.clone();
            let mut n = 2;
            while sid == "common" || section_ids.values().any(|v| *v == sid) {
                sid = format!("{base}_{n}");
                n += 1;
            }
            section_ids.insert(f.entry.sub.clone(), sid);
        }
        let mut sections: Vec<PlannedSection> = Vec::new();
        if !common.is_empty() {
            sections.push(PlannedSection {
                id: "common".to_string(),
                label: "common (same value in several files)".to_string(),
                fields: Vec::new(),
            });
        }
        for (f, k, v) in rest {
            let sid = if common.contains(k) {
                "common".to_string()
            } else {
                section_ids[&f.entry.sub].clone()
            };
            let idx = if let Some(i) = sections.iter().position(|s| s.id == sid) {
                i
            } else {
                sections.push(PlannedSection {
                    id: sid,
                    label: f.entry.sub.clone(),
                    fields: Vec::new(),
                });
                sections.len() - 1
            };
            let fields = &mut sections[idx].fields;
            if !fields.iter().any(|(fk, _)| fk == k) {
                fields.push((k.clone(), v.clone()));
            }
        }
        if !sections.is_empty() {
            projects.push(PlannedProject {
                id: manifest.projects.get(&repo).cloned(),
                files: files.iter().map(|f| f.entry.label()).collect(),
                repo,
                sections,
                common,
                section_ids,
            });
        }
    }
    plan.projects = projects;
    plan
}

// ── summary (names only) ─────────────────────────────────────────────

#[derive(Debug, Clone, Serialize)]
pub struct ProviderSummary {
    pub title: String,
    pub vault: String,
    pub existing: bool,
    /// `file KEY`
    pub uses: Vec<String>,
}

#[derive(Debug, Clone, Serialize)]
pub struct SectionSummary {
    pub label: String,
    pub fields: usize,
}

#[derive(Debug, Clone, Serialize)]
pub struct ProjectSummary {
    pub repo: String,
    pub existing: bool,
    pub sections: Vec<SectionSummary>,
}

#[derive(Debug, Clone, Serialize)]
pub struct RefusedFile {
    pub file: String,
    pub errors: Vec<String>,
}

/// What a plan would do, without values.
#[derive(Debug, Clone, Serialize)]
pub struct PlanSummary {
    pub providers: Vec<ProviderSummary>,
    pub projects: Vec<ProjectSummary>,
    /// `file KEY` for private keys (wallets)
    pub private_keys: Vec<String>,
    /// `file KEY` for `*_API_KEY`s with no known provider (kept in the project item)
    pub unmapped_api_keys: Vec<String>,
    /// Files imported but not quarantined.
    pub keep: Vec<String>,
    pub refused: Vec<RefusedFile>,
    pub not_cross_checked: Vec<String>,
    pub files_ok: usize,
}

impl ImportPlan {
    pub fn summary(&self) -> PlanSummary {
        let mut providers: Vec<ProviderSummary> = self
            .providers
            .iter()
            .map(|p| ProviderSummary {
                title: p.title.clone(),
                vault: p.vault.clone(),
                existing: p.id.is_some(),
                uses: p.uses.iter().map(|(f, k)| format!("{f} {k}")).collect(),
            })
            .collect();
        providers.sort_by(|a, b| a.title.cmp(&b.title));
        let pairs = |pred: &dyn Fn(&str) -> bool| -> Vec<String> {
            let mut v: Vec<String> = self
                .files
                .iter()
                .flat_map(|f| {
                    f.pairs
                        .iter()
                        .filter(|(k, v)| !v.is_empty() && pred(k))
                        .map(move |(k, _)| format!("{} {k}", f.entry.label()))
                })
                .collect();
            v.sort();
            v.dedup();
            v
        };
        PlanSummary {
            providers,
            projects: self
                .projects
                .iter()
                .map(|p| ProjectSummary {
                    repo: p.repo.clone(),
                    existing: p.id.is_some(),
                    sections: p
                        .sections
                        .iter()
                        .map(|s| SectionSummary {
                            label: s.label.clone(),
                            fields: s.fields.len(),
                        })
                        .collect(),
                })
                .collect(),
            private_keys: pairs(&|k| k.ends_with("PRIVATE_KEY") && is_wallet(k)),
            unmapped_api_keys: pairs(&|k| k.ends_with("_API_KEY") && provider_of(k).is_none()),
            keep: self
                .files
                .iter()
                .filter(|f| f.entry.keep)
                .map(|f| f.entry.label())
                .collect(),
            refused: self
                .refused
                .iter()
                .map(|(file, errors)| RefusedFile {
                    file: file.clone(),
                    errors: errors.clone(),
                })
                .collect(),
            not_cross_checked: self.not_cross_checked.clone(),
            files_ok: self.files.len(),
        }
    }
}

// ── apply ────────────────────────────────────────────────────────────

#[derive(Debug, Clone)]
pub struct ApplyOptions {
    /// Vault for project items (provider items keep theirs).
    pub vault: String,
    pub quarantine: bool,
    /// Overwrite existing templates.
    pub force: bool,
    pub skip_refused: bool,
    pub paths: Paths,
}

#[derive(Debug, Clone, Default, Serialize)]
pub struct ApplyReport {
    /// Progress lines (names, ids, titles; never values).
    pub log: Vec<String>,
    pub templates: Vec<String>,
    pub quarantined: Vec<String>,
}

fn today() -> String {
    chrono::Local::now().format("%Y-%m-%d").to_string()
}

fn e2s(e: OpError) -> String {
    e.to_string()
}

/// Create the items, write the templates, verify each one through `op run`,
/// and (with `quarantine`) move the originals out of the repo. `log` gets
/// each step as it happens.
#[allow(clippy::too_many_lines)]
pub fn apply(
    op: &Op,
    mut plan: ImportPlan,
    opts: &ApplyOptions,
    log: &mut dyn FnMut(String),
) -> Result<ApplyReport, String> {
    let mut report = ApplyReport::default();
    let mut say = |line: String, report: &mut ApplyReport| {
        log(line.clone());
        report.log.push(line);
    };
    if !cfg!(unix) {
        return Err(
            "tars env import verifies templates with env(1), which needs macOS or Linux"
                .to_string(),
        );
    }
    let loader: Vec<String> = plan
        .files
        .iter()
        .flat_map(|f| {
            f.pairs
                .iter()
                .filter(|(k, _)| is_loader_variable(k))
                .map(move |(k, _)| format!("{} {k}", f.entry.label()))
        })
        .collect();
    if !loader.is_empty() {
        return Err(format!(
            "refusing to import dynamic-loader variables (verification would load them): {}",
            loader.join(", ")
        ));
    }
    if !plan.refused.is_empty() && !opts.skip_refused {
        return Err(
            "some files were refused (see the plan); fix them, drop them, or skip refused files"
                .to_string(),
        );
    }
    for f in &plan.files {
        let t = f.entry.template_path();
        if t.exists() && !opts.force {
            return Err(format!("{} exists (use --force to overwrite)", t.display()));
        }
    }
    let project_op = op.in_vault(&opts.vault);
    let mut vaults: BTreeSet<String> = plan.providers.iter().map(|p| p.vault.clone()).collect();
    vaults.insert(opts.vault.clone());
    let mut titles: HashMap<String, BTreeSet<String>> = HashMap::new();
    for v in vaults {
        let list = op.in_vault(&v).list_items(&[], &[]).map_err(e2s)?;
        titles.insert(v, list.into_iter().map(|i| i.title).collect());
    }
    let date = today();

    for i in 0..plan.providers.len() {
        if plan.providers[i].id.is_some() {
            continue;
        }
        let p = &plan.providers[i];
        if titles.get(&p.vault).is_some_and(|t| t.contains(&p.title)) {
            return Err(format!(
                "an item titled '{}' already exists in {}",
                p.title, p.vault
            ));
        }
        let mut tags = vec![
            "env2op".to_string(),
            if p.is_wallet() {
                "wallet-key".to_string()
            } else {
                format!("provider:{}", slug(&p.name))
            },
        ];
        tags.extend(p.repos.iter().map(|r| format!("repo:{r}")));
        let used: Vec<String> = p.uses.iter().map(|(f, k)| format!("- {f} {k}")).collect();
        let mut item = FullItem::new(&p.title, "API_CREDENTIAL", &tags);
        item.push_field("credential", "credential", "CONCEALED", None, &p.value);
        item.set_notes(&format!(
            "Imported by TARS on {date}. Used by:\n{}",
            used.join("\n")
        ));
        let created = op.in_vault(&p.vault).create_item(&item).map_err(e2s)?;
        let entry = ProviderEntry {
            id: created.id.clone(),
            title: p.title.clone(),
            vault: p.vault.clone(),
        };
        let hash = p.hash.clone();
        Manifest::update(|m| m.set_provider(&hash, entry))?;
        let kind = if p.is_wallet() { "wallet" } else { "provider" };
        say(
            format!(
                "created {kind} item {}  {} [{}]",
                created.id, p.title, p.vault
            ),
            &mut report,
        );
        plan.providers[i].id = Some(created.id);
    }

    for i in 0..plan.projects.len() {
        let repo = plan.projects[i].repo.clone();
        let mut target = plan.projects[i].id.clone();
        if let Some(id) = &target {
            match project_op.item_meta(id) {
                Ok(_) => {}
                Err(OpError::NotFound(_)) => target = None,
                Err(e) => return Err(e2s(e)),
            }
        }
        if target.is_none() {
            let tag = format!("repo:{repo}");
            target = project_op
                .list_items(&[tag.as_str()], &["Secure Note"])
                .map_err(e2s)?
                .into_iter()
                .find(|i| i.title == repo)
                .map(|i| i.id);
            if target.is_none() && titles.get(&opts.vault).is_some_and(|t| t.contains(&repo)) {
                return Err(format!(
                    "an item titled '{repo}' already exists in {}",
                    opts.vault
                ));
            }
        }
        let existing = match &target {
            Some(id) => Some(project_op.item_full(id).map_err(e2s)?),
            None => None,
        };
        if let Some(meta) = existing.as_ref().and_then(FullItem::meta) {
            adopt_existing_sections(&mut plan.projects[i], &meta.sections);
        }
        let pr = &plan.projects[i];
        let field_count: usize = pr.sections.iter().map(|s| s.fields.len()).sum();
        let id = if let (Some(id), Some(mut item)) = (target, existing) {
            let mut added = 0;
            for s in &pr.sections {
                item.ensure_section(&s.id, &s.label);
                for (k, v) in &s.fields {
                    let fid = format!("{}__{k}", s.id);
                    match item.field_value(&fid) {
                        Some(existing) if existing.sha256_hex() == v.sha256_hex() => {}
                        Some(_) => {
                            return Err(format!(
                                "\"{repo}\" already has {}/{k} with a different value; edit it in 1Password or rename the key",
                                s.id
                            ))
                        }
                        None => {
                            item.push_field(&fid, k, "CONCEALED", Some((&s.id, &s.label)), v);
                            added += 1;
                        }
                    }
                }
            }
            if added > 0 {
                project_op.edit_item(&id, &item).map_err(e2s)?;
            }
            say(
                format!("merged {added} new fields into project item {id}  {repo}"),
                &mut report,
            );
            id
        } else {
            let mut item = FullItem::new(
                &repo,
                "SECURE_NOTE",
                &["env2op".to_string(), format!("repo:{repo}")],
            );
            item.set_notes(&format!(
                "Imported by TARS on {date} from:\n{}",
                pr.files
                    .iter()
                    .map(|f| format!("- {f}"))
                    .collect::<Vec<_>>()
                    .join("\n")
            ));
            for s in &pr.sections {
                item.ensure_section(&s.id, &s.label);
                for (k, v) in &s.fields {
                    item.push_field(
                        &format!("{}__{k}", s.id),
                        k,
                        "CONCEALED",
                        Some((&s.id, &s.label)),
                        v,
                    );
                }
            }
            let created = project_op.create_item(&item).map_err(e2s)?;
            say(
                format!(
                    "created project item  {}  {repo} ({field_count} fields)",
                    created.id
                ),
                &mut report,
            );
            created.id
        };
        let mid = id.clone();
        let r = repo.clone();
        Manifest::update(|m| {
            m.projects.insert(r, mid);
        })?;
        plan.projects[i].id = Some(id);
    }

    for f in &plan.files {
        let tpl = f.entry.template_path();
        let env_name = f
            .entry
            .path()
            .file_name()
            .map(|n| n.to_string_lossy().into_owned())
            .unwrap_or_default();
        let tpl_name = template_name(&env_name);
        let mut lines = vec![
            format!(
                "# 1Password references for {env_name} (TARS, {date}). Values live in vault {}.",
                opts.vault
            ),
            format!("# Run with: opr -f {tpl_name} <command>"),
        ];
        for (k, v) in &f.pairs {
            lines.push(format!("{k}={}", plan.reference_for(f, k, v, &opts.vault)));
        }
        if env_name.starts_with(".dev.vars") {
            lines.push(
                "# wrangler dev reads process env only when no .dev.vars/.env exists; run it with opr -c"
                    .to_string(),
            );
            lines.push("CLOUDFLARE_INCLUDE_PROCESS_ENV=true".to_string());
        }
        let previous = std::fs::read(&tpl).ok();
        std::fs::write(&tpl, lines.join("\n") + "\n")
            .map_err(|e| format!("Failed to write {}: {e}", tpl.display()))?;
        let n = match verify(op, &f.pairs, &tpl, &f.entry.label()) {
            Ok(n) => n,
            Err(e) => {
                // Leave the repo as it was, so the import can simply be rerun.
                let _ = match previous {
                    Some(old) => std::fs::write(&tpl, old),
                    None => std::fs::remove_file(&tpl),
                };
                return Err(e);
            }
        };
        say(
            format!("verified {n:>2} keys  {} -> {tpl_name}", f.entry.label()),
            &mut report,
        );
        report.templates.push(tpl.display().to_string());
        if opts.quarantine && !f.entry.keep {
            let msg = quarantine(&f.entry.path(), &opts.paths)?;
            say(msg, &mut report);
            report.quarantined.push(f.entry.label());
        }
    }
    if !plan.refused.is_empty() {
        let names: Vec<&str> = plan.refused.iter().map(|(f, _)| f.as_str()).collect();
        say(
            format!("skipped (refused): {}", names.join(", ")),
            &mut report,
        );
    }
    Ok(report)
}

/// When merging, keep a file's section where an earlier import put it: the
/// existing item's section with the same label (the file's path) wins over
/// the id this batch would allocate, so re-importing a file whose slug
/// collides with another's lands in the same section.
fn adopt_existing_sections(pr: &mut PlannedProject, existing: &[super::SectionMeta]) {
    let existing_ids: BTreeSet<&str> = existing.iter().map(|e| e.id.as_str()).collect();
    let mut assigned: BTreeMap<String, String> = BTreeMap::new();
    // Files the item already holds keep their section.
    for sub in pr.section_ids.keys() {
        if let Some(e) = existing
            .iter()
            .find(|e| e.label == *sub && e.id != "common")
        {
            assigned.insert(sub.clone(), e.id.clone());
        }
    }
    // The rest keep their planned id unless another file already has it.
    for (sub, sid) in &pr.section_ids {
        if assigned.contains_key(sub) {
            continue;
        }
        let base = slug(sub);
        let mut candidate = sid.clone();
        let mut n = 2;
        while candidate == "common"
            || existing_ids.contains(candidate.as_str())
            || assigned.values().any(|v| *v == candidate)
        {
            candidate = format!("{base}_{n}");
            n += 1;
        }
        assigned.insert(sub.clone(), candidate);
    }
    for s in &mut pr.sections {
        if s.id != "common" {
            if let Some(new) = assigned.get(&s.label) {
                s.id.clone_from(new);
            }
        }
    }
    pr.section_ids = assigned;
}

/// Variables that make the dynamic loader run code in any child process
/// (`LD_PRELOAD`, `DYLD_INSERT_LIBRARIES`, ...). Never imported or passed to
/// the verifier.
pub fn is_loader_variable(key: &str) -> bool {
    key.starts_with("LD_") || key.starts_with("DYLD_")
}

/// Resolve `template` through `op run` and compare every key with `pairs`
/// by hash. Returns the number of keys checked.
pub fn verify(op: &Op, pairs: &Pairs, template: &Path, label: &str) -> Result<usize, String> {
    let lines = template::parse(&std::fs::read_to_string(template).map_err(|e| e.to_string())?);
    if let Some(k) = lines
        .iter()
        .filter_map(template::TemplateLine::key)
        .find(|k| is_loader_variable(k))
    {
        return Err(format!(
            "{label}: the template sets {k}; refusing to run a process under it"
        ));
    }
    let keys: Vec<String> = pairs.iter().map(|(k, _)| k.clone()).collect();
    let got = op
        .template_hashes(template, &keys)
        .map_err(|e| format!("{label}: op run failed: {e}"))?;
    let bad: Vec<&str> = pairs
        .iter()
        .filter(|(k, v)| got.get(k).cloned().flatten() != Some(v.sha256_hex()))
        .map(|(k, _)| k.as_str())
        .collect();
    if bad.is_empty() {
        Ok(pairs.len())
    } else {
        Err(format!("{label}: MISMATCH for {}", bad.join(", ")))
    }
}

/// Verify an existing env file against a template.
pub fn verify_file(op: &Op, env_file: &Path, template: &Path) -> Result<usize, String> {
    let read = dotenv::read_env(env_file);
    if !read.errors.is_empty() {
        return Err(format!(
            "{}: refused\n  {}",
            env_file.display(),
            read.errors.join("\n  ")
        ));
    }
    verify(op, &read.pairs, template, &env_file.display().to_string())
}

/// Move a file into the quarantine dir (dir 0700, file 0600), keeping its
/// path relative to the dev root. A symlink is moved as a link.
pub fn quarantine(path: &Path, paths: &Paths) -> Result<String, String> {
    let src = if path.is_absolute() {
        path.to_path_buf()
    } else {
        std::env::current_dir()
            .map_err(|e| e.to_string())?
            .join(path)
    };
    let rel = src.strip_prefix(&paths.dev_root).map_or_else(
        |_| src.to_string_lossy().trim_start_matches('/').to_string(),
        |r| r.to_string_lossy().into_owned(),
    );
    let dst = paths.quarantine.join(&rel);
    if dst.exists() || dst.symlink_metadata().is_ok() {
        return Err(format!("{} already exists", dst.display()));
    }
    let parent = dst.parent().ok_or("bad quarantine path")?;
    create_private_dirs(&paths.quarantine)?;
    create_private_dirs(parent)?;
    std::fs::rename(&src, &dst).map_err(|e| format!("Failed to move {}: {e}", src.display()))?;
    let meta = dst.symlink_metadata().map_err(|e| e.to_string())?;
    if meta.file_type().is_symlink() {
        let target = std::fs::read_link(&dst).map_err(|e| e.to_string())?;
        return Ok(format!(
            "quarantined {rel} (symlink to {})",
            target.display()
        ));
    }
    set_mode(&dst, 0o600)?;
    Ok(format!("quarantined {rel}"))
}

fn create_private_dirs(dir: &Path) -> Result<(), String> {
    let mut builder = std::fs::DirBuilder::new();
    builder.recursive(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::DirBuilderExt;
        builder.mode(0o700);
    }
    builder
        .create(dir)
        .map_err(|e| format!("Failed to create {}: {e}", dir.display()))?;
    set_mode(dir, 0o700)
}

#[cfg(unix)]
fn set_mode(path: &Path, mode: u32) -> Result<(), String> {
    use std::os::unix::fs::PermissionsExt;
    std::fs::set_permissions(path, std::fs::Permissions::from_mode(mode))
        .map_err(|e| format!("Failed to set permissions on {}: {e}", path.display()))
}

#[cfg(not(unix))]
fn set_mode(_path: &Path, _mode: u32) -> Result<(), String> {
    Ok(())
}

// ── Uranus ───────────────────────────────────────────────────────────

/// One `KEY=value` line of a box `.env`, split so the value can be swapped
/// for a reference without touching anything else on the line.
#[derive(Debug, PartialEq, Eq)]
struct BoxLine<'a> {
    prefix: &'a str,
    key: &'a str,
    eq: &'a str,
    quote: &'a str,
    value: &'a str,
    tail: &'a str,
}

fn ident_len(s: &str) -> usize {
    s.char_indices()
        .take_while(|(i, c)| {
            if *i == 0 {
                c.is_ascii_alphabetic() || *c == '_'
            } else {
                c.is_ascii_alphanumeric() || *c == '_'
            }
        })
        .count()
}

fn split_box_line(body: &str) -> Option<BoxLine<'_>> {
    let lead = body.len() - body.trim_start().len();
    let after_ws = &body[lead..];
    let mut starts = vec![lead];
    if let Some(after) = after_ws.strip_prefix("export") {
        let ws = after.len() - after.trim_start().len();
        if ws > 0 {
            starts.insert(0, lead + 6 + ws);
        }
    }
    for start in starts {
        let rest = &body[start..];
        let klen = ident_len(rest);
        if klen == 0 {
            continue;
        }
        let key = &rest[..klen];
        let after_key = &rest[klen..];
        let ws1 = after_key.len() - after_key.trim_start().len();
        let Some(after_eq) = after_key[ws1..].strip_prefix('=') else {
            continue;
        };
        let ws2 = after_eq.len() - after_eq.trim_start().len();
        let eq_len = ws1 + 1 + ws2;
        let eq = &after_key[..eq_len];
        let val_part = &after_key[eq_len..];
        let quote = match val_part.chars().next() {
            Some(q @ ('\'' | '"')) => &val_part[..q.len_utf8()],
            _ => "",
        };
        let after_q = &val_part[quote.len()..];
        let vlen: usize = after_q
            .chars()
            .take_while(|c| !matches!(c, '\'' | '"' | '#') && !c.is_whitespace())
            .map(char::len_utf8)
            .sum();
        let value = &after_q[..vlen];
        let mut after_v = &after_q[vlen..];
        if !quote.is_empty() {
            after_v = after_v.strip_prefix(quote)?;
        }
        let t = after_v.trim_start();
        if !(t.is_empty() || t.starts_with('#')) {
            return None;
        }
        return Some(BoxLine {
            prefix: &body[..start],
            key,
            eq,
            quote,
            value,
            tail: after_v,
        });
    }
    None
}

fn safe_value(v: &str) -> bool {
    !v.is_empty()
        && v.chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '_' | '.' | '-'))
}

fn provider_title(provider: &str, label: &str, service: &str, taken: &BTreeSet<String>) -> String {
    let base = format!("{provider}{TITLE_SEPARATOR}{label}");
    if !taken.contains(&base) {
        base
    } else if label == "main" {
        format!("{provider}{TITLE_SEPARATOR}{service}")
    } else {
        format!("{provider}{TITLE_SEPARATOR}{label} ({service})")
    }
}

/// The box `.env` with each shared provider key replaced by
/// `{{ op://<vault>/<id>/credential }}`. `resolve` returns the item for a
/// `(key, value)`, creating it when needed. Returns the template, the number
/// of keys, and `KEY->title` for each swap.
fn uranus_template(
    text: &str,
    mut resolve: impl FnMut(&str, &SecretValue) -> Result<ProviderEntry, String>,
) -> Result<(String, usize, Vec<String>), String> {
    let mut out = Vec::new();
    let mut refs = Vec::new();
    let mut nkeys = 0;
    for line in text.split('\n') {
        let (body, cr) = line.strip_suffix('\r').map_or((line, ""), |b| (b, "\r"));
        if dotenv_has_key(body) {
            nkeys += 1;
        }
        let mut new_body = body.to_string();
        if let Some(l) = split_box_line(body) {
            if safe_value(l.value) && provider_of(l.key).is_some() {
                let e = resolve(l.key, &SecretValue::new(l.value))?;
                new_body = format!(
                    "{}{}{}{}{{{{ op://{}/{}/credential }}}}{}{}",
                    l.prefix, l.key, l.eq, l.quote, e.vault, e.id, l.quote, l.tail
                );
                refs.push(format!("{}->{}", l.key, e.title));
            }
        }
        out.push(new_body + cr);
    }
    Ok((out.join("\n"), nkeys, refs))
}

fn dotenv_has_key(body: &str) -> bool {
    let t = body.trim_start();
    let t = t
        .strip_prefix("export")
        .filter(|a| a.starts_with(char::is_whitespace))
        .map_or(t, str::trim_start);
    let k = ident_len(t);
    k > 0 && t[k..].trim_start().starts_with('=')
}

/// Every value on a `KEY=value` line, for redacting errors.
fn box_values(text: &str) -> Vec<String> {
    text.lines()
        .filter(|l| dotenv_has_key(l))
        .filter_map(|l| l.split_once('='))
        .map(|(_, v)| v.trim().trim_matches(|c| c == '\'' || c == '"').to_string())
        .filter(|v| v.len() >= 4)
        .collect()
}

#[derive(Debug, Clone)]
pub struct UranusImportOptions {
    pub vault: String,
    pub force: bool,
    /// `user@host` for ssh (`URANUS_HOST`, default `root@192.168.2.222`).
    pub host: String,
}

impl UranusImportOptions {
    pub fn from_env(force: bool) -> Self {
        Self {
            vault: VAULT.to_string(),
            force,
            host: std::env::var("URANUS_HOST").unwrap_or_else(|_| "root@192.168.2.222".to_string()),
        }
    }
}

/// Store each Uranus service's box `.env` as a 1Password Document,
/// byte-for-byte, with shared provider keys swapped for references.
/// `~/bin/deploy` then sends it with every deploy.
pub fn uranus_import(
    op: &Op,
    names: &[String],
    opts: &UranusImportOptions,
    log: &mut dyn FnMut(String),
) -> Result<(), String> {
    let op = op.in_vault(&opts.vault);
    let mut registry = load_uranus()?;
    let docs: BTreeSet<String> = op
        .list_items(&["uranus"], &[])
        .map_err(e2s)?
        .into_iter()
        .map(|i| i.title)
        .collect();
    let date = today();
    for name in names {
        if name.is_empty()
            || !name
                .chars()
                .all(|c| c.is_ascii_alphanumeric() || matches!(c, '_' | '.' | '-'))
        {
            return Err(format!("bad service name {name:?}"));
        }
        if let Some(e) = registry.get(name).filter(|_| !opts.force) {
            log(format!("skip {name}: already imported ({})", e.doc));
            continue;
        }
        let out = std::process::Command::new("ssh")
            .args(["-o", "ConnectTimeout=5", &opts.host])
            .arg(format!("cat /mnt/user/appdata/{name}-src/.env"))
            .stdin(std::process::Stdio::null())
            .output()
            .map_err(|e| format!("{name}: could not run ssh: {e}"))?;
        if !out.status.success() {
            return Err(format!(
                "{name}: could not read /mnt/user/appdata/{name}-src/.env on the box"
            ));
        }
        let orig = SecretBytes::new(out.stdout);
        let text = String::from_utf8(orig.expose().to_vec())
            .map_err(|_| format!("{name}: box .env is not UTF-8"))?;
        let secrets = box_values(&text);
        let redact = |m: String| super::cli::redact(&m, &secrets);
        let (template, nkeys, refs) = uranus_template(&text, |key, value| {
            let h = value.sha256_hex();
            if let Some(e) = Manifest::load_default()?.provider_by_hash(&h) {
                return Ok(e.clone());
            }
            let (pname, label) = provider_of(key).ok_or("not a provider key")?;
            let taken: BTreeSet<String> = Manifest::load_default()?
                .providers
                .values()
                .map(|e| e.title.clone())
                .collect();
            let title = provider_title(pname, label, name, &taken);
            let tags = vec![
                "env2op".to_string(),
                format!("provider:{}", slug(pname)),
                format!("repo:{name}"),
                "uranus".to_string(),
            ];
            let mut item = FullItem::new(&title, "API_CREDENTIAL", &tags);
            item.push_field("credential", "credential", "CONCEALED", None, value);
            item.set_notes(&format!(
                "Imported by TARS on {date}. Used by:\n- Uranus {name}/.env {key}"
            ));
            let created = op.create_item(&item).map_err(|e| redact(e.to_string()))?;
            let entry = ProviderEntry {
                id: created.id,
                title: title.clone(),
                vault: opts.vault.clone(),
            };
            let e2 = entry.clone();
            Manifest::update(|m| m.set_provider(&h, e2))?;
            log(format!("created provider item {}  {title}", entry.id));
            Ok(entry)
        })?;
        let injected = op
            .inject(template.as_bytes())
            .map_err(|e| format!("{name}: op inject failed: {}", redact(e.to_string())))?;
        if injected.expose() != orig.expose() {
            return Err(format!(
                "{name}: op inject output differs from the box .env; nothing stored"
            ));
        }
        let title = format!("uranus{TITLE_SEPARATOR}{name} .env");
        if docs.contains(&title) && !opts.force {
            return Err(format!(
                "a document titled '{title}' already exists in {}",
                opts.vault
            ));
        }
        let tags = vec![
            "env2op".to_string(),
            "uranus".to_string(),
            format!("repo:{name}"),
        ];
        let doc = op
            .document_create(
                &title,
                ".env",
                &tags,
                &SecretBytes::new(template.into_bytes()),
            )
            .map_err(|e| redact(e.to_string()))?;
        registry.insert(
            name.clone(),
            UranusEntry {
                doc: doc.clone(),
                title,
                imported: date.clone(),
            },
        );
        save_uranus(&registry)?;
        let shared = if refs.is_empty() {
            "none".to_string()
        } else {
            refs.join(", ")
        };
        log(format!(
            "imported {name}: {nkeys} keys, document {doc}, shared refs: {shared}"
        ));
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn write(dir: &Path, rel: &str, text: &str) {
        let p = dir.join(rel);
        std::fs::create_dir_all(p.parent().unwrap()).unwrap();
        std::fs::write(p, text).unwrap();
    }

    #[test]
    fn provider_mapping_matches_env2op() {
        assert_eq!(
            provider_of("ANTHROPIC_API_KEY"),
            Some(("Anthropic", "main"))
        );
        assert_eq!(
            provider_of("GOOGLE_AI_API_KEY"),
            Some(("Google Gemini", "main"))
        );
        assert_eq!(provider_of("OPENSEA_PAT"), Some(("OpenSea", "PAT")));
        assert_eq!(provider_of("FOO_API_KEY"), None);
        assert!(is_wallet("DEPLOYER_PRIVATE_KEY"));
        assert!(!is_wallet("APPLE_PRIVATE_KEY"));
    }

    #[test]
    fn names_and_paths() {
        assert_eq!(template_name(".dev.vars"), "dev.vars.op");
        assert_eq!(template_name(".env.production"), "env.production.op");
        assert!(is_env_file_name(".env.local"));
        assert!(!is_env_file_name(".env.example"));
        assert!(!is_env_file_name("env.op"));
        let e = entry_for_rel("gch/apps/api/.dev.vars", Path::new("/d"), false).unwrap();
        assert_eq!(e.repo, "gch");
        assert_eq!(
            e.template_path(),
            PathBuf::from("/d/gch/apps/api/dev.vars.op")
        );
        assert!(entry_for_rel("gch/../x/.env", Path::new("/d"), false).is_err());
        assert!(entry_for_rel("gch//tmp/x/.env", Path::new("/d"), false).is_err());
        assert!(is_loader_variable("LD_PRELOAD") && is_loader_variable("DYLD_INSERT_LIBRARIES"));
    }

    #[test]
    fn plan_lays_out_providers_and_common_sections() {
        let dir = tempfile::tempdir().unwrap();
        write(
            dir.path(),
            "alpha/.env",
            "ANTHROPIC_API_KEY=sk-a\nDB=postgres://x\nJWT=jwt-shared-9\n",
        );
        write(
            dir.path(),
            "alpha/web/.env",
            "ANTHROPIC_API_KEY=sk-a\nJWT=jwt-shared-9\nEMPTY=\n",
        );
        write(
            dir.path(),
            "beta/.env",
            "ANTHROPIC_API_KEY=sk-b\nOPENAI_API_KEY=sk-o\n",
        );
        write(dir.path(), "gamma/.env", "ANTHROPIC_API_KEY=sk-b\nBAD=$X\n");
        let entries = ["alpha/.env", "alpha/web/.env", "beta/.env", "gamma/.env"]
            .iter()
            .map(|r| entry_for_rel(r, dir.path(), false).unwrap())
            .collect();
        let mut manifest = Manifest::default();
        manifest.providers.insert(
            SecretValue::new("sk-o").sha256_hex(),
            ProviderEntry {
                id: "known1".into(),
                title: "OpenAI · main".into(),
                vault: "Dev".into(),
            },
        );
        let plan = build_plan(entries, &manifest, None);
        assert_eq!(plan.refused.len(), 1, "gamma is refused");
        let titles: Vec<&str> = plan.providers.iter().map(|p| p.title.as_str()).collect();
        // sk-a: alpha (two files, one repo); sk-b: beta only (gamma refused).
        // Ties break on the first file, so alpha's key is "main".
        assert!(titles.contains(&"Anthropic · main"));
        assert!(titles.contains(&"Anthropic · beta"));
        let openai = plan
            .providers
            .iter()
            .find(|p| p.title == "OpenAI · main")
            .unwrap();
        assert_eq!(openai.id.as_deref(), Some("known1"));
        let alpha = plan.projects.iter().find(|p| p.repo == "alpha").unwrap();
        assert!(alpha.common.contains("JWT"));
        assert_eq!(alpha.sections[0].id, "common");
        assert!(alpha
            .sections
            .iter()
            .any(|s| s.id == "env" && s.fields.iter().any(|(k, _)| k == "DB")));
        assert!(
            plan.projects.iter().all(|p| p.repo != "beta"),
            "beta has only provider keys"
        );
        let summary = serde_json::to_string(&plan.summary()).unwrap();
        for v in ["sk-a", "sk-b", "sk-o", "postgres://x", "jwt-shared-9"] {
            assert!(!summary.contains(v), "summary leaks {v}");
        }
    }

    #[test]
    fn plan_avoids_taken_titles_and_colliding_sections() {
        let dir = tempfile::tempdir().unwrap();
        write(
            dir.path(),
            "delta/apps/a/.env",
            "OPENAI_API_KEY=sk-new\nK=one\n",
        );
        write(dir.path(), "delta/apps_a/.env", "K=two\n");
        let entries = ["delta/apps/a/.env", "delta/apps_a/.env"]
            .iter()
            .map(|r| entry_for_rel(r, dir.path(), false).unwrap())
            .collect();
        let mut manifest = Manifest::default();
        manifest.providers.insert(
            "otherhash".into(),
            ProviderEntry {
                id: "x".into(),
                title: "OpenAI · main".into(),
                vault: "Dev".into(),
            },
        );
        let plan = build_plan(entries, &manifest, None);
        assert_eq!(
            plan.providers[0].title, "OpenAI · delta",
            "main is taken by another value"
        );
        let pr = &plan.projects[0];
        let ids: BTreeSet<&str> = pr.sections.iter().map(|s| s.id.as_str()).collect();
        assert_eq!(ids, ["apps_a_env", "apps_a_env_2"].into_iter().collect());
        let refs: Vec<String> = plan
            .files
            .iter()
            .map(|f| {
                plan.reference_for(
                    f,
                    "K",
                    &f.pairs.iter().find(|(k, _)| k == "K").unwrap().1,
                    "Dev",
                )
            })
            .collect();
        assert_ne!(refs[0], refs[1], "each file keeps its own value");
    }

    #[test]
    fn merge_reuses_the_existing_section_of_a_file() {
        let dir = tempfile::tempdir().unwrap();
        write(dir.path(), "delta/apps_a/.env", "K=two\n");
        let entries = vec![entry_for_rel("delta/apps_a/.env", dir.path(), false).unwrap()];
        let mut plan = build_plan(entries, &Manifest::default(), None);
        assert_eq!(plan.projects[0].sections[0].id, "apps_a_env");
        // An earlier import put this file in apps_a_env_2 (apps/a/.env took apps_a_env).
        let existing = vec![
            super::super::SectionMeta {
                id: "apps_a_env".into(),
                label: "apps/a/.env".into(),
            },
            super::super::SectionMeta {
                id: "apps_a_env_2".into(),
                label: "apps_a/.env".into(),
            },
        ];
        adopt_existing_sections(&mut plan.projects[0], &existing);
        assert_eq!(plan.projects[0].sections[0].id, "apps_a_env_2");
        let f = &plan.files[0];
        let r = plan.reference_for(f, "K", &f.pairs[0].1, "Dev");
        assert!(r.ends_with("/apps_a_env_2/K"), "{r}");
    }

    #[test]
    fn adopted_sections_never_collide_with_new_files() {
        let dir = tempfile::tempdir().unwrap();
        write(dir.path(), "delta/apps/a/.env", "K=one\n");
        write(dir.path(), "delta/apps_a/.env", "J=old\nK=two\n");
        let entries = ["delta/apps/a/.env", "delta/apps_a/.env"]
            .iter()
            .map(|r| entry_for_rel(r, dir.path(), false).unwrap())
            .collect();
        let mut plan = build_plan(entries, &Manifest::default(), None);
        // An earlier import of only apps_a/.env took apps_a_env.
        let existing = vec![super::super::SectionMeta {
            id: "apps_a_env".into(),
            label: "apps_a/.env".into(),
        }];
        adopt_existing_sections(&mut plan.projects[0], &existing);
        let ids: BTreeMap<String, String> = plan.projects[0]
            .sections
            .iter()
            .map(|s| (s.label.clone(), s.id.clone()))
            .collect();
        assert_eq!(ids["apps_a/.env"], "apps_a_env");
        assert_eq!(ids["apps/a/.env"], "apps_a_env_2");
    }

    #[test]
    fn box_lines_swap_only_provider_values() {
        let text = "# box\nexport OPENAI_API_KEY=\"sk-proj_1\" # main\nOTHER=keep\r\nANTHROPIC_API_KEY=has space\n";
        let (tpl, nkeys, refs) = uranus_template(text, |_, _| {
            Ok(ProviderEntry {
                id: "abc".into(),
                title: "OpenAI · main".into(),
                vault: "Dev".into(),
            })
        })
        .unwrap();
        assert_eq!(nkeys, 3);
        assert_eq!(refs, vec!["OPENAI_API_KEY->OpenAI · main".to_string()]);
        assert!(tpl.contains("export OPENAI_API_KEY=\"{{ op://Dev/abc/credential }}\" # main"));
        assert!(tpl.contains("OTHER=keep\r\n"));
        assert!(
            tpl.contains("ANTHROPIC_API_KEY=has space"),
            "unsafe values are left alone"
        );
    }

    #[test]
    fn provider_title_avoids_taken_titles() {
        let taken: BTreeSet<String> = ["Anthropic · main".to_string()].into();
        assert_eq!(
            provider_title("Anthropic", "main", "dunkirk", &taken),
            "Anthropic · dunkirk"
        );
        assert_eq!(
            provider_title("OpenAI", "main", "dunkirk", &taken),
            "OpenAI · main"
        );
    }

    #[cfg(unix)]
    #[test]
    fn quarantine_moves_and_restricts() {
        use std::os::unix::fs::PermissionsExt;
        let dir = tempfile::tempdir().unwrap();
        let paths = Paths {
            dev_root: dir.path().join("dev"),
            quarantine: dir.path().join("q"),
        };
        write(&paths.dev_root, "repo/.env", "A=1\n");
        let msg = quarantine(&paths.dev_root.join("repo/.env"), &paths).unwrap();
        assert_eq!(msg, "quarantined repo/.env");
        let moved = paths.quarantine.join("repo/.env");
        assert_eq!(
            std::fs::metadata(&moved).unwrap().permissions().mode() & 0o777,
            0o600
        );
        assert_eq!(
            std::fs::metadata(&paths.quarantine)
                .unwrap()
                .permissions()
                .mode()
                & 0o777,
            0o700
        );
        assert!(!paths.dev_root.join("repo/.env").exists());
        write(&paths.dev_root, "repo/.env", "A=2\n");
        assert!(
            quarantine(&paths.dev_root.join("repo/.env"), &paths).is_err(),
            "never overwrites"
        );
    }

    /// End to end against the real vault: import a throwaway repo's `.env`
    /// (a Secure Note, no provider keys), verify the template through `op
    /// run`, quarantine the file, then delete the item. Uses a temp manifest.
    /// Run with `cargo test -p tars-core -- --ignored real_import`.
    #[test]
    #[ignore = "needs 1Password"]
    fn real_import_round_trip() {
        let dir = tempfile::tempdir().unwrap();
        std::env::set_var("ENV2OP_MANIFEST", dir.path().join("manifest.json"));
        let stamp = chrono::Utc::now().timestamp_micros();
        let repo = format!("tars-import-selftest-{stamp}");
        let paths = Paths {
            dev_root: dir.path().join("dev"),
            quarantine: dir.path().join("q"),
        };
        write(
            &paths.dev_root,
            &format!("{repo}/.env"),
            &format!("DB_URL=postgres://selftest-{stamp}\nEMPTY=\nPEM=\"line1\nline2-{stamp}\"\n"),
        );
        write(
            &paths.dev_root,
            &format!("{repo}/.dev.vars"),
            &format!("DB_URL=postgres://selftest-{stamp}\n"),
        );
        let entries = vec![
            entry_for_rel(&format!("{repo}/.env"), &paths.dev_root, false).unwrap(),
            entry_for_rel(&format!("{repo}/.dev.vars"), &paths.dev_root, true).unwrap(),
        ];
        let plan = build_plan(entries, &Manifest::default(), None);
        assert!(plan.refused.is_empty(), "{:?}", plan.refused);
        let op = Op::locate().unwrap();
        let opts = ApplyOptions {
            vault: VAULT.to_string(),
            quarantine: true,
            force: false,
            skip_refused: false,
            paths: paths.clone(),
        };
        let result = apply(&op, plan, &opts, &mut |_| {});
        let manifest = Manifest::load_default().unwrap();
        if let Some(id) = manifest.projects.get(&repo) {
            let _ = std::process::Command::new("op")
                .args(["item", "delete", id, "--vault", VAULT])
                .status();
        }
        let report = result.unwrap();
        assert_eq!(report.templates.len(), 2);
        assert_eq!(
            report.quarantined,
            vec![format!("{repo}/.env")],
            ".dev.vars was keep"
        );
        let tpl = std::fs::read_to_string(paths.dev_root.join(format!("{repo}/env.op"))).unwrap();
        assert!(tpl.contains("DB_URL=op://Dev/") && tpl.contains("/common/DB_URL"));
        assert!(tpl.contains("EMPTY=\n"));
        assert!(!tpl.contains("selftest"), "no values in templates");
        let dv =
            std::fs::read_to_string(paths.dev_root.join(format!("{repo}/dev.vars.op"))).unwrap();
        assert!(dv.contains("CLOUDFLARE_INCLUDE_PROCESS_ENV=true"));
        assert!(paths.quarantine.join(format!("{repo}/.env")).exists());
    }
}
