//! A strict dotenv reader, ported from `env2op`.
//!
//! Accepts `KEY=value`, `export KEY=value`, `'single quoted'`, `"double
//! quoted"` (also across lines, as PEM keys are) and ` # comments` after a
//! value. Refuses anything tools disagree on: `$`, backslashes, backticks,
//! quotes inside values, `#` without a space before it, duplicate keys.
//! Errors name line numbers and keys, never values.

use super::secret::{sha256_hex, SecretValue};
use std::collections::{BTreeMap, BTreeSet};
use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

/// `(key, value)` in file order.
pub type Pairs = Vec<(String, SecretValue)>;

/// The result of reading one file.
#[derive(Debug, Default)]
pub struct EnvFile {
    pub pairs: Pairs,
    pub errors: Vec<String>,
    /// Whether the npm `dotenv` cross-check ran (needs `node`).
    pub cross_checked: bool,
}

fn why(value: &str) -> Option<&'static str> {
    const RULES: [(char, &str); 6] = [
        ('$', "contains $ (interpolation differs between tools)"),
        ('\\', "contains a backslash (escapes differ)"),
        ('`', "contains a backtick"),
        ('"', "contains a double quote"),
        ('\'', "contains a single quote"),
        (
            '#',
            "contains # with no space before it (some tools cut the value there)",
        ),
    ];
    RULES
        .iter()
        .find(|(ch, _)| value.contains(*ch))
        .map(|(_, w)| *w)
}

/// `KEY` and the trimmed text after `=`, for a `[export ]KEY = value` line.
fn split_line(line: &str) -> Option<(&str, &str)> {
    let mut rest = line.trim_start();
    if let Some(after) = rest.strip_prefix("export") {
        if after.starts_with(char::is_whitespace) {
            rest = after.trim_start();
        }
    }
    let key_len = rest
        .char_indices()
        .take_while(|(i, c)| {
            if *i == 0 {
                c.is_ascii_alphabetic() || *c == '_'
            } else {
                c.is_ascii_alphanumeric() || *c == '_'
            }
        })
        .count();
    if key_len == 0 {
        return None;
    }
    let (key, after_key) = rest.split_at(key_len);
    let value = after_key.trim_start().strip_prefix('=')?;
    Some((key, value.trim()))
}

/// `true` when `rest` is empty or a ` # comment` (whitespace required).
fn is_trailing_comment(rest: &str) -> bool {
    rest.is_empty() || (rest.starts_with(char::is_whitespace) && rest.trim_start().starts_with('#'))
}

/// `'...'` or `"..."` on one line, with only a comment after it.
fn quoted(value: &str, quote: char) -> Option<&str> {
    let inner = value.strip_prefix(quote)?;
    let end = inner.find(quote)?;
    is_trailing_comment(&inner[end + 1..]).then_some(&inner[..end])
}

/// Cut an unquoted value at the first whitespace-then-`#`.
fn strip_inline_comment(value: &str) -> &str {
    // The first whitespace-then-'#' pair; trimming then drops the rest of
    // the whitespace run, as env2op's lazy `^(.*?)\s+#` does.
    let chars: Vec<(usize, char)> = value.char_indices().collect();
    for w in chars.windows(2) {
        if w[0].1.is_whitespace() && w[1].1 == '#' {
            return value[..w[0].0].trim_end();
        }
    }
    value
}

