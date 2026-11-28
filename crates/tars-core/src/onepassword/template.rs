//! env templates: `env.op`, `dev.vars.op`, `env.production.op`, ... (a
//! `.env*` file's name without the leading dot, plus `.op`), as env2op writes
//! them. Lines are `KEY=op://...`, `KEY=` (empty literal), `KEY=literal` or
//! comments. Templates hold references only, so reading them is safe.

use serde::Serialize;
use std::path::{Path, PathBuf};

/// `op://<vault>/<item>/[<section>/]<field>`, optionally `?attribute=...`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct OpRef {
    pub vault: String,
    pub item: String,
    pub section: Option<String>,
    pub field: String,
    /// `attribute=otp` etc., without the `?`. Kept so a rebuilt reference
    /// means the same thing.
    pub query: Option<String>,
}

impl OpRef {
    pub fn parse(s: &str) -> Option<Self> {
        let rest = s.trim().strip_prefix("op://")?;
        let (rest, query) = match rest.split_once('?') {
            Some((r, q)) => (r, Some(q.to_string())),
            None => (rest, None),
        };
        let parts: Vec<&str> = rest.split('/').collect();
        let (vault, item, section, field) = match parts.as_slice() {
            [v, i, f] => (*v, *i, None, *f),
            [v, i, s, f] => (*v, *i, Some((*s).to_string()), *f),
            _ => return None,
        };
        if [vault, item, field].iter().any(|p| p.is_empty()) || section.as_deref() == Some("") {
            return None;
        }
        Some(Self {
            vault: vault.to_string(),
            item: item.to_string(),
            section,
            field: field.to_string(),
            query: query.filter(|q| !q.is_empty()),
        })
    }

    /// `[section/]field`
    pub fn path(&self) -> String {
        match &self.section {
            Some(s) => format!("{s}/{}", self.field),
            None => self.field.clone(),
        }
    }
}

impl std::fmt::Display for OpRef {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "op://{}/{}/{}", self.vault, self.item, self.path())?;
        if let Some(q) = &self.query {
            write!(f, "?{q}")?;
        }
        Ok(())
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum LineKind {
    Blank,
    Comment,
    Reference {
        key: String,
        reference: OpRef,
    },
    Empty {
        key: String,
    },
    Literal {
        key: String,
        value: String,
    },
    /// Not `KEY=value`; kept verbatim.
    Other,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct TemplateLine {
    pub raw: String,
    #[serde(flatten)]
    pub kind: LineKind,
}

impl TemplateLine {
    pub fn key(&self) -> Option<&str> {
        match &self.kind {
            LineKind::Reference { key, .. }
            | LineKind::Empty { key }
            | LineKind::Literal { key, .. } => Some(key),
            _ => None,
        }
    }

    pub fn reference(&self) -> Option<&OpRef> {
        match &self.kind {
            LineKind::Reference { reference, .. } => Some(reference),
            _ => None,
        }
    }
}

fn valid_key(k: &str) -> bool {
    let mut chars = k.chars();
    chars
        .next()
        .is_some_and(|c| c.is_ascii_alphabetic() || c == '_')
        && chars.all(|c| c.is_ascii_alphanumeric() || c == '_')
}

pub fn parse_line(raw: &str) -> TemplateLine {
    let trimmed = raw.trim();
    let kind = if trimmed.is_empty() {
        LineKind::Blank
    } else if trimmed.starts_with('#') {
        LineKind::Comment
    } else {
        let body = trimmed.strip_prefix("export ").unwrap_or(trimmed);
        match body.split_once('=') {
            Some((k, v)) if valid_key(k.trim()) => {
                let key = k.trim().to_string();
                let value = v.trim();
                let unquoted = value
                    .strip_prefix('"')
                    .and_then(|s| s.strip_suffix('"'))
                    .or_else(|| value.strip_prefix('\'').and_then(|s| s.strip_suffix('\'')))
                    .unwrap_or(value);
                if unquoted.is_empty() {
                    LineKind::Empty { key }
                } else if let Some(reference) = OpRef::parse(unquoted) {
                    LineKind::Reference { key, reference }
                } else {
                    LineKind::Literal {
                        key,
                        value: unquoted.to_string(),
                    }
                }
            }
            _ => LineKind::Other,
        }
    };
    TemplateLine {
        raw: raw.to_string(),
        kind,
    }
}

pub fn parse(text: &str) -> Vec<TemplateLine> {
    let text = text.strip_suffix('\n').unwrap_or(text);
    if text.is_empty() {
        return Vec::new();
    }
    text.split('\n')
        .map(|l| parse_line(l.strip_suffix('\r').unwrap_or(l)))
        .collect()
}

/// Lines back to text, with a trailing newline.
pub fn render(lines: &[TemplateLine]) -> String {
    let mut out: String = lines
        .iter()
        .map(|l| l.raw.as_str())
        .collect::<Vec<_>>()
        .join("\n");
    out.push('\n');
    out
}

/// `KEY=op://...`
pub fn reference_line(key: &str, reference: &OpRef) -> TemplateLine {
    parse_line(&format!("{key}={reference}"))
}

/// True for `env.op`, `env.local.op`, `dev.vars.op`, `env.production.op`, ...
pub fn is_template_name(name: &str) -> bool {
    let Some(stem) = name.strip_suffix(".op") else {
        return false;
    };
    let rest = if let Some(r) = stem.strip_prefix("dev.vars") {
        r
    } else if let Some(r) = stem.strip_prefix("env") {
        r
    } else {
        return false;
    };
    rest.is_empty()
        || (rest.starts_with('.')
            && rest.len() > 1
            && rest[1..]
                .chars()
                .all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '_' | '-')))
}

