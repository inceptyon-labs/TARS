//! Checks that no Tauri command except the explicit reveals returns secret
//! material.
//!
//! Values read from 1Password only exist as `SecretValue`, `SecretBytes` or
//! `FullItem`. This test reads every command registered in `lib.rs`, expands
//! its return type through the struct definitions in this crate and
//! `tars-core`, and fails if one of those types is reachable from a command
//! that is not in [`REVEALS`]. It also fails if a response struct defined in
//! a secrets module has a value-like field (`key`, `secret`, `value`, ...)
//! typed as a plain string.

use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};

/// The only commands allowed to return a value, each on an explicit
/// per-item user action.
const REVEALS: [&str; 4] = [
    "reveal_api_key",
    "get_project_secret",
    "reveal_developer_credential",
    "reveal_uranus_env",
];

const VALUE_TYPES: [&str; 3] = ["SecretValue", "SecretBytes", "FullItem"];

const SECRET_MODULES: [&str; 7] = [
    "api_keys.rs",
    "metadata.rs",
    "developer.rs",
    "onepassword.rs",
    "project_env.rs",
    "uranus.rs",
    "secrets_migration.rs",
];

const VALUE_FIELD_NAMES: [&str; 8] = [
    "key",
    "secret",
    "value",
    "password",
    "plaintext",
    "token",
    "credential",
    "content",
];

fn rust_files(dir: &Path, out: &mut Vec<PathBuf>) {
    for entry in std::fs::read_dir(dir).unwrap().flatten() {
        let p = entry.path();
        if p.is_dir() {
            rust_files(&p, out);
        } else if p.extension().is_some_and(|e| e == "rs") {
            out.push(p);
        }
    }
}

fn manifest_dir() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
}

fn registered_commands() -> Vec<String> {
    let lib = std::fs::read_to_string(manifest_dir().join("src/lib.rs")).unwrap();
    let start = lib
        .find("generate_handler![")
        .expect("generate_handler! in lib.rs");
    let end = start + lib[start..].find("])").expect("end of generate_handler!");
    lib[start..end]
        .split("commands::")
        .skip(1)
        .map(|s| {
            s.chars()
                .take_while(|c| c.is_alphanumeric() || *c == '_')
                .collect()
        })
        .collect()
}

/// Strip `//` comments so doc text doesn't confuse the scan.
fn strip_comments(src: &str) -> String {
    src.lines()
        .map(|l| l.find("//").map_or(l, |i| &l[..i]))
        .collect::<Vec<_>>()
        .join("\n")
}

/// `fn name(...) -> Ret {` -> `Ret` (or `()`).
fn return_type(src: &str, name: &str) -> Option<String> {
    for needle in [format!("pub async fn {name}("), format!("pub fn {name}(")] {
        if let Some(start) = src.find(&needle) {
            let rest = &src[start + needle.len() - 1..];
            let mut depth = 0i32;
            let mut close = None;
            for (i, c) in rest.char_indices() {
                match c {
                    '(' => depth += 1,
                    ')' => {
                        depth -= 1;
                        if depth == 0 {
                            close = Some(i);
                            break;
                        }
                    }
                    _ => {}
                }
            }
            let after = &rest[close? + 1..];
            let body = after.find('{')?;
            let sig = after[..body].trim();
            return Some(
                sig.strip_prefix("->")
                    .map_or_else(|| "()".to_string(), |t| t.trim().to_string()),
            );
        }
    }
    None
}

/// struct / type alias name -> the type text of its fields; plus, per
/// struct, `(field name, field type)` and the file it is defined in.
type Fields = Vec<(String, String)>;

fn type_definitions(files: &[PathBuf]) -> BTreeMap<String, (Fields, PathBuf)> {
    let mut defs = BTreeMap::new();
    for f in files {
        let src = strip_comments(&std::fs::read_to_string(f).unwrap());
        let mut rest = src.as_str();
        while let Some(i) = rest.find("struct ") {
            let after = &rest[i + 7..];
            let name: String = after
                .chars()
                .take_while(|c| c.is_alphanumeric() || *c == '_')
                .collect();
            let tail = &after[name.len()..];
            let fields = if let Some(body_start) = tail
                .find('{')
                .filter(|b| !tail[..*b].contains(';') && !tail[..*b].contains('('))
            {
                let body_end = tail[body_start..]
                    .find('}')
                    .map_or(tail.len(), |e| body_start + e);
                tail[body_start + 1..body_end]
                    .split(',')
                    .filter_map(|field| {
                        let field = field
                            .lines()
                            .filter(|l| !l.trim_start().starts_with('#'))
                            .collect::<Vec<_>>()
                            .join(" ");
                        let (n, t) = field.split_once(':')?;
                        let n = n
                            .trim()
                            .trim_start_matches("pub(crate)")
                            .trim_start_matches("pub")
                            .trim();
                        Some((n.to_string(), t.trim().to_string()))
                    })
                    .collect()
            } else if let Some(paren) = tail.find('(').filter(|p| !tail[..*p].contains(';')) {
                let end = tail[paren..].find(')').map_or(tail.len(), |e| paren + e);
                vec![("0".to_string(), tail[paren + 1..end].to_string())]
            } else {
                Vec::new()
            };
            if !name.is_empty() {
                defs.insert(name, (fields, f.clone()));
            }
            rest = after;
        }
        let mut rest = src.as_str();
        while let Some(i) = rest.find("type ") {
            let after = &rest[i + 5..];
            if let Some(eq) = after.find('=') {
                let name = after[..eq].trim().to_string();
                if name.chars().all(|c| c.is_alphanumeric() || c == '_') && !name.is_empty() {
                    let end = after[eq..].find(';').map_or(after.len(), |e| eq + e);
                    defs.insert(
                        name,
                        (
                            vec![("=".to_string(), after[eq + 1..end].to_string())],
                            f.clone(),
                        ),
                    );
                }
            }
            rest = after;
        }
    }
    defs
}

