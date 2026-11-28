/**
 * IPC wrapper functions for Tauri commands
 */

import { invoke } from '@tauri-apps/api/core';
import type {
  Inventory,
  ProjectInfo,
  ProfileInfo,
  ProfileDetails,
  DiffPreview,
  BackupInfo,
  SkillDetails,
  AgentDetails,
  CommandDetails,
  DirectoryInfo,
  PluginExportOptions,
  ProfileToolInventory,
  SettingsHooksConfig,
  SettingsHookEvent,
  AppDataBackupInfo,
  AppDataBackupDirectory,
  RestoreAppDataBackupResult,
  DeveloperCredentialSummary,
  DeveloperCredentialInput,
  DeveloperCredentialFile,
  MaterializedCredentialFile,
  AppTarget,
  AppTargetInput,
  AppTargetCredential,
  DeveloperCommandPreset,
  DeveloperCommandInput,
} from '../types';

// App data backup/restore commands
export async function createLocalAppDataBackup(
  outputPath?: string | null
): Promise<AppDataBackupInfo> {
  return invoke('create_local_app_data_backup', { outputPath: outputPath ?? null });
}

export async function createPortableAppDataBackup(
  passphrase: string,
  outputPath?: string | null
): Promise<AppDataBackupInfo> {
  return invoke('create_portable_app_data_backup', { passphrase, outputPath: outputPath ?? null });
}

export async function restoreAppDataBackup(
  path: string,
  passphrase?: string | null
): Promise<RestoreAppDataBackupResult> {
  return invoke('restore_app_data_backup', { path, passphrase: passphrase ?? null });
}

export async function listAppDataBackups(): Promise<AppDataBackupInfo[]> {
  return invoke('list_app_data_backups');
}

export async function getAppDataBackupDir(): Promise<AppDataBackupDirectory> {
  return invoke('get_app_data_backup_dir');
}

export async function setAppDataBackupDir(path?: string | null): Promise<AppDataBackupDirectory> {
  return invoke('set_app_data_backup_dir', { path: path ?? null });
}

export async function deleteAppDataBackup(path: string): Promise<boolean> {
  return invoke('delete_app_data_backup', { path });
}

// Scanner commands
export async function scanProject(path: string): Promise<Inventory> {
  return invoke('scan_project', { path });
}

export async function scanUserScope(): Promise<Inventory> {
  return invoke('scan_user_scope');
}

export async function scanProjects(paths: string[]): Promise<Inventory> {
  return invoke('scan_projects', { paths });
}

export async function scanProfiles(): Promise<ProfileToolInventory> {
  return invoke('scan_profiles');
}

export interface DiscoveredProject {
  path: string;
  name: string;
  has_claude_dir: boolean;
  has_claude_md: boolean;
  has_mcp_json: boolean;
}

export async function discoverClaudeProjects(folder: string): Promise<DiscoveredProject[]> {
  return invoke('discover_claude_projects', { folder });
}

// Project commands
export async function listProjects(): Promise<ProjectInfo[]> {
  return invoke('list_projects');
}

export async function addProject(path: string): Promise<ProjectInfo> {
  return invoke('add_project', { path });
}

export async function getProject(id: string): Promise<ProjectInfo> {
  return invoke('get_project', { id });
}

export async function removeProject(id: string): Promise<boolean> {
  return invoke('remove_project', { id });
}

export interface ProjectGitStatus {
  path: string;
  is_git_repo: boolean;
  branch: string | null;
  is_dirty: boolean;
  last_commit_at: string | null;
}

export async function getProjectsGitStatus(paths: string[]): Promise<ProjectGitStatus[]> {
  return invoke('get_projects_git_status', { paths });
}

export async function getProjectIcon(projectPath: string): Promise<string | null> {
  return invoke('get_project_icon', { projectPath });
}

export interface ClaudeMdInfo {
  path: string;
  content: string | null;
  exists: boolean;
}

export async function readClaudeMd(projectPath: string): Promise<ClaudeMdInfo> {
  return invoke('read_claude_md', { projectPath });
}

export async function saveClaudeMd(projectPath: string, content: string): Promise<void> {
  return invoke('save_claude_md', { projectPath, content });
}

export async function deleteClaudeMd(projectPath: string): Promise<void> {
  return invoke('delete_claude_md', { projectPath });
}

export interface NotesInfo {
  path: string;
  content: string | null;
  exists: boolean;
}

export async function readProjectNotes(projectPath: string): Promise<NotesInfo> {
  return invoke('read_project_notes', { projectPath });
}

export async function saveProjectNotes(projectPath: string, content: string): Promise<void> {
  return invoke('save_project_notes', { projectPath, content });
}

// Project stats types
export interface LanguageStats {
  files: number;
  lines: number;
  code: number;
  comments: number;
  blanks: number;
}

export interface CoverageInfo {
  source: string;
  line_coverage: number | null;
  branch_coverage: number | null;
  lines_covered: number | null;
  lines_total: number | null;
}

export interface DependencyInfo {
  source: string;
  production: number;
  development: number;
}

export interface ProjectStats {
  languages: Record<string, LanguageStats>;
  total_files: number;
  total_lines: number;
  total_code: number;
  coverage: CoverageInfo | null;
  dependencies: DependencyInfo[];
  todo_count: number;
  fixme_count: number;
}

export async function getProjectStats(projectPath: string): Promise<ProjectStats> {
  return invoke('get_project_stats', { projectPath });
}

export interface ProjectDiagram {
  title: string;
  diagram_type: string | null;
  html_path: string;
  modified_at: number;
  versions: number;
}

export async function listProjectDiagrams(projectPath: string): Promise<ProjectDiagram[]> {
  return invoke('list_project_diagrams', { projectPath });
}

export async function openProjectDiagram(projectPath: string, htmlPath: string): Promise<void> {
  return invoke('open_project_diagram', { projectPath, htmlPath });
}

export interface ContextItem {
  name: string;
  path: string;
  chars: number;
  tokens: number;
  scope: string; // "user" or "project"
}

export interface McpComplexity {
  name: string;
  server_type: string; // "stdio", "http", "sse", "unknown"
  uses_wrapper: boolean;
  env_var_count: number;
  is_plugin: boolean;
  tool_count: number;
  complexity_score: number;
  status: string; // "connected", "disabled", "unknown"
}