/// Directories never worth descending into.
pub(crate) const SKIP_DIRS: [&str; 22] = [
    "node_modules",
    ".git",
    "target",
    "build",
    "dist",
    "out",
    ".next",
    ".nuxt",
    ".svelte-kit",
    ".turbo",
    ".wrangler",
    ".venv",
    "venv",
    "__pycache__",
    "Pods",
    "DerivedData",
    ".dart_tool",
    ".gradle",
    "vendor",
    ".build",
    ".expo",
    "coverage",
];

/// Templates under `root`, skipping dependency and build output, sorted.
pub fn find_templates(root: &Path, max_depth: usize) -> Vec<PathBuf> {
    let mut found: Vec<PathBuf> = walkdir::WalkDir::new(root)
        .max_depth(max_depth)
        .follow_links(false)
        .into_iter()
        .filter_entry(|e| {
            e.depth() == 0
                || !(e.file_type().is_dir()
                    && SKIP_DIRS.contains(&e.file_name().to_string_lossy().as_ref()))
        })
        .filter_map(Result::ok)
        .filter(|e| e.file_type().is_file())
        .filter(|e| is_template_name(&e.file_name().to_string_lossy()))
        .map(walkdir::DirEntry::into_path)
        .collect();
    found.sort();
    found
}

#[cfg(test)]
mod tests {
    use super::*;

    const SAMPLE: &str = "# 1Password references for .dev.vars (env2op, 2026-11-26).\n\
# Run with: opr -f dev.vars.op <command>\n\
DATABASE_URL=op://Dev/wiarbww4go4rramcnwlh4owtca/common/DATABASE_URL\n\
ANTHROPIC_API_KEY=op://Dev/7gmsftmiuwru2ssxjrw5rpcokq/credential\n\
NTFY_URL=\n\
CLOUDFLARE_INCLUDE_PROCESS_ENV=true\n";

    #[test]
    fn parses_every_line_kind_and_round_trips() {
        let lines = parse(SAMPLE);
        assert_eq!(lines.len(), 6);
        assert!(matches!(lines[0].kind, LineKind::Comment));
        let r = lines[2].reference().unwrap();
        assert_eq!(r.item, "wiarbww4go4rramcnwlh4owtca");
        assert_eq!(r.section.as_deref(), Some("common"));
        assert_eq!(r.field, "DATABASE_URL");
        let p = lines[3].reference().unwrap();
        assert_eq!(p.section, None);
        assert_eq!(
            p.to_string(),
            "op://Dev/7gmsftmiuwru2ssxjrw5rpcokq/credential"
        );
        assert!(matches!(&lines[4].kind, LineKind::Empty { key } if key == "NTFY_URL"));
        assert!(matches!(&lines[5].kind, LineKind::Literal { value, .. } if value == "true"));
        assert_eq!(render(&lines), SAMPLE);
    }

    #[test]
    fn template_names() {
        for ok in [
            "env.op",
            "env.local.op",
            "dev.vars.op",
            "env.production.op",
            "env.development.local.op",
        ] {
            assert!(is_template_name(ok), "{ok}");
        }
        for bad in [
            "env",
            "foo.op",
            "environment.op",
            ".env.op",
            "env..op",
            "dev.vars",
        ] {
            assert!(!is_template_name(bad), "{bad}");
        }
    }

    #[test]
    fn op_ref_rejects_garbage() {
        assert!(OpRef::parse("op://Dev/item").is_none());
        assert!(OpRef::parse("op://Dev//x").is_none());
        assert!(OpRef::parse("https://x").is_none());
        let r = OpRef::parse("op://Dev/i/s/f?attribute=otp").unwrap();
        assert_eq!(r.path(), "s/f");
        assert_eq!(r.to_string(), "op://Dev/i/s/f?attribute=otp");
    }

    #[test]
    fn find_templates_skips_node_modules() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::create_dir_all(dir.path().join("apps/api")).unwrap();
        std::fs::create_dir_all(dir.path().join("node_modules/x")).unwrap();
        std::fs::write(dir.path().join("env.op"), "A=\n").unwrap();
        std::fs::write(dir.path().join("apps/api/dev.vars.op"), "A=\n").unwrap();
        std::fs::write(dir.path().join("node_modules/x/env.op"), "A=\n").unwrap();
        let found = find_templates(dir.path(), 6);
        assert_eq!(found.len(), 2);
    }
}