fn idents(ty: &str) -> Vec<String> {
    let mut out = Vec::new();
    let mut cur = String::new();
    for c in ty.chars() {
        if c.is_alphanumeric() || c == '_' {
            cur.push(c);
        } else if !cur.is_empty() {
            out.push(std::mem::take(&mut cur));
        }
    }
    if !cur.is_empty() {
        out.push(cur);
    }
    out.into_iter()
        .filter(|s| s.starts_with(|c: char| c.is_ascii_uppercase()))
        .collect()
}

/// Every type name reachable from `ty`.
fn reachable(ty: &str, defs: &BTreeMap<String, (Fields, PathBuf)>) -> BTreeSet<String> {
    let mut seen = BTreeSet::new();
    let mut stack = idents(ty);
    while let Some(t) = stack.pop() {
        if !seen.insert(t.clone()) {
            continue;
        }
        if let Some((fields, _)) = defs.get(&t) {
            for (_, ft) in fields {
                stack.extend(idents(ft));
            }
        }
    }
    seen
}

#[test]
fn only_reveal_commands_return_values() {
    let root = manifest_dir();
    let mut files = Vec::new();
    rust_files(&root.join("src"), &mut files);
    rust_files(&root.join("../../../crates/tars-core/src"), &mut files);
    let defs = type_definitions(&files);

    let command_sources: Vec<String> = {
        let mut cmd_files = Vec::new();
        rust_files(&root.join("src/commands"), &mut cmd_files);
        cmd_files
            .iter()
            .map(|f| strip_comments(&std::fs::read_to_string(f).unwrap()))
            .collect()
    };

    let commands = registered_commands();
    assert!(
        commands.len() > 100,
        "parsed too few commands: {}",
        commands.len()
    );
    let mut offenders = Vec::new();
    let mut checked = 0;
    for name in &commands {
        let Some(ret) = command_sources
            .iter()
            .find_map(|src| return_type(src, name))
        else {
            panic!("could not find the signature of command {name}");
        };
        checked += 1;
        let types = reachable(&ret, &defs);
        let carries_value = VALUE_TYPES.iter().any(|v| types.contains(*v));
        let is_reveal = REVEALS.contains(&name.as_str());
        if carries_value && !is_reveal {
            offenders.push(format!("{name} -> {ret}"));
        }
        if is_reveal && !carries_value {
            offenders.push(format!(
                "reveal {name} should return a SecretValue type, got {ret}"
            ));
        }
    }
    assert_eq!(checked, commands.len());
    assert!(
        offenders.is_empty(),
        "commands returning secret material: {offenders:#?}"
    );
}

#[test]
fn secret_module_responses_have_no_plain_value_fields() {
    let root = manifest_dir();
    let files: Vec<PathBuf> = SECRET_MODULES
        .iter()
        .map(|m| root.join("src/commands").join(m))
        .collect();
    let defs = type_definitions(&files);
    let mut offenders = Vec::new();
    for (name, (fields, file)) in &defs {
        let src = std::fs::read_to_string(file).unwrap();
        // Only structs that are serialized out.
        let serialized = src
            .find(&format!("struct {name} "))
            .or_else(|| src.find(&format!("struct {name}<")))
            .is_some_and(|i| {
                src[..i]
                    .rsplit("#[derive(")
                    .next()
                    .is_some_and(|d| d.contains("Serialize"))
            });
        if !serialized {
            continue;
        }
        for (field, ty) in fields {
            let plain = ty == "String" || ty == "Option<String>" || ty == "Vec<u8>";
            if plain && VALUE_FIELD_NAMES.contains(&field.as_str()) {
                offenders.push(format!("{name}.{field}: {ty}"));
            }
        }
    }
    assert!(
        offenders.is_empty(),
        "value-like plain fields in responses: {offenders:#?}"
    );
}
