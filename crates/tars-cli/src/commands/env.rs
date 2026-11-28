//! `tars env`: move dotenv files into 1Password without printing any value.
//! The successor to `env2op`; same layout, manifest and templates.

use clap::Subcommand;
use std::path::{Path, PathBuf};
use tars_core::onepassword::dotenv;
use tars_core::onepassword::import::{self, ApplyOptions, EnvEntry, Paths, UranusImportOptions};
use tars_core::onepassword::manifest::Manifest;
use tars_core::onepassword::{Op, VAULT};

#[derive(Subcommand)]
pub enum EnvCommands {
    /// Strict parse plus npm dotenv cross-check; prints key names only
    Check { file: PathBuf },
    /// Show the items an import would create (names only)
    Plan {
        /// Env files, or batch files listing env files relative to ~/Development
        #[arg(required = true)]
        inputs: Vec<PathBuf>,
        /// Put `*PRIVATE_KEY` values in this vault instead of the project item
        #[arg(long)]
        wallet_vault: Option<String>,
    },
    /// Create the items, write <name>.op templates and verify each one
    Import {
        #[arg(required = true)]
        inputs: Vec<PathBuf>,
        /// Move the originals to ~/.secrets-quarantine after verifying
        #[arg(long)]
        quarantine: bool,
        /// Vault for project items
        #[arg(long, default_value = VAULT)]
        vault: String,
        /// Overwrite existing templates
        #[arg(long)]
        force: bool,
        /// Import the files that parse and skip the rest
        #[arg(long)]
        skip_refused: bool,
        #[arg(long)]
        wallet_vault: Option<String>,
    },
    /// Resolve a template through `op run` and compare it with an env file, per key
    Verify { file: PathBuf, template: PathBuf },
    /// Move a file to ~/.secrets-quarantine (dir 700, file 600)
    Quarantine { file: PathBuf },
    /// Store Uranus <name>-src/.env as a 1Password document, byte-for-byte,
    /// with shared provider keys swapped for references
    UranusImport {
        #[arg(required = true)]
        names: Vec<String>,
        #[arg(long)]
        force: bool,
    },
}

fn entries(inputs: &[PathBuf], dev_root: &Path) -> Result<Vec<EnvEntry>, String> {
    let mut out = Vec::new();
    for input in inputs {
        let name = input
            .file_name()
            .map(|n| n.to_string_lossy().into_owned())
            .unwrap_or_default();
        if import::is_env_file_name(&name) {
            out.push(import::entry_for_file(input, dev_root, false)?);
        } else {
            out.extend(import::read_batch(input, dev_root)?);
        }
    }
    Ok(out)
}

fn print_plan(summary: &import::PlanSummary, wallet_vault: Option<&str>) {
    let new = summary.providers.iter().filter(|p| !p.existing).count();
    println!(
        "PROVIDER ITEMS ({new} new, {} already in the vault)",
        summary.providers.len() - new
    );
    for p in &summary.providers {
        let mark = if p.existing { '=' } else { '+' };
        let title = if p.vault == VAULT {
            p.title.clone()
        } else {
            format!("{} [{}]", p.title, p.vault)
        };
        println!("  {mark} {title:<36} {}", p.uses.join(", "));
    }
    println!("\nPROJECT ITEMS ({})", summary.projects.len());
    for pr in &summary.projects {
        let mark = if pr.existing { '=' } else { '+' };
        let secs: Vec<String> = pr
            .sections
            .iter()
            .map(|s| format!("{} ({})", s.label, s.fields))
            .collect();
        println!("  {mark} {:<22} {}", pr.repo, secs.join("; "));
    }
    if !summary.private_keys.is_empty() {
        let note = wallet_vault.map_or_else(
            || "kept in project items; --wallet-vault <vault> moves wallet keys".to_string(),
            |v| format!("wallet keys go to vault {v}"),
        );
        println!(
            "\nPRIVATE KEYS ({note}):\n  {}",
            summary.private_keys.join("\n  ")
        );
    }
    if !summary.unmapped_api_keys.is_empty() {
        println!(
            "\nUNMAPPED *_API_KEY (kept in the project item):\n  {}",
            summary.unmapped_api_keys.join("\n  ")
        );
    }
    if !summary.keep.is_empty() {
        println!(
            "\nIMPORTED BUT NOT QUARANTINED:\n  {}",
            summary.keep.join("\n  ")
        );
    }
    if !summary.not_cross_checked.is_empty() {
        println!(
            "\nNOT CROSS-CHECKED WITH NPM DOTENV (node not found):\n  {}",
            summary.not_cross_checked.join("\n  ")
        );
    }
    if !summary.refused.is_empty() {
        println!("\nREFUSED (migrate by hand):");
        for r in &summary.refused {
            println!("  {}\n    {}", r.file, r.errors.join("\n    "));
        }
    }
    println!(
        "\n{} files ok, {} refused",
        summary.files_ok,
        summary.refused.len()
    );
}

pub fn execute(action: EnvCommands) -> Result<(), String> {
    let paths = Paths::from_env();
    match action {
        EnvCommands::Check { file } => {
            let read = dotenv::read_env(&file);
            if !read.errors.is_empty() {
                return Err(format!(
                    "{}: refused\n  {}",
                    file.display(),
                    read.errors.join("\n  ")
                ));
            }
            let keys: Vec<&str> = read.pairs.iter().map(|(k, _)| k.as_str()).collect();
            let note = if read.cross_checked {
                ""
            } else {
                " (not cross-checked: node not found)"
            };
            println!(
                "ok {}: {} keys: {}{note}",
                file.display(),
                keys.len(),
                keys.join(" ")
            );
            Ok(())
        }
        EnvCommands::Plan {
            inputs,
            wallet_vault,
        } => {
            let plan = import::build_plan(
                entries(&inputs, &paths.dev_root)?,
                &Manifest::load_default()?,
                wallet_vault.as_deref(),
            );
            print_plan(&plan.summary(), wallet_vault.as_deref());
            Ok(())
        }
        EnvCommands::Import {
            inputs,
            quarantine,
            vault,
            force,
            skip_refused,
            wallet_vault,
        } => {
            let plan = import::build_plan(
                entries(&inputs, &paths.dev_root)?,
                &Manifest::load_default()?,
                wallet_vault.as_deref(),
            );
            let op = Op::locate().map_err(|e| e.to_string())?;
            let opts = ApplyOptions {
                vault,
                quarantine,
                force,
                skip_refused,
                paths,
            };
            import::apply(&op, plan, &opts, &mut |line| println!("{line}")).map(|_| ())
        }
        EnvCommands::Verify { file, template } => {
            let op = Op::locate().map_err(|e| e.to_string())?;
            let n = import::verify_file(&op, &file, &template)?;
            println!(
                "verified {n:>2} keys  {} -> {}",
                file.display(),
                template.display()
            );
            Ok(())
        }
        EnvCommands::Quarantine { file } => {
            println!("{}", import::quarantine(&file, &paths)?);
            Ok(())
        }
        EnvCommands::UranusImport { names, force } => {
            let op = Op::locate().map_err(|e| e.to_string())?;
            import::uranus_import(
                &op,
                &names,
                &UranusImportOptions::from_env(force),
                &mut |line| println!("{line}"),
            )
        }
    }
}
