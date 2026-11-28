//! Running the `op` CLI.

use super::item::{FullItem, ItemMeta, ItemSummary};
use super::secret::{SecretBytes, SecretValue};
use super::VAULT;
use serde::Serialize;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicBool, AtomicU8, Ordering};
use std::sync::{Arc, Mutex, PoisonError};
use std::thread;
use thiserror::Error;

/// Errors from `op`. Every message has been redacted.
///
/// The `op-missing:` and `op-locked:` prefixes are stable: the webview keys
/// its locked / not-installed states off them.
#[derive(Debug, Error, Clone, PartialEq, Eq)]
pub enum OpError {
    #[error("op-missing: the 1Password CLI (op) is not installed")]
    NotInstalled,
    #[error("op-locked: 1Password is locked or not connected ({0})")]
    Locked(String),
    #[error("1Password: {0}")]
    NotFound(String),
    #[error("1Password: {0}")]
    Failed(String),
}

/// What the header chip shows.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(tag = "state", rename_all = "snake_case")]
pub enum OpStatus {
    /// `op` answered a call since the app started.
    Unlocked,
    /// The last call failed because 1Password is locked or not connected.
    Locked { message: String },
    /// No call has run yet.
    Unknown,
    /// `op` is not installed.
    Missing,
}

const AUTH_UNKNOWN: u8 = 0;
const AUTH_OK: u8 = 1;
const AUTH_LOCKED: u8 = 2;

static AUTH_STATE: AtomicU8 = AtomicU8::new(AUTH_UNKNOWN);
static LAST_LOCKED: Mutex<String> = Mutex::new(String::new());
/// Held for every call until one succeeds, so a burst of first calls shows
/// one Touch ID prompt, not one per call.
static AUTH_GATE: Mutex<()> = Mutex::new(());

/// Replace each known secret (4+ chars) in `text` with `<redacted>`.
///
/// A multi-line secret is also redacted line by line, so an error that
/// quotes only part of it is still covered.
pub fn redact(text: &str, secrets: &[String]) -> String {
    let mut pieces: Vec<&str> = Vec::new();
    for s in secrets {
        pieces.push(s.as_str());
        if s.contains('\n') {
            pieces.extend(s.lines().map(str::trim));
        }
    }
    pieces.retain(|s| s.len() >= 4);
    pieces.sort_by_key(|s| std::cmp::Reverse(s.len()));
    pieces.dedup();
    let mut out = text.to_string();
    for s in pieces {
        out = out.replace(s, "<redacted>");
    }
    out
}

/// Tells `op` to use the 1Password app integration without first reading the
/// app's settings file. Under a GUI app like TARS, macOS denies that read
/// (the file is in 1Password's group container), `op` then concludes the app
/// isn't installed and fails with "No accounts configured".
pub const FORCE_APP_INTEGRATION: (&str, &str) = ("OP_BIOMETRIC_UNLOCK_ENABLED", "true");

/// A handle on the `op` binary.
#[derive(Debug, Clone)]
pub struct Op {
    bin: PathBuf,
    vault: String,
}

impl Op {
    /// Find `op` on PATH or in the usual install locations (GUI apps on
    /// macOS don't inherit the shell's PATH).
    pub fn locate() -> Result<Self, OpError> {
        find_binary()
            .map(Self::with_binary)
            .ok_or(OpError::NotInstalled)
    }

    pub fn with_binary(bin: PathBuf) -> Self {
        Self {
            bin,
            vault: VAULT.to_string(),
        }
    }

    pub fn vault(&self) -> &str {
        &self.vault
    }

    /// The same binary, pointed at another vault.
    pub fn in_vault(&self, vault: &str) -> Self {
        Self {
            bin: self.bin.clone(),
            vault: vault.to_string(),
        }
    }

    /// Status from the last call, without calling `op`.
    pub fn passive_status() -> OpStatus {
        if find_binary().is_none() {
            return OpStatus::Missing;
        }
        match AUTH_STATE.load(Ordering::SeqCst) {
            AUTH_OK => OpStatus::Unlocked,
            AUTH_LOCKED => OpStatus::Locked {
                message: LAST_LOCKED
                    .lock()
                    .unwrap_or_else(PoisonError::into_inner)
                    .clone(),
            },
            _ => OpStatus::Unknown,
        }
    }