/// Parse dotenv text. Returns the pairs and one error per refused line.
pub fn parse(text: &str) -> (Pairs, Vec<String>) {
    let lines: Vec<&str> = text
        .split('\n')
        .map(|l| l.strip_suffix('\r').unwrap_or(l))
        .collect();
    let mut out: Pairs = Vec::new();
    let mut seen = BTreeSet::new();
    let mut errors = Vec::new();
    let mut i = 0;
    while i < lines.len() {
        let n = i + 1;
        let line = lines[i];
        i += 1;
        if line.trim().is_empty() || line.trim_start().starts_with('#') {
            continue;
        }
        let Some((key, raw)) = split_line(line) else {
            errors.push(format!("line {n}: not KEY=value"));
            continue;
        };
        let value: String = if raw.starts_with('\'') {
            if let Some(v) = quoted(raw, '\'') {
                v.to_string()
            } else {
                errors.push(format!(
                    "line {n} ({key}): single quote not closed on the line, or text after it"
                ));
                continue;
            }
        } else if let Some(open) = raw.strip_prefix('"') {
            let v = if let Some(v) = quoted(raw, '"') {
                v.to_string()
            } else if !open.contains('"') {
                // Multi-line: runs until a line that ends with the closing quote.
                let mut body = vec![open.to_string()];
                while i < lines.len() && !lines[i].trim_end().ends_with('"') {
                    body.push(lines[i].to_string());
                    i += 1;
                }
                if i >= lines.len() {
                    errors.push(format!("line {n} ({key}): double quote never closed"));
                    continue;
                }
                let last = lines[i].trim_end();
                i += 1;
                body.push(last[..last.len() - 1].to_string());
                body.join("\n")
            } else {
                errors.push(format!(
                    "line {n} ({key}): text after the closing double quote"
                ));
                continue;
            };
            if let Some(w) = why(&v.replace('\'', "")) {
                errors.push(format!("line {n} ({key}): double-quoted value {w}"));
                continue;
            }
            v
        } else {
            let v = strip_inline_comment(raw);
            if let Some(w) = why(v) {
                errors.push(format!("line {n} ({key}): unquoted value {w}"));
                continue;
            }
            v.to_string()
        };
        if !seen.insert(key.to_string()) {
            errors.push(format!("line {n} ({key}): duplicate key"));
            continue;
        }
        out.push((key.to_string(), SecretValue::new(value)));
    }
    (out, errors)
}

/// Hashes every value as npm `dotenv` (or Node's `util.parseEnv`) parses it.
const NODE_HASH: &str = r"
const fs=require('fs'),c=require('crypto');let p;
try{p=require(process.argv[1]).parse}catch(e){p=require('node:util').parseEnv}
const o=p(fs.readFileSync(0,'utf8'));const r={};
for(const k of Object.keys(o))r[k]=c.createHash('sha256').update(o[k]).digest('hex');
process.stdout.write(JSON.stringify(r));
";

fn find_node() -> Option<PathBuf> {
    let mut dirs: Vec<PathBuf> = std::env::var_os("PATH")
        .map(|p| std::env::split_paths(&p).collect())
        .unwrap_or_default();
    dirs.extend(["/opt/homebrew/bin", "/usr/local/bin", "/usr/bin"].map(PathBuf::from));
    dirs.into_iter()
        .map(|d| d.join("node"))
        .find(|p| p.is_file())
}

fn dotenv_module() -> PathBuf {
    std::env::var_os("ENV2OP_DOTENV_JS").map_or_else(
        || {
            dirs::home_dir()
                .unwrap_or_default()
                .join("Development/lensing/node_modules/dotenv")
        },
        PathBuf::from,
    )
}

/// Compare our parse with npm dotenv's, by hash. `None` when `node` is not
/// installed (the check is skipped); otherwise the keys that differ.
fn cross_check(text: &str, pairs: &Pairs) -> Option<Vec<String>> {
    let node = find_node()?;
    let run = || -> Result<BTreeMap<String, String>, ()> {
        let mut child = Command::new(node)
            .args(["-e", NODE_HASH])
            .arg(dotenv_module())
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .spawn()
            .map_err(|_| ())?;
        let mut stdin = child.stdin.take().ok_or(())?;
        let input = text.to_string();
        let writer = std::thread::spawn(move || {
            let _ = stdin.write_all(input.as_bytes());
        });
        let out = child.wait_with_output().map_err(|_| ())?;
        let _ = writer.join();
        if !out.status.success() {
            return Err(());
        }
        serde_json::from_slice(&out.stdout).map_err(|_| ())
    };
    let Ok(theirs) = run() else {
        return Some(vec!["node dotenv cross-check failed to run".to_string()]);
    };
    let mine: BTreeMap<String, String> = pairs
        .iter()
        .map(|(k, v)| (k.clone(), v.sha256_hex()))
        .collect();
    let mut bad: Vec<String> = mine
        .keys()
        .filter(|k| !theirs.contains_key(*k))
        .chain(theirs.keys().filter(|k| !mine.contains_key(*k)))
        .cloned()
        .collect();
    bad.sort();
    bad.extend(
        mine.iter()
            .filter(|(k, h)| theirs.get(*k).is_some_and(|t| t != *h))
            .map(|(k, _)| k.clone()),
    );
    Some(if bad.is_empty() {
        Vec::new()
    } else {
        vec![format!(
            "npm dotenv parses these keys differently: {}",
            bad.join(", ")
        )]
    })
}

