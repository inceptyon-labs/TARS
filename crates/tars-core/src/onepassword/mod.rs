//! 1Password access through the `op` CLI.
//!
//! TARS keeps no secret material of its own. Provider keys, project secrets
//! and developer credentials live in 1Password (vault `Dev`, in the layout
//! `env2op` created), and every read is live. `op` talks to the 1Password app
//! (desktop integration), so the first call in a session asks for Touch ID and
//! TARS holds no token.
//!
//! What this module guarantees:
//! - values only travel as [`SecretValue`] / [`SecretBytes`] / [`FullItem`],
//!   whose `Debug` is redacted;
//! - item metadata types ([`ItemMeta`], [`FieldMeta`]) have no `value`
//!   field, so `op item get` output parsed into them drops every value;
//! - values reach `op` on stdin or through a named pipe, never in argv or a
//!   regular file;
//! - every `op` error passes through [`redact`] before it leaves.

pub mod cli;
pub mod dotenv;
pub mod import;
pub mod item;
pub mod manifest;
pub mod secret;
pub mod template;

pub use cli::{redact, Op, OpError, OpStatus};
pub use item::{FieldMeta, FullItem, ItemMeta, ItemSummary, SectionMeta};
pub use secret::{SecretBytes, SecretValue};

/// The vault env2op writes to and TARS reads from.
pub const VAULT: &str = "Dev";

/// Separator env2op puts between a provider and a label in item titles
/// ("Anthropic · main").
pub const TITLE_SEPARATOR: &str = " · ";

/// env2op's slug: lowercase, runs of anything but `[a-z0-9]` become `_`.
pub fn slug(s: &str) -> String {
    let mut out = String::new();
    let mut pending = false;
    for ch in s.to_lowercase().chars() {
        if ch.is_ascii_alphanumeric() {
            if pending && !out.is_empty() {
                out.push('_');
            }
            pending = false;
            out.push(ch);
        } else {
            pending = true;
        }
    }
    if out.is_empty() {
        "env".to_string()
    } else {
        out
    }
}

#[cfg(test)]
mod tests {
    use super::slug;

    #[test]
    fn slug_matches_env2op() {
        assert_eq!(slug("Google Gemini"), "google_gemini");
        assert_eq!(slug("apps/api/.dev.vars"), "apps_api_dev_vars");
        assert_eq!(slug("Together AI"), "together_ai");
        assert_eq!(slug("--"), "env");
        assert_eq!(slug("Stripe Secret Key!"), "stripe_secret_key");
    }
}