    /// Make a call that needs authorization (asks for Touch ID when the
    /// session has none) and report the resulting status.
    pub fn connect(&self) -> OpStatus {
        match self.run(
            &["vault", "get", &self.vault, "--format", "json"],
            None,
            &[],
        ) {
            Ok(_) => OpStatus::Unlocked,
            Err(OpError::NotInstalled) => OpStatus::Missing,
            Err(OpError::Locked(message)) => OpStatus::Locked { message },
            Err(_) => Self::passive_status(),
        }
    }

    fn command(&self) -> Command {
        let mut cmd = Command::new(&self.bin);
        // Desktop integration only: never pick up a service-account or Connect
        // token from the environment TARS was started in.
        cmd.env_remove("OP_SERVICE_ACCOUNT_TOKEN")
            .env_remove("OP_CONNECT_TOKEN")
            .env_remove("OP_CONNECT_HOST")
            .env("OP_FORMAT", "json")
            .env(FORCE_APP_INTEGRATION.0, FORCE_APP_INTEGRATION.1);
        cmd
    }

    /// Run `op args...`, feeding `stdin` when given. `secrets` are redacted
    /// from any error message.
    fn run(
        &self,
        args: &[&str],
        stdin: Option<&[u8]>,
        secrets: &[String],
    ) -> Result<Vec<u8>, OpError> {
        let output = self.run_raw(args, stdin, secrets)?;
        if output.success {
            Ok(output.stdout)
        } else {
            Err(output.error)
        }
    }

    fn run_raw(
        &self,
        args: &[&str],
        stdin: Option<&[u8]>,
        secrets: &[String],
    ) -> Result<RawOutput, OpError> {
        gated(|| {
            let mut cmd = self.command();
            cmd.args(args)
                .stdin(if stdin.is_some() {
                    Stdio::piped()
                } else {
                    Stdio::null()
                })
                .stdout(Stdio::piped())
                .stderr(Stdio::piped());
            let mut child = cmd.spawn().map_err(|e| spawn_error(&e))?;
            let writer = stdin.map(|bytes| {
                let mut pipe = child.stdin.take().expect("stdin is piped");
                let bytes = bytes.to_vec();
                thread::spawn(move || {
                    let _ = pipe.write_all(&bytes);
                })
            });
            let output = child
                .wait_with_output()
                .map_err(|e| OpError::Failed(format!("op did not finish: {e}")))?;
            if let Some(w) = writer {
                let _ = w.join();
            }
            let stderr = String::from_utf8_lossy(&output.stderr).into_owned();
            Ok(RawOutput {
                success: output.status.success(),
                stdout: output.stdout,
                error: classify(&stderr, secrets),
                stderr,
            })
        })
    }

    // ── items ──────────────────────────────────────────────────────────

    /// `op item list` in the vault, optionally filtered by tags (any of) and
    /// categories.
    pub fn list_items(
        &self,
        tags: &[&str],
        categories: &[&str],
    ) -> Result<Vec<ItemSummary>, OpError> {
        let tags_arg = tags.join(",");
        let cats_arg = categories.join(",");
        let mut args = vec!["item", "list", "--vault", &self.vault, "--format", "json"];
        if !tags.is_empty() {
            args.extend(["--tags", tags_arg.as_str()]);
        }
        if !categories.is_empty() {
            args.extend(["--categories", cats_arg.as_str()]);
        }
        let out = self.run(&args, None, &[])?;
        if out.iter().all(u8::is_ascii_whitespace) {
            return Ok(Vec::new());
        }
        serde_json::from_slice(&out)
            .map_err(|e| OpError::Failed(format!("unexpected op item list output: {e}")))
    }

    /// One item's metadata. The values `op` prints are dropped while parsing.
    pub fn item_meta(&self, id: &str) -> Result<ItemMeta, OpError> {
        let out = self.run(
            &[
                "item",
                "get",
                id,
                "--vault",
                &self.vault,
                "--format",
                "json",
            ],
            None,
            &[],
        )?;
        parse_meta(&out)
    }