export interface ContextStats {
  claude_md_chars: number;
  claude_md_tokens: number;
  skills_chars: number;
  skills_tokens: number;
  skills_count: number;
  skills_items: ContextItem[];
  commands_chars: number;
  commands_tokens: number;
  commands_count: number;
  commands_items: ContextItem[];
  agents_chars: number;
  agents_tokens: number;
  agents_count: number;
  agents_items: ContextItem[];
  settings_chars: number;
  settings_tokens: number;
  user_settings_chars: number;
  user_settings_tokens: number;
  project_settings_chars: number;
  project_settings_tokens: number;
  project_local_settings_chars: number;
  project_local_settings_tokens: number;
  mcp_chars: number;
  mcp_tokens: number;
  mcp_servers: McpComplexity[];
  total_chars: number;
  total_tokens: number;
}

export async function getContextStats(projectPath: string): Promise<ContextStats> {
  return invoke('get_context_stats', { projectPath });
}

export type SettingsScope = 'user' | 'project' | 'local';

export interface SettingsFile {
  path: string;
  content: string | null;
  exists: boolean;
  scope: SettingsScope;
}

export interface SettingsFileParams {
  scope: SettingsScope;
  projectPath?: string | null;
}

export async function readSettingsFile(params: SettingsFileParams): Promise<SettingsFile> {
  return invoke('read_settings_file', {
    params: {
      scope: params.scope,
      projectPath: params.projectPath ?? null,
    },
  });
}

export async function saveSettingsFile(
  params: SettingsFileParams & { content: string }
): Promise<void> {
  return invoke('save_settings_file', {
    params: {
      scope: params.scope,
      projectPath: params.projectPath ?? null,
      content: params.content,
    },
  });
}

export type RuntimeConfigRuntime = 'claude-code' | 'codex';
export type RuntimeConfigScope = 'user' | 'project' | 'local' | 'system' | 'managed';

export interface RuntimeConfigFile {
  path: string;
  content: string | null;
  exists: boolean;
  runtime: RuntimeConfigRuntime;
  scope: RuntimeConfigScope;
  format: 'json' | 'toml';
}

export interface RuntimeConfigFileParams {
  runtime: RuntimeConfigRuntime;
  scope: RuntimeConfigScope;
  projectPath?: string | null;
}

export async function readRuntimeConfigFile(
  params: RuntimeConfigFileParams
): Promise<RuntimeConfigFile> {
  return invoke('read_runtime_config_file', {
    params: {
      runtime: params.runtime,
      scope: params.scope,
      projectPath: params.projectPath ?? null,
    },
  });
}

export async function saveRuntimeConfigFile(
  params: RuntimeConfigFileParams & { content: string }
): Promise<void> {
  return invoke('save_runtime_config_file', {
    params: {
      runtime: params.runtime,
      scope: params.scope,
      projectPath: params.projectPath ?? null,
      content: params.content,
    },
  });
}

// Profile commands
export async function listProfiles(): Promise<ProfileInfo[]> {
  return invoke('list_profiles');
}

export async function createProfile(
  name: string,
  sourcePath: string,
  description?: string
): Promise<ProfileInfo> {
  return invoke('create_profile', {
    name,
    sourcePath,
    description,
  });
}

export async function createEmptyProfile(name: string, description?: string): Promise<ProfileInfo> {
  return invoke('create_empty_profile', {
    name,
    description,
  });
}

export async function getProfile(id: string): Promise<ProfileDetails> {
  return invoke('get_profile', { id });
}

import type { ToolRef, ProfilePluginRef, UpdateProfileResponse } from '../types';

export interface UpdateProfileParams {
  id: string;
  name?: string;
  description?: string;
  toolRefs?: ToolRef[];
  pluginRefs?: ProfilePluginRef[];
}

export async function updateProfile(params: UpdateProfileParams): Promise<UpdateProfileResponse> {
  // Build input object for Rust struct deserialization
  const input: Record<string, unknown> = { id: params.id };
  if (params.name !== undefined) input.name = params.name;
  if (params.description !== undefined) input.description = params.description;
  if (params.toolRefs !== undefined) input.tool_refs = params.toolRefs;
  if (params.pluginRefs !== undefined) input.plugin_refs = params.pluginRefs;

  // Wrap in 'input' to match Rust parameter name
  return invoke('update_profile', { input });
}

import type { DeleteProfileResponse } from '../types';

export async function deleteProfile(id: string): Promise<DeleteProfileResponse> {
  return invoke('delete_profile', { id });
}

export interface DeleteProfileCleanupResponse {
  deleted: boolean;
  projects_unassigned: number;
  local_overrides_removed: number;
}

export async function deleteProfileCleanup(id: string): Promise<DeleteProfileCleanupResponse> {
  return invoke('delete_profile_cleanup', { id });
}

// Profile assignment commands
import type {
  AssignProfileResponse,
  UnassignProfileResponse,
  ProjectToolsResponse,
} from '../types';

export async function assignProfile(
  projectId: string,
  profileId: string
): Promise<AssignProfileResponse> {
  return invoke('assign_profile', {
    projectId,
    profileId,
  });
}

export async function unassignProfile(projectId: string): Promise<UnassignProfileResponse> {
  return invoke('unassign_profile', {
    projectId,
  });
}

export async function getProjectTools(projectId: string): Promise<ProjectToolsResponse> {
  return invoke('get_project_tools', {
    projectId,
  });
}

// Local override commands
import type { AddLocalToolResponse, RemoveLocalToolResponse } from '../types';

export async function addLocalTool(
  projectId: string,
  tool: ToolRef
): Promise<AddLocalToolResponse> {
  return invoke('add_local_tool', {
    projectId,
    tool,
  });
}

export async function removeLocalTool(
  projectId: string,
  toolName: string,
  toolType: string
): Promise<RemoveLocalToolResponse> {
  return invoke('remove_local_tool', {
    projectId,
    toolName,
    toolType,
  });
}

// Add tools from source project
export interface ToolFromSource {
  name: string;
  tool_type: string;
  source_mode?: 'pin' | 'track'; // defaults to 'track' if not provided
}

export interface AddToolsFromSourceResponse {
  added_count: number;
  mcp_servers_added: number;
  skills_added: number;
  agents_added: number;
  commands_added: number;
}