/// Read and check one env file: strict parse, then the npm cross-check.
pub fn read_env(path: &Path) -> EnvFile {
    let bytes = match std::fs::read(path) {
        Ok(b) => b,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
            return EnvFile {
                errors: vec!["file not found".to_string()],
                ..EnvFile::default()
            }
        }
        Err(e) => {
            return EnvFile {
                errors: vec![format!("could not read: {}", e.kind())],
                ..EnvFile::default()
            }
        }
    };
    let Ok(text) = String::from_utf8(bytes) else {
        return EnvFile {
            errors: vec!["not UTF-8".to_string()],
            ..EnvFile::default()
        };
    };
    let (pairs, mut errors) = parse(&text);
    let mut cross_checked = false;
    if errors.is_empty() {
        if let Some(e) = cross_check(&text, &pairs) {
            cross_checked = true;
            errors = e;
        }
    }
    EnvFile {
        pairs,
        errors,
        cross_checked,
    }
}

/// sha256 of each value, for comparing without holding values.
pub fn hashes(pairs: &Pairs) -> BTreeMap<String, String> {
    pairs
        .iter()
        .map(|(k, v)| (k.clone(), sha256_hex(v.expose().as_bytes())))
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ok(text: &str) -> Vec<(String, String)> {
        let (pairs, errors) = parse(text);
        assert!(errors.is_empty(), "{errors:?}");
        pairs
            .into_iter()
            .map(|(k, v)| (k, v.expose().to_string()))
            .collect()
    }

    fn err(text: &str) -> String {
        let (_, errors) = parse(text);
        assert_eq!(errors.len(), 1, "{errors:?}");
        errors[0].clone()
    }

    #[test]
    fn accepts_the_common_forms() {
        let got = ok(
            "# c\n\nA=1\nexport B = two \nC='x y' # note\nD=\"q\"\nE=plain # trailing\nexportF=3\n",
        );
        assert_eq!(
            got,
            vec![
                ("A".into(), "1".into()),
                ("B".into(), "two".into()),
                ("C".into(), "x y".into()),
                ("D".into(), "q".into()),
                ("E".into(), "plain".into()),
                ("exportF".into(), "3".into()),
            ]
        );
    }

    #[test]
    fn multiline_double_quoted_values() {
        let got = ok("KEY=\"-----BEGIN\nabc\n-----END\"\nNEXT=1\r\n");
        assert_eq!(got[0].1, "-----BEGIN\nabc\n-----END");
        assert_eq!(got[1], ("NEXT".into(), "1".into()));
    }

    #[test]
    fn refuses_what_tools_disagree_on() {
        assert!(err("A=$HOME\n").contains("contains $"));
        assert!(err("A=a#b\n").contains("# with no space"));
        assert!(err("A='open\n").contains("single quote not closed"));
        assert!(err("A=\"x\" y\n").contains("text after the closing double quote"));
        assert!(err("A=\"never\n").contains("never closed"));
        assert!(err("A=1\nA=2\n").contains("duplicate key"));
        assert!(err("NOT A LINE\n").contains("not KEY=value"));
        assert!(err("A=\"it's\\n\"\n").contains("backslash"));
    }

    #[test]
    fn errors_never_contain_values() {
        let (_, errors) = parse("TOKEN=sk-live-$abc\n");
        assert!(!errors[0].contains("sk-live"));
        assert!(errors[0].contains("TOKEN"));
    }

    #[test]
    fn inline_comment_needs_whitespace() {
        assert_eq!(strip_inline_comment("v  # c"), "v");
        assert_eq!(strip_inline_comment("v\t#c"), "v");
        assert_eq!(strip_inline_comment("v#c"), "v#c");
    }
}