    /// Several items' metadata in one `op` call. Returns the items found and
    /// the ids `op` could not find.
    pub fn items_meta(&self, ids: &[String]) -> Result<(Vec<ItemMeta>, Vec<String>), OpError> {
        if ids.is_empty() {
            return Ok((Vec::new(), Vec::new()));
        }
        let input: Vec<serde_json::Value> = ids
            .iter()
            .map(|id| serde_json::json!({ "id": id }))
            .collect();
        let input = serde_json::to_vec(&input).unwrap_or_default();
        let out = self.run_raw(
            &[
                "item",
                "get",
                "-",
                "--vault",
                &self.vault,
                "--format",
                "json",
            ],
            Some(&input),
            &[],
        )?;
        let mut found = Vec::new();
        for meta in serde_json::Deserializer::from_slice(&out.stdout).into_iter::<ItemMeta>() {
            match meta {
                Ok(m) => found.push(m),
                Err(e) => {
                    return Err(OpError::Failed(format!(
                        "unexpected op item get output: {e}"
                    )))
                }
            }
        }
        if !out.success {
            // Tolerate only "isn't an item" errors; anything else (network,
            // permissions, rate limit) means the rest is unknown, not missing.
            let only_missing = out
                .stderr
                .lines()
                .map(str::trim)
                .filter(|l| !l.is_empty())
                .all(|l| l.contains("isn't an item"));
            if !only_missing {
                return Err(out.error);
            }
        }
        let missing = ids
            .iter()
            .filter(|id| !found.iter().any(|m| &m.id == *id))
            .cloned()
            .collect();
        Ok((found, missing))
    }

    /// The complete item, values included.
    pub fn item_full(&self, id: &str) -> Result<FullItem, OpError> {
        let out = self.run(
            &[
                "item",
                "get",
                id,
                "--vault",
                &self.vault,
                "--format",
                "json",
            ],
            None,
            &[],
        )?;
        serde_json::from_slice(&out)
            .map(FullItem::from_value)
            .map_err(|e| OpError::Failed(format!("unexpected op item get output: {e}")))
    }

    /// `op read` a secret reference.
    pub fn read(&self, reference: &str) -> Result<SecretValue, OpError> {
        if !reference.starts_with("op://") {
            return Err(OpError::Failed("not a secret reference".to_string()));
        }
        let out = self.run(&["read", "--no-newline", reference], None, &[])?;
        String::from_utf8(out)
            .map(SecretValue::new)
            .map_err(|_| OpError::Failed("value is not UTF-8".to_string()))
    }

    /// Create an item from its JSON on stdin.
    pub fn create_item(&self, item: &FullItem) -> Result<ItemMeta, OpError> {
        let out = self.run(
            &[
                "item",
                "create",
                "--vault",
                &self.vault,
                "--format",
                "json",
                "-",
            ],
            Some(&item.to_json_bytes()),
            &item.secret_strings(),
        )?;
        parse_meta(&out)
    }

    /// Replace an item with `item`. The JSON goes through a named pipe in a
    /// private temp dir: `op item edit` can't read a template from stdin, and
    /// a regular file would put the values on disk.
    pub fn edit_item(&self, id: &str, item: &FullItem) -> Result<ItemMeta, OpError> {
        let secrets = item.secret_strings();
        let dir = tempfile::Builder::new()
            .prefix("tars-op-")
            .tempdir()
            .map_err(|e| OpError::Failed(format!("could not create a temp dir: {e}")))?;
        restrict_dir(dir.path())?;
        let fifo = dir.path().join("item.json");
        make_fifo(&fifo)?;
        let template_arg = format!("--template={}", fifo.display());
        let payload = item.to_json_bytes();
        let out = gated(|| {
            let child = self
                .command()
                .args([
                    "item",
                    "edit",
                    id,
                    "--vault",
                    &self.vault,
                    "--format",
                    "json",
                ])
                .arg(&template_arg)
                .stdin(Stdio::null())
                .stdout(Stdio::piped())
                .stderr(Stdio::piped())
                .spawn()
                .map_err(|e| spawn_error(&e))?;
            let cancel = Arc::new(AtomicBool::new(false));
            let writer = {
                let fifo = fifo.clone();
                let cancel = Arc::clone(&cancel);
                thread::spawn(move || write_fifo(&fifo, &payload, &cancel))
            };
            let output = child.wait_with_output();
            cancel.store(true, Ordering::SeqCst);
            let _ = writer.join();
            let output = output.map_err(|e| OpError::Failed(format!("op did not finish: {e}")))?;
            let stderr = String::from_utf8_lossy(&output.stderr).into_owned();
            Ok(RawOutput {
                success: output.status.success(),
                stdout: output.stdout,
                error: classify(&stderr, &secrets),
                stderr,
            })
        })?;
        drop(dir);
        if !out.success {
            return Err(out.error);
        }
        parse_meta(&out.stdout)
    }

