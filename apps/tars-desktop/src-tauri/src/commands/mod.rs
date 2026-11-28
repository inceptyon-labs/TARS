//! Tauri command modules
//!
//! All IPC commands exposed to the frontend.

pub mod agents;
pub mod api_keys;
pub mod app_data_backup;
pub mod apply;
pub mod beacons;
pub mod commands;
pub mod config;
pub mod developer;
pub mod diagrams;
pub mod hooks;
pub mod metadata;
pub mod onepassword;
pub mod plugins;
pub mod pricing;
pub mod profiles;
pub mod project_env;
pub mod projects;
pub mod prompts;
#[cfg(test)]
mod response_audit;
pub mod runtimes;
pub mod scanner;
pub mod secrets_migration;
pub mod settings;
pub mod skills;
pub mod skills_install;
pub mod skills_manager;
pub mod stats;
pub mod updates;
pub mod uranus;
pub mod utils;

// Re-export all commands for easy registration
pub use agents::*;
pub use api_keys::*;
pub use app_data_backup::*;
pub use apply::*;
pub use beacons::*;
pub use commands::*;
pub use config::*;
pub use developer::*;
pub use diagrams::*;
pub use hooks::*;
pub use metadata::*;
pub use onepassword::*;
pub use plugins::*;
pub use pricing::*;
pub use profiles::*;
pub use project_env::*;
pub use projects::*;
pub use prompts::*;
pub use runtimes::*;
pub use scanner::*;
pub use secrets_migration::*;
pub use settings::*;
pub use skills::*;
pub use skills_install::*;
pub use skills_manager::*;
pub use stats::*;
pub use updates::*;
pub use uranus::*;
pub use utils::*;
