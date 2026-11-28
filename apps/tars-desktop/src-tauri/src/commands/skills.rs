//! Skill management Tauri commands
//!
//! Commands for viewing and editing skills.

use chrono::Utc;
use serde::{Deserialize, Serialize};
use std::fs;
use std::path::{Path, PathBuf};
use tars_core::profile::{regenerate_profile_plugin, sync_profile_marketplace, ToolRef, ToolType};
use tars_core::storage::profiles::ProfileStore;
use tars_core::util::validate_name;
use tauri::State;
use uuid::Uuid;

use crate::state::AppState;

/// Skill information for frontend display
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SkillInfo {
    pub name: String,
    pub path: String,
    pub content: String,
    pub description: Option<String>,
    pub scope: String, // "user", "project", or "profile"
    pub supporting_files: Vec<SupportingFile>,
}

/// A supporting file in a skill directory
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SupportingFile {
    /// File name (e.g., "reference.md")
    pub name: String,
    /// Full path to the file
    pub path: String,
    /// File type: "markdown", "script", "other"
    pub file_type: String,
    /// Whether this file is referenced in SKILL.md
    pub is_referenced: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CodexSkillBridge {
    pub source_path: String,
    pub skill_name: String,
    pub codex_dir_name: String,
    pub updated_at: String,
}

fn codex_skill_bridges_dir(home: &Path) -> PathBuf {
    home.join(".agents")
        .join("skills")
        .join(".tars-skill-bridges")
}

fn codex_skill_bridges_index_path(home: &Path) -> PathBuf {
    codex_skill_bridges_dir(home).join("bridges.json")
}

fn codex_skill_bridge_target_dir(home: &Path, source_path: &Path) -> PathBuf {
    use sha2::{Digest, Sha256};

    let mut hasher = Sha256::new();
    hasher.update(source_path.to_string_lossy().as_bytes());
    let digest = hex::encode(hasher.finalize());
    home.join(".agents")
        .join("skills")
        .join(format!("tars-skill-{}", &digest[..12]))
}

fn load_codex_skill_bridges() -> Result<Vec<CodexSkillBridge>, String> {
    let home = dirs::home_dir().ok_or("Cannot find home directory")?;
    let index_path = codex_skill_bridges_index_path(&home);

    if !index_path.exists() {
        return Ok(Vec::new());
    }

    let content = fs::read_to_string(&index_path)
        .map_err(|e| format!("Failed to read skill bridges: {e}"))?;
    serde_json::from_str(&content).map_err(|e| format!("Failed to parse skill bridges: {e}"))
}

fn save_codex_skill_bridges(bridges: &[CodexSkillBridge]) -> Result<(), String> {
    let home = dirs::home_dir().ok_or("Cannot find home directory")?;
    let bridges_dir = codex_skill_bridges_dir(&home);
    fs::create_dir_all(&bridges_dir)
        .map_err(|e| format!("Failed to create Codex skill bridge directory: {e}"))?;
    let content = serde_json::to_string_pretty(bridges)
        .map_err(|e| format!("Failed to serialize skill bridges: {e}"))?;
    fs::write(codex_skill_bridges_index_path(&home), content)
        .map_err(|e| format!("Failed to write skill bridges: {e}"))?;
    Ok(())
}

fn remove_codex_skill_bridge_target(dir_name: &str) -> Result<(), String> {
    let home = dirs::home_dir().ok_or("Cannot find home directory")?;
    let path = home.join(".agents").join("skills").join(dir_name);
    if path.exists() {
        fs::remove_dir_all(&path).map_err(|e| {
            format!(
                "Failed to remove bridged Codex skill {}: {e}",
                path.display()
            )
        })?;
    }
    Ok(())
}

fn copy_directory_recursive(source: &Path, target: &Path) -> Result<(), String> {
    if target.exists() {
        fs::remove_dir_all(target)
            .map_err(|e| format!("Failed to replace bridged Codex skill: {e}"))?;
    }

    fs::create_dir_all(target)
        .map_err(|e| format!("Failed to create bridged Codex skill directory: {e}"))?;

    for entry in fs::read_dir(source).map_err(|e| format!("Failed to read skill directory: {e}"))? {
        let entry = entry.map_err(|e| format!("Failed to read skill directory entry: {e}"))?;
        let source_path = entry.path();
        let target_path = target.join(entry.file_name());
        let file_type = entry
            .file_type()
            .map_err(|e| format!("Failed to inspect bridged skill file type: {e}"))?;

        if file_type.is_dir() {
            copy_directory_recursive(&source_path, &target_path)?;
        } else if file_type.is_file() {
            fs::copy(&source_path, &target_path)
                .map_err(|e| format!("Failed to copy skill file: {e}"))?;
        }
    }

    Ok(())
}

fn bridge_local_skill_to_codex_impl(skill_file: &Path) -> Result<CodexSkillBridge, String> {
    let validated_path = validate_skill_path(skill_file)?;
    let scope = determine_skill_scope(&validated_path);
    if scope != "user" && scope != "project" {
        return Err(
            "Only your own user or project skills can be made available to Codex.".to_string(),
        );
    }

    let skill_dir = validated_path.parent().ok_or("Invalid skill path")?;
    let skill_name = skill_dir
        .file_name()
        .and_then(|name| name.to_str())
        .ok_or("Invalid skill directory name")?
        .to_string();

    let home = dirs::home_dir().ok_or("Cannot find home directory")?;
    let target_dir = codex_skill_bridge_target_dir(&home, &validated_path);
    copy_directory_recursive(skill_dir, &target_dir)?;

    let bridge = CodexSkillBridge {
        source_path: validated_path.display().to_string(),
        skill_name,
        codex_dir_name: target_dir
            .file_name()
            .and_then(|name| name.to_str())
            .ok_or("Invalid Codex bridge directory")?
            .to_string(),
        updated_at: Utc::now().to_rfc3339(),
    };

    let mut bridges = load_codex_skill_bridges()?;
    bridges.retain(|existing| existing.source_path != bridge.source_path);
    bridges.push(bridge.clone());
    bridges.sort_by(|a, b| a.skill_name.cmp(&b.skill_name));
    save_codex_skill_bridges(&bridges)?;

    Ok(bridge)
}

fn validate_codex_skill_path(path: &Path) -> Result<PathBuf, String> {
    let path_str = path.display().to_string();

    if path_str.contains("..") {
        return Err("Path traversal not allowed".to_string());
    }

    if path_str.contains('\0') {
        return Err("Invalid path".to_string());
    }

    if path.exists() {
        if path.is_symlink() {
            return Err("Symlinks not allowed".to_string());
        }

        let canonical = path
            .canonicalize()
            .map_err(|_| "Invalid path".to_string())?;
        let canonical_str = canonical.display().to_string();

        if canonical_str.contains("/.agents/skills/")
            || canonical_str.contains("\\.agents\\skills\\")
        {
            return Ok(canonical);
        }

        return Err("Path is not within an allowed Codex skills directory".to_string());
    }

    if path_str.contains("/.agents/skills/") || path_str.contains("\\.agents\\skills\\") {
        return Ok(path.to_path_buf());
    }

    Err("Path is not within an allowed Codex skills directory".to_string())
}

/// Read a skill file
#[tauri::command]
pub async fn read_skill(path: String) -> Result<SkillInfo, String> {
    let skill_path = PathBuf::from(&path);

    // Validate the path is within allowed skill directories
    let validated_path = validate_skill_path(&skill_path)?;

    if !validated_path.exists() {
        return Err("Skill file not found".to_string());
    }

    let content =
        std::fs::read_to_string(&validated_path).map_err(|_| "Failed to read skill".to_string())?;

    // Extract name from path
    let name = skill_path
        .parent()
        .and_then(|p| p.file_name())
        .and_then(|n| n.to_str())
        .unwrap_or("unknown")
        .to_string();

    // Determine scope from path (platform-aware)
    let scope = determine_skill_scope(&validated_path);

    // Try to extract description from frontmatter
    let description = extract_description(&content);

    // Scan for supporting files in the skill directory
    let supporting_files = scan_supporting_files(&validated_path, &content);

    Ok(SkillInfo {
        name,
        path,
        content,
        description,
        scope,
        supporting_files,
    })
}

/// Read a supporting file from a skill directory
#[tauri::command]
pub async fn read_supporting_file(path: String) -> Result<String, String> {
    let file_path = PathBuf::from(&path);

    // Validate the path is within allowed skill directories
    let validated_path = validate_skill_path(&file_path)?;

    if !validated_path.exists() {
        return Err("File not found".to_string());
    }

    std::fs::read_to_string(&validated_path).map_err(|_| "Failed to read file".to_string())
}

/// Save a skill file
#[tauri::command]
pub async fn save_skill(path: String, content: String) -> Result<(), String> {
    let skill_path = PathBuf::from(&path);

    // Validate the path is within allowed skill directories
    let validated_path = validate_skill_path(&skill_path)?;

    // Ensure parent directory exists
    if let Some(parent) = validated_path.parent() {
        std::fs::create_dir_all(parent).map_err(|_| "Failed to create directory".to_string())?;
    }

    std::fs::write(&validated_path, content).map_err(|_| "Failed to save skill".to_string())?;

    if load_codex_skill_bridges()?
        .iter()
        .any(|bridge| bridge.source_path == validated_path.display().to_string())
    {
        bridge_local_skill_to_codex_impl(&validated_path)?;
    }

    Ok(())
}

/// Create a new skill
#[tauri::command]
pub async fn create_skill(
    state: State<'_, AppState>,
    name: String,
    scope: String,
    project_path: Option<String>,
    profile_id: Option<String>,
) -> Result<SkillInfo, String> {
    // Validate the skill name to prevent path traversal
    validate_name(&name).map_err(|_| "Invalid skill name".to_string())?;

    let (base_path, profile_uuid) = match scope.as_str() {
        "user" => {
            let home = dirs::home_dir().ok_or("Cannot find home directory")?;
            (home.join(".claude").join("skills"), None)
        }
        "project" => {
            let project = project_path.ok_or("Project path required for project-scoped skill")?;
            (PathBuf::from(project).join(".claude").join("skills"), None)
        }
        "profile" => {
            let profile_id = profile_id.ok_or("Bundle ID required for bundle-scoped skill")?;
            let profile_uuid =
                Uuid::parse_str(&profile_id).map_err(|_| "Invalid bundle ID".to_string())?;
            let profile_dir = tars_core::profile::storage::ensure_profile_dir(profile_uuid)
                .map_err(|e| e.to_string())?;
            (profile_dir.join("skills"), Some(profile_uuid))
        }
        _ => return Err("Invalid scope".to_string()),
    };

    let skill_dir = base_path.join(&name);
    let skill_file = skill_dir.join("SKILL.md");

    // Validate the final path is within allowed directories
    validate_skill_path(&skill_file)?;

    if skill_file.exists() {
        return Err(format!("Skill '{name}' already exists"));
    }

    // Create default skill content
    let content = format!(
        r"---
name: {name}
description: A new skill
---

# {name}

Add your skill instructions here.
",
    );

    std::fs::create_dir_all(&skill_dir)
        .map_err(|_| "Failed to create skill directory".to_string())?;
    std::fs::write(&skill_file, &content).map_err(|_| "Failed to create skill".to_string())?;

    if let Some(profile_uuid) = profile_uuid {
        state.with_db(|db| {
            let store = ProfileStore::new(db.connection());
            let mut profile = store
                .get(profile_uuid)
                .map_err(|e| format!("Database error: {e}"))?
                .ok_or_else(|| "Bundle not found".to_string())?;

            if !profile
                .tool_refs
                .iter()
                .any(|tool| tool.name == name && tool.tool_type == ToolType::Skill)
            {
                profile.tool_refs.push(ToolRef {
                    name: name.clone(),
                    tool_type: ToolType::Skill,
                    source_scope: None,
                    permissions: None,
                    source_ref: None,
                });
            }

            profile.updated_at = Utc::now();
            store
                .update(&profile)
                .map_err(|e| format!("Failed to update bundle: {e}"))?;

            regenerate_profile_plugin(&profile).map_err(|e| e.to_string())?;
            sync_profile_marketplace(&profile).map_err(|e| e.to_string())?;

            Ok(())
        })?;
    }

    Ok(SkillInfo {
        name,
        path: skill_file.display().to_string(),
        content,
        description: Some("A new skill".to_string()),
        scope,
        supporting_files: Vec::new(),
    })
}

/// Save a supporting file in a skill directory
/// Supports subdirectories like "scripts/helper.py"
#[tauri::command]
pub async fn save_supporting_file(
    skill_path: String,
    file_name: String,
    content: String,
) -> Result<SupportingFile, String> {
    let skill_file = PathBuf::from(&skill_path);

    // Validate the skill path
    let validated_skill = validate_skill_path(&skill_file)?;

    // Get the skill directory
    let skill_dir = validated_skill.parent().ok_or("Invalid skill path")?;

    // Validate file name (no path traversal, but allow forward slashes for subdirs)
    if file_name.contains("..") || file_name.contains('\\') {
        return Err("Invalid file name".to_string());
    }

    // Normalize path separators and build the file path
    let normalized_name = file_name.replace('\\', "/");
    let file_path = skill_dir.join(&normalized_name);

    // Validate the final path is still within the skill directory
    // Use canonicalize on parent to handle the case where file doesn't exist yet
    let canonical_skill_dir = skill_dir
        .canonicalize()
        .map_err(|_| "Invalid skill directory".to_string())?;

    // For new files, we can't canonicalize the full path, so check the parent
    if let Some(parent) = file_path.parent() {
        // Create parent directories if they don't exist
        if !parent.exists() {
            std::fs::create_dir_all(parent)
                .map_err(|_| "Failed to create directory".to_string())?;
        }

        let canonical_parent = parent
            .canonicalize()
            .map_err(|_| "Invalid parent directory".to_string())?;

        if !canonical_parent.starts_with(&canonical_skill_dir) {
            return Err("Path is outside skill directory".to_string());
        }
    }

    std::fs::write(&file_path, &content).map_err(|_| "Failed to save file".to_string())?;

    // Extract just the file name for display (last component)
    let display_name = if normalized_name.contains('/') {
        normalized_name.clone()
    } else {
        file_name.clone()
    };

    let file_type = determine_file_type(&display_name);

    Ok(SupportingFile {
        name: display_name,
        path: file_path.display().to_string(),
        file_type,
        is_referenced: false,
    })
}

/// Delete a supporting file from a skill directory
#[tauri::command]
pub async fn delete_supporting_file(path: String) -> Result<(), String> {
    let file_path = PathBuf::from(&path);

    // Validate the path is within allowed skill directories
    let validated_path = validate_skill_path(&file_path)?;

    if !validated_path.exists() {
        return Err("File not found".to_string());
    }

    // Don't allow deleting SKILL.md
    let file_name = validated_path
        .file_name()
        .and_then(|n| n.to_str())
        .unwrap_or("");

    if file_name == "SKILL.md" {
        return Err("Cannot delete SKILL.md - use delete skill instead".to_string());
    }

    std::fs::remove_file(&validated_path).map_err(|_| "Failed to delete file".to_string())?;

    Ok(())
}

/// Delete a skill
#[tauri::command]
pub async fn delete_skill(path: String) -> Result<(), String> {
    let skill_path = PathBuf::from(&path);

    // Validate the path is within allowed skill directories
    let validated_path = validate_skill_path(&skill_path)?;

    if !validated_path.exists() {
        return Err("Skill not found".to_string());
    }

    // Verify this is actually a SKILL.md file to prevent deleting arbitrary directories
    let file_name = validated_path
        .file_name()
        .and_then(|n| n.to_str())
        .unwrap_or("");

    if file_name != "SKILL.md" {
        return Err("Can only delete skill files (SKILL.md)".to_string());
    }

    // Get the skill directory (parent of SKILL.md)
    let skill_dir = validated_path.parent().ok_or("Invalid skill path")?;

    // Verify the skill directory name is valid and doesn't contain traversal
    let dir_name = skill_dir
        .file_name()
        .and_then(|n| n.to_str())
        .ok_or("Invalid skill directory")?;

    validate_name(dir_name).map_err(|_| "Invalid skill directory name".to_string())?;

    // Verify the skill directory is directly under a skills/ directory
    let skills_parent = skill_dir
        .parent()
        .and_then(|p| p.file_name())
        .and_then(|n| n.to_str())
        .unwrap_or("");

    if skills_parent != "skills" {
        return Err("Skill must be directly under a skills directory".to_string());
    }

    // Now safe to remove the skill directory
    let validated_path_string = validated_path.display().to_string();
    std::fs::remove_dir_all(skill_dir).map_err(|_| "Failed to delete skill".to_string())?;

    let mut bridges = load_codex_skill_bridges()?;
    if let Some(bridge) = bridges
        .iter()
        .find(|bridge| bridge.source_path == validated_path_string)
        .cloned()
    {
        remove_codex_skill_bridge_target(&bridge.codex_dir_name)?;
        bridges.retain(|existing| existing.source_path != validated_path_string);
        save_codex_skill_bridges(&bridges)?;
    }

    Ok(())
}

#[tauri::command]
pub async fn list_codex_skill_bridges() -> Result<Vec<CodexSkillBridge>, String> {
    load_codex_skill_bridges()
}

#[tauri::command]
pub async fn bridge_local_skill_to_codex(path: String) -> Result<CodexSkillBridge, String> {
    bridge_local_skill_to_codex_impl(&PathBuf::from(path))
}

#[tauri::command]
pub async fn delete_codex_skill(path: String) -> Result<(), String> {
    let skill_path = PathBuf::from(&path);
    let validated_path = validate_codex_skill_path(&skill_path)?;

    if !validated_path.exists() {
        return Err("Codex skill not found".to_string());
    }

    let file_name = validated_path
        .file_name()
        .and_then(|n| n.to_str())
        .unwrap_or("");

    if file_name != "SKILL.md" {
        return Err("Can only delete Codex skill files (SKILL.md)".to_string());
    }

    let skill_dir = validated_path.parent().ok_or("Invalid Codex skill path")?;
    let dir_name = skill_dir
        .file_name()
        .and_then(|n| n.to_str())
        .ok_or("Invalid Codex skill directory")?;

    validate_name(dir_name).map_err(|_| "Invalid Codex skill directory name".to_string())?;

    let skills_parent = skill_dir
        .parent()
        .and_then(|p| p.file_name())
        .and_then(|n| n.to_str())
        .unwrap_or("");

    if skills_parent != "skills" {
        return Err("Codex skill must be directly under a skills directory".to_string());
    }

    std::fs::remove_dir_all(skill_dir).map_err(|_| "Failed to delete Codex skill".to_string())?;

    let validated_path_string = validated_path.display().to_string();
    let mut bridges = load_codex_skill_bridges()?;
    let previous_len = bridges.len();
    bridges.retain(|bridge| {
        bridge.source_path != validated_path_string && bridge.codex_dir_name != dir_name
    });
    if bridges.len() != previous_len {
        save_codex_skill_bridges(&bridges)?;
    }

    Ok(())
}

/// Determine if a skill path is user-scoped or project-scoped
fn determine_skill_scope(path: &Path) -> String {
    // Get user home directory
    if let Some(home_path) = dirs::home_dir() {
        let user_skills_dir = home_path.join(".claude").join("skills");
        let profile_root = home_path
            .join(tars_core::util::DATA_DIR_NAME)
            .join("profiles");

        // Check if path is under user's .claude/skills directory
        if let Ok(canonical_user_skills) = user_skills_dir.canonicalize() {
            if let Ok(canonical_path) = path.canonicalize() {
                if canonical_path.starts_with(&canonical_user_skills) {
                    return "user".to_string();
                }
            }
        }

        // Also check logical path (for non-existent paths)
        if path.starts_with(&user_skills_dir) {
            return "user".to_string();
        }

        if let Ok(canonical_profile_root) = profile_root.canonicalize() {
            if let Ok(canonical_path) = path.canonicalize() {
                if canonical_path.starts_with(&canonical_profile_root) {
                    return "profile".to_string();
                }
            }
        }

        if path.starts_with(&profile_root) {
            return "profile".to_string();
        }
    }

    // Default to project scope
    "project".to_string()
}

/// Get allowed skill root directories
fn get_skill_roots() -> Vec<PathBuf> {
    let mut roots = Vec::new();

    if let Some(home) = dirs::home_dir() {
        let claude_dir = home.join(".claude");
        // User scope: ~/.claude/skills/
        roots.push(claude_dir.join("skills"));
        // Plugin cache: ~/.claude/plugins/cache/
        roots.push(claude_dir.join("plugins").join("cache"));
        // Plugin marketplaces: ~/.claude/plugins/marketplaces/
        roots.push(claude_dir.join("plugins").join("marketplaces"));
        // Profile storage: ~/.tars/profiles/
        roots.push(home.join(tars_core::util::DATA_DIR_NAME).join("profiles"));
    }

    roots
}

/// Validate that a path is within an allowed skill directory
/// Returns the canonicalized path if valid
fn validate_skill_path(path: &Path) -> Result<PathBuf, String> {
    let roots = get_skill_roots();
    let path_str = path.display().to_string();

    // Security: Reject any paths with parent directory references
    if path_str.contains("..") {
        return Err("Path traversal not allowed".to_string());
    }

    // Security: Reject null bytes
    if path_str.contains('\0') {
        return Err("Invalid path".to_string());
    }

    // First check if the path exists - if so, canonicalize it
    if path.exists() {
        // Security: Reject symlinks to prevent TOCTOU attacks
        if path.is_symlink() {
            return Err("Symlinks not allowed".to_string());
        }

        let canonical = path
            .canonicalize()
            .map_err(|_| "Invalid path".to_string())?;

        // Also canonicalize roots that exist for comparison
        for root in &roots {
            if root.exists() {
                if let Ok(canonical_root) = root.canonicalize() {
                    if canonical.starts_with(&canonical_root) {
                        return Ok(canonical);
                    }
                }
            }
        }

        // Check if path is within a project's .claude/skills/ directory
        let canonical_str = canonical.display().to_string();
        if canonical_str.contains("/.claude/skills/")
            || canonical_str.contains("\\.claude\\skills\\")
        {
            return Ok(canonical);
        }

        // Check if path is within a plugin's skills directory
        if canonical_str.contains("/.claude/plugins/")
            || canonical_str.contains("\\.claude\\plugins\\")
        {
            return Ok(canonical);
        }

        return Err("Path is not within an allowed skills directory".to_string());
    }

    // For non-existent paths, do a logical check
    // Check against allowed root directories
    for root in &roots {
        if path.starts_with(root) {
            return Ok(path.to_path_buf());
        }
    }

    // Check if path is within a project's .claude/skills/ directory
    if path_str.contains("/.claude/skills/") || path_str.contains("\\.claude\\skills\\") {
        return Ok(path.to_path_buf());
    }

    // Check if path is within a plugin's skills directory
    if path_str.contains("/.claude/plugins/") || path_str.contains("\\.claude\\plugins\\") {
        return Ok(path.to_path_buf());
    }

    Err("Path is not within an allowed skills directory".to_string())
}

/// Extract description from YAML frontmatter
fn extract_description(content: &str) -> Option<String> {
    if !content.starts_with("---") {
        return None;
    }

    let parts: Vec<&str> = content.splitn(3, "---").collect();
    if parts.len() < 3 {
        return None;
    }

    let frontmatter = parts[1];
    for line in frontmatter.lines() {
        let line = line.trim();
        if line.starts_with("description:") {
            return Some(line.trim_start_matches("description:").trim().to_string());
        }
    }

    None
}

/// Scan a skill directory for supporting files (reference.md, examples.md, scripts/, etc.)
fn scan_supporting_files(skill_file_path: &Path, skill_content: &str) -> Vec<SupportingFile> {
    let mut files = Vec::new();

    // Get the skill directory (parent of SKILL.md)
    let skill_dir = match skill_file_path.parent() {
        Some(dir) => dir,
        None => return files,
    };

    // Extract markdown links from SKILL.md to check if files are referenced
    // Pattern: [text](filename) or [text](./filename)
    let referenced_files: Vec<String> = extract_markdown_links(skill_content);

    // Scan the skill directory
    if let Ok(entries) = std::fs::read_dir(skill_dir) {
        for entry in entries.flatten() {
            let path = entry.path();
            let file_name = match path.file_name().and_then(|n| n.to_str()) {
                Some(name) => name.to_string(),
                None => continue,
            };

            // Skip SKILL.md itself and hidden files
            if file_name == "SKILL.md" || file_name.starts_with('.') {
                continue;
            }

            if path.is_file() {
                let file_type = determine_file_type(&file_name);
                let is_referenced = is_file_referenced(&file_name, &referenced_files);

                files.push(SupportingFile {
                    name: file_name,
                    path: path.display().to_string(),
                    file_type,
                    is_referenced,
                });
            } else if path.is_dir() {
                // Scan subdirectories like scripts/
                scan_subdirectory(&path, &mut files, &referenced_files);
            }
        }
    }

    // Sort: referenced files first, then by name
    files.sort_by(|a, b| match (a.is_referenced, b.is_referenced) {
        (true, false) => std::cmp::Ordering::Less,
        (false, true) => std::cmp::Ordering::Greater,
        _ => a.name.cmp(&b.name),
    });

    files
}

/// Scan a subdirectory for supporting files
fn scan_subdirectory(dir: &Path, files: &mut Vec<SupportingFile>, referenced_files: &[String]) {
    let dir_name = dir.file_name().and_then(|n| n.to_str()).unwrap_or("");

    if let Ok(entries) = std::fs::read_dir(dir) {
        for entry in entries.flatten() {
            let path = entry.path();
            if path.is_file() {
                let file_name = match path.file_name().and_then(|n| n.to_str()) {
                    Some(name) => name.to_string(),
                    None => continue,
                };

                // Skip hidden files
                if file_name.starts_with('.') {
                    continue;
                }

                let display_name = format!("{dir_name}/{file_name}");
                let file_type = determine_file_type(&file_name);
                let is_referenced = is_file_referenced(&display_name, referenced_files)
                    || is_file_referenced(&file_name, referenced_files);

                files.push(SupportingFile {
                    name: display_name,
                    path: path.display().to_string(),
                    file_type,
                    is_referenced,
                });
            }
        }
    }
}

/// Extract markdown links from content
fn extract_markdown_links(content: &str) -> Vec<String> {
    let mut links = Vec::new();

    // Simple regex-like pattern matching for [text](link)
    // Look for patterns like [text](filename.md) or [text](./filename.md) or [text](scripts/helper.py)
    let mut in_link = false;
    let mut link_start = 0;

    for (i, c) in content.char_indices() {
        if c == ']' && i + 1 < content.len() {
            if content[i + 1..].starts_with('(') {
                in_link = true;
                link_start = i + 2;
            }
        } else if in_link && c == ')' {
            let link = &content[link_start..i];
            // Only include local file references (not http/https)
            if !link.starts_with("http://") && !link.starts_with("https://") {
                // Normalize: remove leading ./ if present
                let normalized = link.trim_start_matches("./");
                links.push(normalized.to_string());
            }
            in_link = false;
        }
    }

    links
}

/// Determine file type from extension
fn determine_file_type(file_name: &str) -> String {
    let extension = file_name.rsplit('.').next().unwrap_or("");

    match extension.to_lowercase().as_str() {
        "md" | "markdown" => "markdown".to_string(),
        "py" | "sh" | "bash" | "js" | "ts" | "rb" | "pl" => "script".to_string(),
        "json" | "yaml" | "yml" | "toml" => "config".to_string(),
        "txt" => "text".to_string(),
        _ => "other".to_string(),
    }
}

/// Check if a file is referenced in the SKILL.md
fn is_file_referenced(file_name: &str, referenced_files: &[String]) -> bool {
    referenced_files
        .iter()
        .any(|link| link == file_name || link.ends_with(&format!("/{file_name}")))
}