    /// Rename an item. A title is not secret, so it can go in argv.
    pub fn set_title(&self, id: &str, title: &str) -> Result<(), OpError> {
        let title_arg = format!("--title={title}");
        self.run(
            &[
                "item",
                "edit",
                id,
                "--vault",
                &self.vault,
                &title_arg,
                "--format",
                "json",
            ],
            None,
            &[],
        )
        .map(|_| ())
    }

    /// Move an item to the Archive (recoverable).
    pub fn archive_item(&self, id: &str) -> Result<(), OpError> {
        self.run(
            &["item", "delete", id, "--vault", &self.vault, "--archive"],
            None,
            &[],
        )
        .map(|_| ())
    }

    /// `op inject`: resolve `{{ op://... }}` references in `template`.
    pub fn inject(&self, template: &[u8]) -> Result<SecretBytes, OpError> {
        self.run(&["inject"], Some(template), &[])
            .map(SecretBytes::new)
    }

    /// Resolve an env template the way `opr` does (`op run --env-file`) and
    /// return the sha256 of each requested variable as the child process saw
    /// it (`None` when unset). The child is `env -0`; its output (the values)
    /// stays in memory and is dropped after hashing.
    pub fn template_hashes(
        &self,
        template: &Path,
        keys: &[String],
    ) -> Result<std::collections::BTreeMap<String, Option<String>>, OpError> {
        let env_file = format!("--env-file={}", template.display());
        let out = gated(|| {
            let mut cmd = self.command();
            // Inherited values for these keys would mask a broken template;
            // loader variables from the parent never reach the child.
            for k in keys {
                cmd.env_remove(k);
            }
            for (k, _) in std::env::vars_os() {
                let k = k.to_string_lossy();
                if k.starts_with("LD_") || k.starts_with("DYLD_") {
                    cmd.env_remove(k.as_ref());
                }
            }
            cmd.args(["run", &env_file, "--no-masking", "--", "/usr/bin/env", "-0"])
                .stdin(Stdio::null())
                .stdout(Stdio::piped())
                .stderr(Stdio::piped());
            let child = cmd.spawn().map_err(|e| spawn_error(&e))?;
            let output = child
                .wait_with_output()
                .map_err(|e| OpError::Failed(format!("op did not finish: {e}")))?;
            let stderr = String::from_utf8_lossy(&output.stderr).into_owned();
            Ok(RawOutput {
                success: output.status.success(),
                stdout: output.stdout,
                error: classify(&stderr, &[]),
                stderr,
            })
        })?;
        if !out.success {
            return Err(out.error);
        }
        let mut found = std::collections::BTreeMap::new();
        for entry in out.stdout.split(|b| *b == 0) {
            if let Some(eq) = entry.iter().position(|b| *b == b'=') {
                let key = String::from_utf8_lossy(&entry[..eq]);
                if keys.iter().any(|k| *k == key) {
                    found.insert(
                        key.into_owned(),
                        super::secret::sha256_hex(&entry[eq + 1..]),
                    );
                }
            }
        }
        Ok(keys.iter().map(|k| (k.clone(), found.remove(k))).collect())
    }

    // ── documents ──────────────────────────────────────────────────────

    pub fn document_get(&self, id: &str) -> Result<SecretBytes, OpError> {
        self.run(&["document", "get", id, "--vault", &self.vault], None, &[])
            .map(SecretBytes::new)
    }

    /// Create a Document from bytes on stdin. Returns its id.
    pub fn document_create(
        &self,
        title: &str,
        file_name: &str,
        tags: &[String],
        content: &SecretBytes,
    ) -> Result<String, OpError> {
        let tags_arg = tags.join(",");
        let mut args = vec![
            "document",
            "create",
            "-",
            "--vault",
            &self.vault,
            "--title",
            title,
            "--file-name",
            file_name,
            "--format",
            "json",
        ];
        if !tags.is_empty() {
            args.extend(["--tags", tags_arg.as_str()]);
        }
        let secrets = text_secrets(content);
        let out = self.run(&args, Some(content.expose()), &secrets)?;
        let v: serde_json::Value = serde_json::from_slice(&out)
            .map_err(|e| OpError::Failed(format!("unexpected op document create output: {e}")))?;
        v.get("uuid")
            .or_else(|| v.get("id"))
            .and_then(serde_json::Value::as_str)
            .map(str::to_string)
            .ok_or_else(|| OpError::Failed("op document create returned no id".to_string()))
    }