export async function addToolsFromSource(
  profileId: string,
  sourceProjectPath: string | null | undefined,
  tools: ToolFromSource[],
  sourceScope: 'project' | 'user' = 'project'
): Promise<AddToolsFromSourceResponse> {
  return invoke('add_tools_from_source', {
    input: {
      profile_id: profileId,
      source_project_path: sourceProjectPath ?? null,
      source_scope: sourceScope,
      tools,
    },
  });
}

export interface CreateProfileMcpInput {
  profileId: string;
  name: string;
  transport: 'stdio' | 'http' | 'sse';
  command?: string | null;
  args?: string[] | null;
  env?: Record<string, string> | null;
  url?: string | null;
  docsUrl?: string | null;
}

export async function createProfileMcpServer(input: CreateProfileMcpInput): Promise<void> {
  return invoke('create_profile_mcp_server', {
    input: {
      profile_id: input.profileId,
      name: input.name,
      transport: input.transport,
      command: input.command,
      args: input.args,
      env: input.env,
      url: input.url,
      docsUrl: input.docsUrl,
    },
  });
}

export interface ProfileMcpServer {
  name: string;
  scope: 'profile';
  transport: 'stdio' | 'http' | 'sse';
  command?: string;
  args: string[];
  env: Record<string, string>;
  url?: string;
  filePath: string;
  docsUrl?: string;
  profileId: string;
  profileName: string;
}

export async function listProfileMcpServers(): Promise<ProfileMcpServer[]> {
  return invoke('list_profile_mcp_servers');
}

export async function removeProfileMcpServer(profileId: string, name: string): Promise<void> {
  return invoke('remove_profile_mcp_server', {
    input: {
      profile_id: profileId,
      name,
    },
  });
}

// MCP refresh result
export interface McpRefreshResult {
  success: boolean;
  serverName: string;
  refreshType: string; // "npm_install", "git_pull", "npx_skip", "unknown"
  commandRun?: string;
  output?: string;
  error?: string;
}

export async function mcpRefresh(
  name: string,
  projectPath?: string | null
): Promise<McpRefreshResult> {
  return invoke('mcp_refresh', {
    name,
    projectPath: projectPath ?? null,
  });
}

// Profile plugin commands
export interface PluginManifestInfo {
  id: string;
  marketplace: string | null;
  version: string | null;
  enabled: boolean;
  added_at: string;
}

export interface AddPluginToProfileResponse {
  profile_id: string;
  plugin_id: string;
  added: boolean;
}

export interface RemovePluginFromProfileResponse {
  profile_id: string;
  plugin_id: string;
  removed: boolean;
}

export async function addPluginToProfile(
  profileId: string,
  pluginId: string,
  marketplace?: string,
  version?: string
): Promise<AddPluginToProfileResponse> {
  return invoke('add_plugin_to_profile', {
    input: {
      profile_id: profileId,
      plugin_id: pluginId,
      marketplace,
      version,
    },
  });
}

export async function removePluginFromProfile(
  profileId: string,
  pluginId: string
): Promise<RemovePluginFromProfileResponse> {
  return invoke('remove_plugin_from_profile', {
    profileId,
    pluginId,
  });
}

export async function listProfilePlugins(profileId: string): Promise<PluginManifestInfo[]> {
  return invoke('list_profile_plugins', { profileId });
}

export async function exportProfileAsPlugin(
  profileId: string,
  outputPath: string,
  options: PluginExportOptions
): Promise<string> {
  return invoke('export_profile_as_plugin', {
    profileId,
    outputPath,
    options,
  });
}

// Profile export/import commands
import type { ExportProfileResponse, ImportProfileResponse, PreviewImportResponse } from '../types';

export async function exportProfileJson(
  profileId: string,
  outputPath: string
): Promise<ExportProfileResponse> {
  return invoke('export_profile_json', {
    profileId,
    outputPath,
  });
}

export async function previewProfileImport(filePath: string): Promise<PreviewImportResponse> {
  return invoke('preview_profile_import', {
    filePath,
  });
}

export async function importProfileJson(
  filePath: string,
  renameTo?: string
): Promise<ImportProfileResponse> {
  return invoke('import_profile_json', {
    filePath,
    renameTo,
  });
}

// Apply commands
export async function previewApply(profileId: string, projectPath: string): Promise<DiffPreview> {
  return invoke('preview_apply', {
    profileId,
    projectPath,
  });
}

export async function applyProfile(profileId: string, projectPath: string): Promise<BackupInfo> {
  return invoke('apply_profile', {
    profileId,
    projectPath,
  });
}

export async function listBackups(projectId: string): Promise<BackupInfo[]> {
  return invoke('list_backups', { projectId });
}

export async function rollback(backupId: string, projectPath: string): Promise<number> {
  return invoke('rollback', {
    backupId,
    projectPath,
  });
}

// Skill commands
export async function readSkill(path: string): Promise<SkillDetails> {
  return invoke('read_skill', { path });
}

export async function saveSkill(path: string, content: string): Promise<void> {
  return invoke('save_skill', { path, content });
}

export async function createSkill(
  name: string,
  scope: 'user' | 'project' | 'profile',
  projectPath?: string,
  profileId?: string
): Promise<SkillDetails> {
  return invoke('create_skill', {
    name,
    scope,
    projectPath,
    profileId,
  });
}

export async function deleteSkill(path: string): Promise<void> {
  return invoke('delete_skill', { path });
}

export interface CodexSkillBridge {
  source_path: string;
  skill_name: string;
  codex_dir_name: string;
  updated_at: string;
}

export async function listCodexSkillBridges(): Promise<CodexSkillBridge[]> {
  return invoke('list_codex_skill_bridges');
}

export async function bridgeLocalSkillToCodex(path: string): Promise<CodexSkillBridge> {
  return invoke('bridge_local_skill_to_codex', { path });
}

export async function deleteCodexSkill(path: string): Promise<void> {
  return invoke('delete_codex_skill', { path });
}

export async function readSupportingFile(path: string): Promise<string> {
  return invoke('read_supporting_file', { path });
}

import type { SupportingFile } from '../types';

export async function saveSupportingFile(
  skillPath: string,
  fileName: string,
  content: string
): Promise<SupportingFile> {
  return invoke('save_supporting_file', {
    skillPath,
    fileName,
    content,
  });
}

export async function deleteSupportingFile(path: string): Promise<void> {
  return invoke('delete_supporting_file', { path });
}

// Agent commands
export async function readAgent(path: string): Promise<AgentDetails> {
  return invoke('read_agent', { path });
}

