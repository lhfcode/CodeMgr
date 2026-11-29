import { invoke } from "@tauri-apps/api/core";

export type Vcs = "git" | "svn";

export interface Project {
  name: string;
  path: string;
  vcs: Vcs;
  group: string;
}

export interface FileChange {
  path: string;
  status: string;
  staged: boolean;
  conflict: boolean;
}

export interface RepoStatus {
  vcs: string;
  branch: string;
  ahead: number;
  behind: number;
  changes: FileChange[];
  conflict_count: number;
  clean: boolean;
  error?: string | null;
}

export interface LogEntry {
  hash: string;
  author: string;
  date: string;
  message: string;
}

export interface DiffResult {
  file: string;
  text: string;
  untracked: boolean;
  full_content?: string | null;
}

export interface ConflictBlock {
  start_line: number;
  end_line: number;
  ours: string[];
  theirs: string[];
}

export interface ConflictFile {
  path: string;
  blocks: ConflictBlock[];
}

export interface BlockChoice {
  start_line: number;
  choice: "ours" | "theirs" | "both";
}

export interface AppSettings {
  svn_path: string | null;
  vscode_path: string | null;
  scan_depth: number;
  auto_refresh_secs: number;
  auto_check_update: boolean;
}

export interface OpResult {
  ok: boolean;
  output: string;
  has_conflict: boolean;
}

export interface ScanHit {
  name: string;
  path: string;
  vcs: string;
}

export interface ToolsInfo {
  svn_path: string | null;
  vscode_path: string | null;
}

export interface DataInfo {
  path: string;
  mode: "portable" | "default";
}

// ---------- 包装调用 ----------

export const api = {
  loadProjects: () => invoke<Project[]>("load_projects"),
  saveProjects: (projects: Project[]) =>
    invoke<void>("save_projects", { projects }),
  loadSettings: () => invoke<AppSettings>("load_settings"),
  saveSettings: (settings: AppSettings) =>
    invoke<void>("save_settings", { newSettings: settings }),
  detectVcs: (path: string) => invoke<string | null>("detect_vcs", { path }),
  scanRepositories: (root: string, depth: number) =>
    invoke<ScanHit[]>("scan_repositories", { root, depth }),
  getStatus: (path: string, vcs: string) =>
    invoke<RepoStatus>("get_status", { path, vcs }),
  getDiff: (path: string, vcs: string, file: string, untracked: boolean) =>
    invoke<DiffResult>("get_diff", { path, vcs, file, untracked }),
  getLog: (path: string, vcs: string, limit: number) =>
    invoke<LogEntry[]>("get_log", { path, vcs, limit }),
  getConflict: (path: string, file: string) =>
    invoke<ConflictFile>("get_conflict", { path, file }),
  resolveBlocks: (path: string, file: string, resolutions: BlockChoice[]) =>
    invoke<void>("resolve_blocks", { path, file, resolutions }),
  stageFiles: (path: string, vcs: string, files: string[]) =>
    invoke<string>("stage_files", { path, vcs, files }),
  unstageFiles: (path: string, vcs: string, files: string[]) =>
    invoke<string>("unstage_files", { path, vcs, files }),
  commit: (path: string, vcs: string, message: string, files: string[]) =>
    invoke<OpResult>("commit", { path, vcs, message, files }),
  push: (path: string, vcs: string) =>
    invoke<OpResult>("push", { path, vcs }),
  pull: (path: string, vcs: string) =>
    invoke<OpResult>("pull", { path, vcs }),
  checkRemoteSvn: (path: string) =>
    invoke<OpResult>("check_remote_svn", { path }),
  markResolved: (path: string, vcs: string, files: string[]) =>
    invoke<string>("mark_resolved", { path, vcs, files }),
  openIn: (path: string, target: string) =>
    invoke<void>("open_in", { path, target }),
  openRepoHome: (path: string, vcs: string) =>
    invoke<void>("open_repo_home", { path, vcs }),
  getRemoteUrl: (path: string, vcs: string) =>
    invoke<string>("get_remote_url", { path, vcs }),
  detectTools: () => invoke<ToolsInfo>("detect_tools"),
  getDataInfo: () => invoke<DataInfo>("get_data_info"),
};