    /// Replace a Document's file with bytes on stdin.
    pub fn document_edit(&self, id: &str, content: &SecretBytes) -> Result<(), OpError> {
        let secrets = text_secrets(content);
        self.run(
            &["document", "edit", id, "-", "--vault", &self.vault],
            Some(content.expose()),
            &secrets,
        )
        .map(|_| ())
    }
}

struct RawOutput {
    success: bool,
    stdout: Vec<u8>,
    stderr: String,
    error: OpError,
}

fn gated(f: impl FnOnce() -> Result<RawOutput, OpError>) -> Result<RawOutput, OpError> {
    let _guard = if AUTH_STATE.load(Ordering::SeqCst) == AUTH_OK {
        None
    } else {
        Some(AUTH_GATE.lock().unwrap_or_else(PoisonError::into_inner))
    };
    let result = f();
    let error = match &result {
        Ok(out) => (!out.success).then_some(&out.error),
        Err(e) => Some(e),
    };
    match error {
        Some(OpError::Locked(message)) => {
            LAST_LOCKED
                .lock()
                .unwrap_or_else(PoisonError::into_inner)
                .clone_from(message);
            AUTH_STATE.store(AUTH_LOCKED, Ordering::SeqCst);
        }
        Some(OpError::NotInstalled) => {}
        _ => AUTH_STATE.store(AUTH_OK, Ordering::SeqCst),
    }
    result
}

fn spawn_error(e: &std::io::Error) -> OpError {
    if e.kind() == std::io::ErrorKind::NotFound {
        OpError::NotInstalled
    } else {
        OpError::Failed(format!("could not run op: {e}"))
    }
}

/// Turn op's stderr into an error: first meaningful line, timestamp prefix
/// removed, secrets redacted, bounded length.
fn classify(stderr: &str, secrets: &[String]) -> OpError {
    // Redact before picking a line: a multi-line secret only matches whole.
    let redacted = redact(stderr, secrets);
    let line = redacted
        .lines()
        .map(str::trim)
        .find(|l| !l.is_empty())
        .unwrap_or("op failed with no message");
    let mut message = strip_log_prefix(line).to_string();
    if message.chars().count() > 300 {
        message = message.chars().take(300).collect::<String>() + "…";
    }
    let lower = stderr.to_lowercase();
    const LOCKED: [&str; 9] = [
        "not signed in",
        "authorization prompt dismissed",
        "authorization timeout",
        "authorization denied",
        "connecting to desktop app",
        "cannot connect to 1password",
        "1password app is not running",
        "app is locked",
        "session expired",
    ];
    if LOCKED.iter().any(|p| lower.contains(p)) {
        OpError::Locked(message)
    } else if lower.contains("isn't an item")
        || lower.contains("isn't a vault")
        || lower.contains("not found")
        || lower.contains("could not find")
    {
        OpError::NotFound(message)
    } else {
        OpError::Failed(message)
    }
}

/// `[ERROR] 2026/11/27 21:36:01 message` -> `message`
fn strip_log_prefix(line: &str) -> &str {
    let rest = line
        .strip_prefix("[ERROR]")
        .or_else(|| line.strip_prefix("[WARN]"))
        .unwrap_or(line)
        .trim_start();
    let mut parts = rest.splitn(3, ' ');
    match (parts.next(), parts.next(), parts.next()) {
        (Some(date), Some(time), Some(msg))
            if date.len() == 10 && date.as_bytes()[4] == b'/' && time.contains(':') =>
        {
            msg
        }
        _ => rest,
    }
}

fn parse_meta(out: &[u8]) -> Result<ItemMeta, OpError> {
    serde_json::from_slice(out)
        .map_err(|e| OpError::Failed(format!("unexpected op item output: {e}")))
}