export async function saveAgent(path: string, content: string): Promise<void> {
  return invoke('save_agent', { path, content });
}

export async function createAgent(
  name: string,
  scope: 'user' | 'project' | 'profile',
  projectPath?: string,
  profileId?: string
): Promise<AgentDetails> {
  return invoke('create_agent', {
    name,
    scope,
    projectPath,
    profileId,
  });
}

export async function deleteAgent(path: string): Promise<void> {
  return invoke('delete_agent', { path });
}

export async function moveAgent(
  path: string,
  targetScope: 'user' | 'project',
  projectPaths?: string[]
): Promise<AgentDetails> {
  return invoke('move_agent', {
    path,
    targetScope,
    projectPaths,
  });
}

export async function disableAgent(path: string): Promise<string> {
  return invoke('disable_agent', { path });
}

export async function enableAgent(path: string): Promise<string> {
  return invoke('enable_agent', { path });
}

export async function listDisabledAgents(projectPath?: string): Promise<AgentDetails[]> {
  // Only include projectPath if it's defined, otherwise Tauri may not deserialize None correctly
  if (projectPath) {
    return invoke('list_disabled_agents', { projectPath });
  }
  return invoke('list_disabled_agents', {});
}

// Command commands
export async function readCommand(path: string): Promise<CommandDetails> {
  return invoke('read_command', { path });
}

export async function saveCommand(path: string, content: string): Promise<void> {
  return invoke('save_command', { path, content });
}

export async function createCommand(
  name: string,
  scope: 'user' | 'project' | 'profile',
  projectPath?: string,
  profileId?: string
): Promise<CommandDetails> {
  return invoke('create_command', {
    name,
    scope,
    projectPath,
    profileId,
  });
}

export async function deleteCommand(path: string): Promise<void> {
  return invoke('delete_command', { path });
}

export async function moveCommand(
  path: string,
  targetScope: 'user' | 'project',
  projectPaths?: string[]
): Promise<CommandDetails> {
  return invoke('move_command', {
    path,
    targetScope,
    projectPaths,
  });
}

// Utility commands
export async function directoryExists(path: string): Promise<boolean> {
  return invoke('directory_exists', { path });
}

export async function getDirectoryInfo(path: string): Promise<DirectoryInfo> {
  return invoke('get_directory_info', { path });
}

export async function getHomeDir(): Promise<string> {
  return invoke('get_home_dir');
}

export async function listSubdirectories(path: string): Promise<DirectoryInfo[]> {
  return invoke('list_subdirectories', { path });
}

export async function getAppVersion(): Promise<string> {
  return invoke('get_app_version');
}

// Hook commands
export async function getUserHooks(): Promise<SettingsHooksConfig> {
  return invoke('get_user_hooks');
}

export async function getProjectHooks(projectPath: string): Promise<SettingsHooksConfig> {
  return invoke('get_project_hooks', { projectPath });
}

export async function getProfileHooks(profileId: string): Promise<SettingsHooksConfig> {
  return invoke('get_profile_hooks', { profileId });
}

export async function saveUserHooks(events: SettingsHookEvent[]): Promise<void> {
  return invoke('save_user_hooks', { events });
}

export async function saveProjectHooks(
  projectPath: string,
  events: SettingsHookEvent[]
): Promise<void> {
  return invoke('save_project_hooks', { projectPath, events });
}

export async function saveProfileHooks(
  profileId: string,
  events: SettingsHookEvent[]
): Promise<void> {
  return invoke('save_profile_hooks', { profileId, events });
}

export async function getHookEventTypes(): Promise<string[]> {
  return invoke('get_hook_event_types');
}

// Hook script info
export interface HookScriptInfo {
  path: string;
  content: string | null;
  exists: boolean;
  is_plugin_script: boolean;
  plugin_name: string | null;
}

export async function getHookScript(command: string): Promise<HookScriptInfo> {
  return invoke('get_hook_script', { command });
}

// Prompt commands (stored in ~/.tars/prompts/, not in Claude config)
import type { Prompt, PromptSummary } from '../types';

export async function listPrompts(): Promise<PromptSummary[]> {
  return invoke('list_prompts');
}

export async function readPrompt(id: string): Promise<Prompt> {
  return invoke('read_prompt', { id });
}

export async function createPrompt(title: string, content: string): Promise<Prompt> {
  return invoke('create_prompt', { title, content });
}

export async function updatePrompt(id: string, title: string, content: string): Promise<Prompt> {
  return invoke('update_prompt', { id, title, content });
}

export async function deletePrompt(id: string): Promise<void> {
  return invoke('delete_prompt', { id });
}

// Beacon commands (stored in ~/.tars/beacons/, not in Claude config)
import type { Beacon, BeaconSummary, BeaconType, BeaconLink } from '../types';

export async function listBeacons(): Promise<BeaconSummary[]> {
  return invoke('list_beacons');
}

export async function readBeacon(id: string): Promise<Beacon> {
  return invoke('read_beacon', { id });
}

export async function createBeacon(
  title: string,
  category: string | null,
  links: BeaconLink[],
  description: string | null,
  beaconType: BeaconType,
  tags: string[]
): Promise<Beacon> {
  return invoke('create_beacon', {
    title,
    category,
    links,
    description,
    beaconType,
    tags,
  });
}

export async function updateBeacon(
  id: string,
  title: string,
  category: string | null,
  links: BeaconLink[],
  description: string | null,
  beaconType: BeaconType,
  tags: string[]
): Promise<Beacon> {
  return invoke('update_beacon', {
    id,
    title,
    category,
    links,
    description,
    beaconType,
    tags,
  });
}

export async function deleteBeacon(id: string): Promise<void> {
  return invoke('delete_beacon', { id });
}

// Update commands
import type {
  ClaudeVersionInfo,
  CodexVersionInfo,
  GeminiVersionInfo,
  ChangelogResponse,
  PluginUpdatesResponse,
  TarsUpdateInfo,
  RuntimeStatus,
} from '../types';

export async function getInstalledClaudeVersion(): Promise<string | null> {
  return invoke('get_installed_claude_version');
}

export async function fetchClaudeChangelog(): Promise<ChangelogResponse> {
  return invoke('fetch_claude_changelog');
}

export async function fetchCodexChangelog(): Promise<ChangelogResponse> {
  return invoke('fetch_codex_changelog');
}

export async function fetchGeminiChangelog(): Promise<ChangelogResponse> {
  return invoke('fetch_gemini_changelog');
}