fn text_secrets(content: &SecretBytes) -> Vec<String> {
    // A document's lines (and their KEY=value values) are what an op error
    // could quote back.
    std::str::from_utf8(content.expose())
        .map(|text| {
            text.lines()
                .flat_map(|l| {
                    let l = l.trim();
                    let value = l.split_once('=').map(|(_, v)| v.trim().to_string());
                    std::iter::once(l.to_string()).chain(value)
                })
                .filter(|s| s.len() >= 4)
                .collect()
        })
        .unwrap_or_default()
}

fn find_binary() -> Option<PathBuf> {
    let name = if cfg!(windows) { "op.exe" } else { "op" };
    if let Some(paths) = std::env::var_os("PATH") {
        for dir in std::env::split_paths(&paths) {
            let candidate = dir.join(name);
            if candidate.is_file() {
                return Some(candidate);
            }
        }
    }
    let mut candidates = vec![
        PathBuf::from("/opt/homebrew/bin/op"),
        PathBuf::from("/usr/local/bin/op"),
        PathBuf::from("/usr/bin/op"),
    ];
    if let Some(home) = dirs::home_dir() {
        candidates.push(home.join(".local/bin/op"));
        candidates.push(home.join("bin/op"));
    }
    candidates.into_iter().find(|c| c.is_file())
}

#[cfg(unix)]
fn restrict_dir(path: &Path) -> Result<(), OpError> {
    use std::os::unix::fs::PermissionsExt;
    std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o700))
        .map_err(|e| OpError::Failed(format!("could not secure the temp dir: {e}")))
}

#[cfg(not(unix))]
fn restrict_dir(_path: &Path) -> Result<(), OpError> {
    Ok(())
}

#[cfg(unix)]
fn make_fifo(path: &Path) -> Result<(), OpError> {
    let status = Command::new("mkfifo")
        .arg("-m")
        .arg("600")
        .arg(path)
        .status()
        .map_err(|e| OpError::Failed(format!("could not run mkfifo: {e}")))?;
    if status.success() {
        Ok(())
    } else {
        Err(OpError::Failed("mkfifo failed".to_string()))
    }
}

#[cfg(not(unix))]
fn make_fifo(_path: &Path) -> Result<(), OpError> {
    Err(OpError::Failed(
        "editing 1Password items needs a named pipe, which this platform lacks".to_string(),
    ))
}

/// Write `payload` into the named pipe once `op` opens it. The pipe is opened
/// non-blocking so the writer never hangs: until `op` opens the read end the
/// open fails with ENXIO and is retried; a full pipe is retried too. Once
/// `cancel` is set (op exited) the writer gives up.
#[cfg(unix)]
fn write_fifo(fifo: &Path, payload: &[u8], cancel: &AtomicBool) -> std::io::Result<()> {
    use std::os::unix::fs::OpenOptionsExt;
    let pause = || thread::sleep(std::time::Duration::from_millis(5));
    let mut file = loop {
        match std::fs::OpenOptions::new()
            .write(true)
            .custom_flags(libc::O_NONBLOCK)
            .open(fifo)
        {
            Ok(f) => break f,
            Err(e) if e.raw_os_error() == Some(libc::ENXIO) => {
                if cancel.load(Ordering::SeqCst) {
                    return Err(e);
                }
                pause();
            }
            Err(e) => return Err(e),
        }
    };
    let mut written = 0;
    while written < payload.len() {
        match file.write(&payload[written..]) {
            Ok(n) => written += n,
            Err(e) if e.kind() == std::io::ErrorKind::WouldBlock => {
                if cancel.load(Ordering::SeqCst) {
                    return Err(e);
                }
                pause();
            }
            Err(e) => return Err(e),
        }
    }
    Ok(())
}