export async function fetchTarsChangelog(): Promise<ChangelogResponse> {
  return invoke('fetch_tars_changelog');
}

export async function getClaudeVersionInfo(): Promise<ClaudeVersionInfo> {
  return invoke('get_claude_version_info');
}

export async function getCodexVersionInfo(): Promise<CodexVersionInfo> {
  return invoke('get_codex_version_info');
}

export async function getGeminiVersionInfo(): Promise<GeminiVersionInfo> {
  return invoke('get_gemini_version_info');
}

export async function getRuntimeStatuses(): Promise<RuntimeStatus[]> {
  return invoke('get_runtime_statuses');
}

export async function checkPluginUpdates(): Promise<PluginUpdatesResponse> {
  return invoke('check_plugin_updates');
}

export interface RuntimeTargetResult {
  success: boolean;
  message: string;
}

export interface CodexPluginBridge {
  key: string;
  plugin_name: string;
  marketplace: string | null;
  scope: string;
  project_path: string | null;
  codex_skill_dirs: string[];
  skill_count: number;
  updated_at: string;
}

export interface CodexPluginBridgeOperationResult {
  key: string;
  plugin_name: string;
  success: boolean;
  message: string;
  skill_count: number;
}

export interface CodexPluginBridgeSyncResponse {
  results: CodexPluginBridgeOperationResult[];
}

export async function listCodexPluginBridges(): Promise<CodexPluginBridge[]> {
  return invoke('list_codex_plugin_bridges');
}

export async function bridgeClaudePluginToCodex(
  pluginName: string,
  marketplace: string | null,
  scope: string,
  projectPath?: string | null
): Promise<CodexPluginBridge> {
  return invoke('bridge_claude_plugin_to_codex', {
    pluginName,
    marketplace,
    scope,
    projectPath,
  });
}

export async function syncCodexPluginBridges(): Promise<CodexPluginBridgeSyncResponse> {
  return invoke('sync_codex_plugin_bridges');
}

export async function installPlugin(
  plugin: string,
  scope: string,
  projectPath?: string | null
): Promise<void> {
  return invoke('plugin_install', { plugin, scope, projectPath });
}

export async function updatePlugin(
  plugin: string,
  scope: string,
  projectPath?: string | null
): Promise<void> {
  return invoke('plugin_update', { plugin, scope, projectPath });
}

// Track plugin versions and return when each actually changed
// Returns a map of plugin_key -> version_changed_at (ISO 8601)
export async function trackPluginVersions(
  plugins: [string, string][] // Array of [plugin_key, current_version]
): Promise<Record<string, string>> {
  return invoke('track_plugin_versions', { plugins });
}

// TARS app update commands
export async function checkTarsUpdate(): Promise<TarsUpdateInfo> {
  return invoke('check_tars_update');
}

export async function installTarsUpdate(): Promise<void> {
  return invoke('install_tars_update');
}

export async function getTarsVersion(): Promise<string> {
  return invoke('get_tars_version');
}

// Platform info
export interface PlatformInfo {
  os: string;
  arch: string;
  display: string;
}

export async function getPlatformInfo(): Promise<PlatformInfo> {
  return invoke('get_platform_info');
}

// Claude Code usage stats
import type {
  ClaudeUsageStats,
  ProfileUpdateCheck,
  PluginAssignResult,
  SourceMode,
  ProjectMetadata,
  ProjectSecretsResponse,
  SecretSummary,
  SecretResponse,
  SecretInput,
} from '../types';

export async function getClaudeUsageStats(): Promise<ClaudeUsageStats> {
  return invoke('get_claude_usage_stats');
}

// Profile update detection
export async function checkProfileUpdates(profileId: string): Promise<ProfileUpdateCheck> {
  return invoke('check_profile_updates', { profileId });
}

export async function pullToolUpdate(profileId: string, toolName: string): Promise<void> {
  return invoke('pull_tool_update', { profileId, toolName });
}

export async function setToolSourceMode(
  profileId: string,
  toolName: string,
  mode: SourceMode
): Promise<void> {
  return invoke('set_tool_source_mode', { profileId, toolName, mode });
}

// Plugin-based profile assignment
export async function assignProfileAsPlugin(
  projectId: string,
  profileId: string
): Promise<PluginAssignResult> {
  return invoke('assign_profile_as_plugin', { projectId, profileId });
}

export async function unassignProfilePlugin(projectId: string): Promise<void> {
  return invoke('unassign_profile_plugin', { projectId });
}

// Install profile plugin to a specific project
export async function installProfileToProject(
  profileId: string,
  projectId: string
): Promise<PluginAssignResult> {
  return invoke('install_profile_to_project', { profileId, projectId });
}

// Install profile plugin globally (user scope)
export async function installProfileToUser(profileId: string): Promise<PluginAssignResult> {
  return invoke('install_profile_to_user', { profileId });
}

// Uninstall profile plugin from user scope
export async function uninstallProfileFromUser(profileId: string): Promise<void> {
  return invoke('uninstall_profile_from_user', { profileId });
}

// Project metadata commands
export async function getProjectMetadata(projectId: string): Promise<ProjectMetadata | null> {
  return invoke('get_project_metadata', { projectId });
}

export async function saveProjectMetadata(
  projectId: string,
  metadata: ProjectMetadata
): Promise<void> {
  return invoke('save_project_metadata', { projectId, metadata });
}

export async function getProjectCategories(): Promise<Record<string, string>> {
  return invoke('get_project_categories');
}

export async function fetchGithubDescription(githubUrl: string): Promise<string | null> {
  return invoke('fetch_github_description', { githubUrl });
}

// Project secrets commands (1Password: the project's Secure Note, section `tars`)
export async function listProjectSecrets(projectId: string): Promise<ProjectSecretsResponse> {
  return invoke('list_project_secrets', { projectId });
}

/** Reveal one secret's values (explicit, per secret). */
export async function getProjectSecret(
  projectId: string,
  secretId: string
): Promise<SecretResponse> {
  return invoke('get_project_secret', { projectId, secretId });
}

export async function saveProjectSecret(
  projectId: string,
  input: SecretInput
): Promise<SecretSummary> {
  return invoke('save_project_secret', { projectId, input });
}

export async function updateProjectSecret(
  projectId: string,
  secretId: string,
  input: SecretInput
): Promise<SecretSummary> {
  return invoke('update_project_secret', { projectId, secretId, input });
}