#[cfg(not(unix))]
fn write_fifo(_fifo: &Path, _payload: &[u8], _cancel: &AtomicBool) -> std::io::Result<()> {
    Err(std::io::Error::other("named pipes are unix-only"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn redact_replaces_longest_first() {
        let secrets = vec!["abcd".to_string(), "abcdefgh".to_string(), "xy".to_string()];
        assert_eq!(
            redact("value abcdefgh and abcd and xy", &secrets),
            "value <redacted> and <redacted> and xy"
        );
    }

    #[test]
    fn multiline_secret_is_redacted_even_when_split() {
        let pem = "-----BEGIN KEY-----\nMIIEabcdefgh\n-----END KEY-----".to_string();
        let e = classify(
            "[ERROR] 2026/11/27 21:36:01 bad value MIIEabcdefgh\n-----END KEY-----\n",
            &[pem],
        );
        assert_eq!(e, OpError::Failed("bad value <redacted>".to_string()));
    }

    #[test]
    fn classify_strips_prefix_and_redacts() {
        let e = classify(
            "[ERROR] 2026/11/27 21:36:01 \"sk-secret-1\" isn't an item in the \"Dev\" vault\n",
            &["sk-secret-1".to_string()],
        );
        assert_eq!(
            e,
            OpError::NotFound("\"<redacted>\" isn't an item in the \"Dev\" vault".to_string())
        );
        assert!(matches!(
            classify("[ERROR] 2026/11/27 21:43:04 account is not signed in", &[]),
            OpError::Locked(_)
        ));
        assert!(OpError::Locked("x".into())
            .to_string()
            .starts_with("op-locked:"));
        assert!(OpError::NotInstalled.to_string().starts_with("op-missing:"));
    }

    #[test]
    fn text_secrets_covers_env_values() {
        let s = text_secrets(&SecretBytes::new(b"API_KEY=sk-abcdef\n# c\n".to_vec()));
        assert!(s.contains(&"sk-abcdef".to_string()));
    }

    /// A fake `op` that records what it was given, to check the plumbing
    /// (stdin, the named pipe) without 1Password.
    #[cfg(unix)]
    fn fake_op(dir: &Path, body: &str) -> Op {
        use std::os::unix::fs::PermissionsExt;
        let bin = dir.join("op");
        std::fs::write(&bin, format!("#!/bin/sh\n{body}\n")).unwrap();
        std::fs::set_permissions(&bin, std::fs::Permissions::from_mode(0o755)).unwrap();
        Op::with_binary(bin)
    }

    #[cfg(unix)]
    #[test]
    fn edit_item_sends_json_through_a_named_pipe() {
        let dir = tempfile::tempdir().unwrap();
        let seen = dir.path().join("seen.json");
        let script = format!(
            r#"for a in "$@"; do case "$a" in --template=*) t="${{a#--template=}}";; esac; done
[ -p "$t" ] || {{ echo "[ERROR] 2026/01/01 00:00:00 template is not a pipe" >&2; exit 1; }}
cat "$t" > "{seen}"
printf '{{"id":"abc","title":"t","fields":[{{"id":"credential","type":"CONCEALED","label":"credential","value":"new-secret"}}]}}'"#,
            seen = seen.display()
        );
        let op = fake_op(dir.path(), &script);
        let mut item = FullItem::new("t", "API_CREDENTIAL", &[]);
        item.push_field(
            "credential",
            "credential",
            "CONCEALED",
            None,
            &SecretValue::new("new-secret"),
        );
        let meta = op.edit_item("abc", &item).unwrap();
        assert_eq!(meta.id, "abc");
        let written = std::fs::read_to_string(&seen).unwrap();
        assert!(written.contains("new-secret"));
        assert!(!serde_json::to_string(&meta).unwrap().contains("new-secret"));
    }

    #[cfg(unix)]
    #[test]
    fn edit_item_does_not_hang_when_op_never_opens_the_pipe() {
        let dir = tempfile::tempdir().unwrap();
        let op = fake_op(
            dir.path(),
            r#"echo "[ERROR] 2026/01/01 00:00:00 bad value big-secret-value" >&2; exit 1"#,
        );
        let mut item = FullItem::new("t", "API_CREDENTIAL", &[]);
        item.push_field(
            "credential",
            "credential",
            "CONCEALED",
            None,
            &SecretValue::new("big-secret-value"),
        );
        let err = op.edit_item("abc", &item).unwrap_err();
        assert_eq!(err, OpError::Failed("bad value <redacted>".to_string()));
    }

    #[cfg(unix)]
    #[test]
    fn op_runs_with_app_integration_forced() {
        let dir = tempfile::tempdir().unwrap();
        let op = fake_op(
            dir.path(),
            r#"printf '[{"id":"%s","title":"t"}]' "$OP_BIOMETRIC_UNLOCK_ENABLED""#,
        );
        assert_eq!(op.list_items(&[], &[]).unwrap()[0].id, "true");
    }

    #[cfg(unix)]
    #[test]
    fn items_meta_reports_missing_ids() {
        let dir = tempfile::tempdir().unwrap();
        let op = fake_op(
            dir.path(),
            r#"cat >/dev/null
printf '{"id":"a1","title":"A","fields":[{"id":"credential","type":"CONCEALED","label":"credential","value":"v"}]}\n{"id":"b2","title":"B"}\n'
echo '[ERROR] 2026/01/01 00:00:00 unable to process element 3: "zz" isn'"'"'t an item in the "Dev" vault.' >&2
exit 1"#,
        );
        let (found, missing) = op
            .items_meta(&["a1".to_string(), "b2".to_string(), "zz".to_string()])
            .unwrap();
        assert_eq!(found.len(), 2);
        assert_eq!(missing, vec!["zz".to_string()]);
    }

    #[cfg(unix)]
    #[test]
    fn items_meta_propagates_other_failures() {
        let dir = tempfile::tempdir().unwrap();
        let op = fake_op(
            dir.path(),
            r#"cat >/dev/null
printf '{"id":"a1","title":"A"}\n'
echo '[ERROR] 2026/01/01 00:00:00 network error: connection reset' >&2
exit 1"#,
        );
        assert!(op
            .items_meta(&["a1".to_string(), "b2".to_string()])
            .is_err());
    }

    #[cfg(unix)]
    #[test]
    fn create_item_feeds_stdin() {
        let dir = tempfile::tempdir().unwrap();
        let seen = dir.path().join("stdin.json");
        let op = fake_op(
            dir.path(),
            &format!(
                r#"cat > "{}"; printf '{{"id":"new1","title":"Anthropic · work"}}'"#,
                seen.display()
            ),
        );
        let mut item = FullItem::new("Anthropic · work", "API_CREDENTIAL", &["env2op".into()]);
        item.push_field(
            "credential",
            "credential",
            "CONCEALED",
            None,
            &SecretValue::new("sk-ant-x"),
        );
        let meta = op.create_item(&item).unwrap();
        assert_eq!(meta.id, "new1");
        assert!(std::fs::read_to_string(&seen).unwrap().contains("sk-ant-x"));
    }

    /// Against the real vault: create a throwaway item, edit it through the
    /// named pipe, read the value back, delete it. Run with
    /// `cargo test -p tars-core -- --ignored real_op`.
    #[test]
    #[ignore = "needs 1Password"]
    fn real_op_round_trip() {
        let op = Op::locate().unwrap();
        let stamp = chrono::Utc::now().timestamp_micros();
        let first = SecretValue::new(format!("tars-selftest-a-{stamp}"));
        let second = SecretValue::new(format!("tars-selftest-b-{stamp}"));
        let mut item = FullItem::new(
            &format!("tars-op-selftest {stamp}"),
            "API_CREDENTIAL",
            &["tars-selftest".to_string()],
        );
        item.push_field("credential", "credential", "CONCEALED", None, &first);
        item.ensure_section("tars", "tars");
        item.push_field(
            "tars__self_test",
            "Self Test",
            "CONCEALED",
            Some(("tars", "tars")),
            &first,
        );
        let created = op.create_item(&item).unwrap();
        let reference = format!("op://{}/{}/credential", op.vault(), created.id);
        let result = (|| {
            assert_eq!(op.read(&reference)?.sha256_hex(), first.sha256_hex());
            // A section field resolves by its id as well as its label.
            let by_id = format!("op://{}/{}/tars/tars__self_test", op.vault(), created.id);
            assert_eq!(op.read(&by_id)?.sha256_hex(), first.sha256_hex());
            let mut full = op.item_full(&created.id)?;
            assert!(full.set_field_value("credential", &second));
            full.set_notes("edited through a named pipe");
            let edited = op.edit_item(&created.id, &full)?;
            assert_eq!(edited.id, created.id);
            assert_eq!(op.read(&reference)?.sha256_hex(), second.sha256_hex());
            let (found, missing) =
                op.items_meta(&[created.id.clone(), "zzzzzzzzzzzzzzzzzzzzzzzzzz".into()])?;
            assert_eq!(found.len(), 1);
            assert_eq!(missing.len(), 1);
            Ok::<_, OpError>(())
        })();
        let _ = op.run(
            &["item", "delete", &created.id, "--vault", op.vault()],
            None,
            &[],
        );
        result.unwrap();
    }
}