export async function deleteProjectSecret(projectId: string, secretId: string): Promise<boolean> {
  return invoke('delete_project_secret', { projectId, secretId });
}

// API keys: 1Password provider items (API Credential, tag provider:<slug>)
export type ProviderId =
  | 'openai'
  | 'anthropic'
  | 'gemini'
  | 'deepseek'
  | 'brave-search'
  | 'elevenlabs'
  | 'groq'
  | 'mistral'
  | 'xai'
  | 'openrouter'
  | 'perplexity';

export interface ProviderMetadata {
  id: ProviderId;
  display_name: string;
  docs_url: string;
  key_format_hint: string;
  supports_models: boolean;
  supports_balance: boolean;
}

export interface ApiKeySummary {
  /** 1Password item id. */
  id: string;
  /** The TARS provider (validate / models / balance) when TARS knows it; null for others. */
  provider_id: ProviderId | null;
  /** env2op provider slug from the item's provider: tag. */
  provider_slug: string;
  /** Title before " · ". */
  provider_name: string;
  /** Title after " · ". */
  label: string;
  title: string;
  /** Repos from the item's repo: tags. */
  repos: string[];
  /** op://Dev/<id>/credential */
  reference: string;
  last_validated_at: string | null;
  last_valid: boolean | null;
  balance: unknown | null;
  created_at: string;
  updated_at: string;
}

export interface ApiKeyInput {
  provider_id: ProviderId;
  label: string;
  key: string;
}

/** A template line that points at a 1Password item. */
export interface TemplateUse {
  repo: string;
  path: string;
  relative_path: string;
  variable: string;
  field: string;
}

/** Where an item is used. */
export interface ItemUsage {
  repos: string[];
  templates: TemplateUse[];
  uranus_services: string[];
}

export interface ValidationResult {
  valid: boolean;
  message: string | null;
  /**
   * True when the provider exposes no auth-check endpoint (e.g. Perplexity):
   * no remote validation ran and `last_valid` was not touched. Absent
   * (undefined) on the wire when false.
   */
  unverifiable?: boolean;
}

export async function listProviders(): Promise<ProviderMetadata[]> {
  return invoke('list_providers');
}

/** Create `<Provider> · <label>` in 1Password. Refuses duplicate titles and values. */
export async function addApiKey(input: ApiKeyInput): Promise<ApiKeySummary> {
  return invoke('add_api_key', { input });
}

export async function listApiKeys(): Promise<ApiKeySummary[]> {
  return invoke('list_api_keys');
}

/** Repos, templates and Uranus services that use a key. */
export async function apiKeyUsage(id: string): Promise<ItemUsage> {
  return invoke('api_key_usage', { id });
}

/** Replace the key's value in place; returns where it is used. */
export async function rotateApiKey(id: string, key: string): Promise<ItemUsage> {
  return invoke('rotate_api_key', { id, key });
}

/** Archive the item. Fails (with the list of users) while any template or Uranus doc references it. */
export async function deleteApiKey(id: string): Promise<void> {
  return invoke('delete_api_key', { id });
}

export async function validateApiKey(id: string): Promise<ValidationResult> {
  return invoke('validate_api_key', { id });
}

export async function refreshModels(providerId: ProviderId): Promise<number> {
  return invoke('refresh_models', { providerId });
}

/** Read the value for reveal / copy. */
export async function revealApiKey(id: string): Promise<string> {
  return invoke('reveal_api_key', { id });
}

// 1Password status
export type OpStatus =
  | { state: 'unlocked' }
  | { state: 'locked'; message: string }
  | { state: 'unknown' }
  | { state: 'missing' };

/** Status from the last op call; never prompts. */
export async function opStatus(): Promise<OpStatus> {
  return invoke('op_status');
}

/** Make an authorized call (Touch ID when needed) and return the status. */
export async function opConnect(): Promise<OpStatus> {
  return invoke('op_connect');
}

/** Errors from op start with these prefixes. */
export function isOpLocked(err: unknown): boolean {
  return String(err).includes('op-locked:');
}

export function isOpMissing(err: unknown): boolean {
  return String(err).includes('op-missing:');
}

// One-time move of TARS's own encrypted secrets into 1Password
export interface LegacyCounts {
  api_keys: number;
  project_secrets: number;
  developer_credentials: number;
}

export interface MigrationStep {
  created: number;
  linked: number;
  cleared: number;
}

export interface MigrationReport {
  api_keys: MigrationStep;
  project_secrets: MigrationStep;
  developer_credentials: MigrationStep;
  /** Rows that could not be moved, by name (never value). */
  errors: string[];
  remaining: LegacyCounts;
}

export async function legacySecretsStatus(): Promise<LegacyCounts> {
  return invoke('legacy_secrets_status');
}

export async function migrateSecretsTo1Password(): Promise<MigrationReport> {
  return invoke('migrate_secrets_to_1password');
}

/** Delete the old keychain master key; refused while ciphertext remains. */
export async function deleteLegacyMasterKey(): Promise<boolean> {
  return invoke('delete_legacy_master_key');
}

// Project env templates (env.op, dev.vars.op, ...)
export type EnvRowKind =
  | 'provider_key'
  | 'project_value'
  | 'other_item'
  | 'empty_literal'
  | 'literal';

export interface EnvRow {
  line: number;
  variable: string;
  kind: EnvRowKind;
  literal: string | null;
  reference: string | null;
  item_id: string | null;
  item_title: string | null;
  /** [section/]field */
  field: string | null;
  /** Whether the reference resolves (null for literals). */
  resolves: boolean | null;
  problem: string | null;
}

export interface EnvTemplate {
  path: string;
  relative_path: string;
  run_command: string;
  rows: EnvRow[];
}

export interface ProjectEnv {
  repo: string;
  project_path: string;
  project_item_id: string | null;
  templates: EnvTemplate[];
}

/** One edit to a template (`template` is relative to the project). */
export type EnvChange =
  | { action: 'edit_value'; template: string; variable: string; value: string }
  | { action: 'repoint'; template: string; variable: string; item_id: string; field: string }
  | { action: 'add_variable'; template: string; variable: string; value: string }
  | { action: 'remove_variable'; template: string; variable: string };

export interface EnvPreview {
  relative_path: string;
  /** Unified diff ('+', '-', ' ' prefixed lines); empty when the template doesn't change. */
  diff: string;
  vault_changes: string[];
  affected: string[];
}

export interface EnvApplyResult {
  preview: EnvPreview;
  /** Undo with rollback(backup_id, project_path). */
  backup_id: string | null;
  warnings: string[];
}

export interface RepointTarget {
  id: string;
  title: string;
  category: string;
}

export async function getProjectEnv(projectId: string): Promise<ProjectEnv> {
  return invoke('project_env', { projectId });
}

export async function previewProjectEnvChange(
  projectId: string,
  change: EnvChange
): Promise<EnvPreview> {
  return invoke('preview_project_env_change', { projectId, change });
}

export async function applyProjectEnvChange(
  projectId: string,
  change: EnvChange
): Promise<EnvApplyResult> {
  return invoke('apply_project_env_change', { projectId, change });
}

export async function listRepointTargets(): Promise<RepointTarget[]> {
  return invoke('list_repoint_targets');
}

// Importing a project's .env files into 1Password (env2op's layout)
export interface EnvFileStatus {
  relative_path: string;
  /** The template an import writes, relative to the project. */
  template: string;
  template_exists: boolean;
  is_symlink: boolean;
  keys: number;
  /** Why the strict parser refused it (line numbers and key names only). */
  errors: string[];
  cross_checked: boolean;
}

export interface ImportPlanSummary {
  providers: { title: string; vault: string; existing: boolean; uses: string[] }[];
  projects: {
    repo: string;
    existing: boolean;
    sections: { label: string; fields: number }[];
  }[];
  private_keys: string[];
  unmapped_api_keys: string[];
  keep: string[];
  refused: { file: string; errors: string[] }[];
  not_cross_checked: string[];
  files_ok: number;
}

export interface ImportReport {
  /** Progress lines: names, ids, titles; never values. */
  log: string[];
  templates: string[];
  quarantined: string[];
}

export async function getProjectEnvFiles(projectId: string): Promise<EnvFileStatus[]> {
  return invoke('project_env_files', { projectId });
}

/** What importing these files (paths relative to the project) would create. Changes nothing. */
export async function planProjectEnvImport(
  projectId: string,
  files: string[]
): Promise<ImportPlanSummary> {
  return invoke('plan_project_env_import', { projectId, files });
}

/** Create the items, write and verify templates; with quarantine, move originals to ~/.secrets-quarantine. */
export async function applyProjectEnvImport(
  projectId: string,
  files: string[],
  quarantine: boolean
): Promise<ImportReport> {
  return invoke('apply_project_env_import', { projectId, files, quarantine });
}

// Uranus services (box .env as a 1Password Document)
export interface UranusService {
  name: string;
  doc_id: string;
  title: string;
  updated_at: string | null;
  imported: string;
}

export interface ReferencedItem {
  id: string;
  title: string | null;
}

export interface DeployResult {
  success: boolean;
  exit_code: number | null;
}

/** Payload of the 'uranus-deploy' event. */
export interface DeployLine {
  name: string;
  stream: 'stdout' | 'stderr';
  line: string;
}

export async function listUranusServices(): Promise<UranusService[]> {
  return invoke('list_uranus_services');
}

/** Service name -> provider items its document references. Reads changed documents. */
export async function uranusReferences(): Promise<Record<string, ReferencedItem[]>> {
  return invoke('uranus_references');
}

export interface UranusEnvVariable {
  variable: string;
  line: number;
  kind: 'reference' | 'value' | 'empty';
  item_id: string | null;
  item_title: string | null;
}

/** The variables in a service's .env, names only. */
export async function uranusEnvVariables(name: string): Promise<UranusEnvVariable[]> {
  return invoke('uranus_env_variables', { name });
}

/** The document's text (values visible). */
export async function revealUranusEnv(name: string): Promise<string> {
  return invoke('reveal_uranus_env', { name });
}

export async function saveUranusEnv(name: string, content: string): Promise<void> {
  return invoke('save_uranus_env', { name, content });
}

/** Runs `deploy --up <name>`; output arrives as 'uranus-deploy' events. */
export async function deployUranusEnv(name: string): Promise<DeployResult> {
  return invoke('deploy_uranus_env', { name });
}

export interface CachedModel {
  provider_id: ProviderId;
  model_id: string;
  display_name: string | null;
  context_window: number | null;
  input_price: number | null;
  output_price: number | null;
  fetched_at: string;
}

export async function listProviderModels(providerId: ProviderId): Promise<CachedModel[]> {
  return invoke('list_provider_models', { providerId });
}

// Pricing commands
export interface PricingMetadata {
  last_refresh_at: string | null;
  last_error: string | null;
  last_error_at: string | null;
}

export async function refreshPricing(): Promise<number> {
  return invoke('refresh_pricing');
}

export async function getPricingMetadata(): Promise<PricingMetadata> {
  return invoke('get_pricing_metadata');
}

// Developer account / release infrastructure commands
export async function listDeveloperCredentials(): Promise<DeveloperCredentialSummary[]> {
  return invoke('list_developer_credentials');
}

export async function readDeveloperCredentialFile(path: string): Promise<DeveloperCredentialFile> {
  return invoke('read_developer_credential_file', { path });
}

export async function addDeveloperCredential(input: DeveloperCredentialInput): Promise<number> {
  return invoke('add_developer_credential', { input });
}

export async function updateDeveloperCredential(
  id: number,
  input: DeveloperCredentialInput
): Promise<boolean> {
  return invoke('update_developer_credential', { id, input });
}

export async function deleteDeveloperCredential(id: number): Promise<boolean> {
  return invoke('delete_developer_credential', { id });
}

export async function revealDeveloperCredential(id: number): Promise<string> {
  return invoke('reveal_developer_credential', { id });
}

export async function materializeDeveloperCredentialFile(
  id: number
): Promise<MaterializedCredentialFile> {
  return invoke('materialize_developer_credential_file', { id });
}

export async function deleteMaterializedDeveloperCredentialFile(path: string): Promise<boolean> {
  return invoke('delete_materialized_developer_credential_file', { path });
}

export async function listAppTargets(): Promise<AppTarget[]> {
  return invoke('list_app_targets');
}

export async function addAppTarget(input: AppTargetInput): Promise<number> {
  return invoke('add_app_target', { input });
}

export async function updateAppTarget(id: number, input: AppTargetInput): Promise<boolean> {
  return invoke('update_app_target', { id, input });
}

export async function deleteAppTarget(id: number): Promise<boolean> {
  return invoke('delete_app_target', { id });
}

export async function listAppTargetCredentials(
  appTargetId: number
): Promise<AppTargetCredential[]> {
  return invoke('list_app_target_credentials', { appTargetId });
}

export async function linkAppTargetCredential(
  appTargetId: number,
  credentialId: number,
  role: string
): Promise<void> {
  return invoke('link_app_target_credential', { appTargetId, credentialId, role });
}

export async function unlinkAppTargetCredential(
  appTargetId: number,
  credentialId: number,
  role: string
): Promise<boolean> {
  return invoke('unlink_app_target_credential', { appTargetId, credentialId, role });
}

export async function listDeveloperCommands(): Promise<DeveloperCommandPreset[]> {
  return invoke('list_developer_commands');
}

export async function addDeveloperCommand(input: DeveloperCommandInput): Promise<number> {
  return invoke('add_developer_command', { input });
}

export async function updateDeveloperCommand(
  id: number,
  input: DeveloperCommandInput
): Promise<boolean> {
  return invoke('update_developer_command', { id, input });
}

export async function deleteDeveloperCommand(id: number): Promise<boolean> {
  return invoke('delete_developer_command', { id });
}

// Skill library (cross-agent) commands

export interface SkillSource {
  id: number;
  path: string;
  label: string | null;
  created_at: string;
  updated_at: string;
}

export interface SkillDeployment {
  id: number;
  skill_name: string;
  source_path: string;
  agent: string;
  scope: string;
  project_id: string | null;
  link_path: string;
  link_kind: string;
  sha256: string | null;
  created_at: string;
  updated_at: string;
}

export interface CatalogSkill {
  name: string;
  description: string;
  source_dir: string;
  sha256: string;
}

export type SkillCellStatus = 'on' | 'off' | 'adopted' | 'collision' | 'plugin' | 'resident';

// Muting middle-state. null == fully visible ('on'); the others mirror Claude
// `skillOverrides`. Only settable on Claude standalone skills where supported.
export type SkillMuteState = 'name-only' | 'user-invocable-only' | 'off';

export interface SkillCell {
  status: SkillCellStatus;
  deployed: boolean;
  tracked: boolean;
  linkKind: string | null;
  deploymentId: number | null;
  linkPath: string;
  // Providing plugin id when status === 'plugin'.
  pluginId: string | null;
  // Copy deploy whose on-disk source no longer matches the deploy-time hash.
  drifted: boolean;
  // null/'on' = visible; otherwise a mute state written to settings.json.
  muteState: SkillMuteState | null;
  // Whether this cell can be muted on the installed agent build.
  muteSupported: boolean;
}

export interface SkillMatrixRow {
  name: string;
  description: string;
  sourceDir: string;
  claude: SkillCell;
  codex: SkillCell;
}

export interface SkillGroup {
  kind: 'library' | 'plugin' | 'source' | 'resident';
  label: string;
  pluginId: string | null;
  // Marketplace behind a plugin group; forms the `id@marketplace` enabledPlugins key.
  pluginMarketplace: string | null;
  // Whether this plugin is disabled for the current project via enabledPlugins.
  pluginDisabledHere: boolean;
  sourceRoot: string | null;
  // True when the source dir is itself a single skill (not a folder of skills).
  singleSkill: boolean;
  skills: SkillMatrixRow[];
}

export type SkillAgent = 'claude' | 'codex';
export type SkillScope = 'user' | 'project';
export type SkillLinkKind = 'symlink' | 'copy';

export interface DeploySkillInput {
  skillName: string;
  sourceDir: string;
  agent: SkillAgent;
  scope: SkillScope;
  projectId: string | null;
  linkKind: SkillLinkKind;
}

export async function listSkillSources(): Promise<SkillSource[]> {
  return invoke('list_skill_sources');
}

export async function addSkillSource(path: string, label?: string): Promise<SkillSource> {
  return invoke('add_skill_source', { path, label: label ?? null });
}

export async function removeSkillSource(id: number): Promise<boolean> {
  return invoke('remove_skill_source', { id });
}

export async function scanSkillLibrary(): Promise<CatalogSkill[]> {
  return invoke('scan_skill_library');
}

export async function deploySkill(input: DeploySkillInput): Promise<SkillDeployment> {
  return invoke('deploy_skill', { input });
}

export async function undeploySkill(id: number): Promise<boolean> {
  return invoke('undeploy_skill', { id });
}

export async function getProjectSkillMatrix(projectId: string | null): Promise<SkillGroup[]> {
  return invoke('get_project_skill_matrix', { projectId });
}

// What an install into ~/.agents/skills did: bundles copied in, and bundles
// skipped because a same-named skill already exists (never overwritten).
export interface SkillInstallReport {
  installed: string[];
  skipped: string[];
}

// Copy the skill bundle(s) in a local folder into ~/.agents/skills.
export async function importSkillFolder(path: string): Promise<SkillInstallReport> {
  return invoke('import_skill_folder', { path });
}

// Shallow-clone an https git repo (optionally /tree/<ref>/<subpath>) and
// install every skill bundle found into ~/.agents/skills.
export async function installSkillFromGit(url: string): Promise<SkillInstallReport> {
  return invoke('install_skill_from_git', { url });
}

// Move a resident skill from an agent's own dir into ~/.agents/skills,
// leaving a symlink behind. Returns the new library path.
export async function adoptSkill(sourceDir: string): Promise<string> {
  return invoke('adopt_skill', { sourceDir });
}

// Set (or clear, with null) a Claude standalone skill's mute state via
// skillOverrides in the deployment's scope settings.json.
export async function setSkillMute(
  deploymentId: number,
  muteState: SkillMuteState | null
): Promise<void> {
  return invoke('set_skill_mute', { deploymentId, muteState });
}

// Re-copy a drifted copy deployment from its source, refreshing the hash.
export async function resyncSkillDeployment(deploymentId: number): Promise<boolean> {
  return invoke('resync_skill_deployment', { deploymentId });
}

// Enable/disable a whole plugin for a project via enabledPlugins (the only
// per-project lever for plugin-provided skills).
export async function setProjectPluginEnabled(
  projectId: string,
  pluginKey: string,
  enabled: boolean
): Promise<void> {
  return invoke('set_project_plugin_enabled', { projectId, pluginKey, enabled });
}
