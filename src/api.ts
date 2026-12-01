import { invoke } from "@tauri-apps/api/core";

export type Vcs = "git" | "svn";

export interface Project {
  name: string;
  path: string;
  vcs: Vcs;
  group: string;
  alias: string;
  color: string;
  auto_update: boolean;
}

export interface FileChange {
  path: string;
  status: string;
  staged: boolean;
  conflict: boolean;
  /** "" | text | binary | deleted | delete_modify */
  conflict_kind: string;
  /** 文本冲突块数（text 类型有效） */
  conflict_blocks: number | null;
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
  /** 上次拉取毫秒时间戳 */
  last_fetched: number | null;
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

/** 双栏对比的一行：左右两侧按行对齐 */
export interface CompareRow {
  /** 本地候选文件中的 1-based 行号（null = 该侧无对应行） */
  local: number | null;
  /** 传入候选文件中的 1-based 行号（null = 该侧无对应行） */
  remote: number | null;
  /** 所属冲突块的 start_line（与 ConflictBlock.start_line 一致）；null = 两侧相同的上下文行 */
  block: number | null;
}

/** 冲突文件的双栏对比数据（后端 build_compare 生成） */
export interface ConflictCompare {
  /** 本地候选全文（所有冲突块取本地） */
  local: string[];
  /** 传入候选全文（所有冲突块取传入） */
  remote: string[];
  /** 对齐后的行 */
  rows: CompareRow[];
}

export interface ConflictFile {
  path: string;
  blocks: ConflictBlock[];
  compare: ConflictCompare;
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
  auto_update_interval_mins: number;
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

export interface DetectedVcs {
  vcs: string;
  root: string;
}

export interface ToolsInfo {
  svn_path: string | null;
  vscode_path: string | null;
}

export interface BranchInfo {
  name: string;
  last_commit: string;
}

export interface Diagnosis {
  size_mb: number;
  last_commit_date: string | null;
  inactive_branches: BranchInfo[];
  duplicate_branches: string[];
}

export interface AutoResolveDecision {
  start_line: number;
  choice: string;
  reason: string;
}

export interface AutoResolveFileResult {
  file: string;
  total_blocks: number;
  resolved_blocks: number;
  skipped: boolean;
  skip_reason: string;
  decisions: AutoResolveDecision[];
}

export interface UpdateLogEntry {
  time: string;
  kind: "manual" | "auto";
  project: string;
  path: string;
  ok: boolean;
  has_conflict: boolean;
  summary: string;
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
  detectVcs: (path: string) => invoke<DetectedVcs | null>("detect_vcs", { path }),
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
  openExternal: (url: string) => invoke<void>("open_external", { url }),
  getRemoteUrl: (path: string, vcs: string) =>
    invoke<string>("get_remote_url", { path, vcs }),
  detectTools: () => invoke<ToolsInfo>("detect_tools"),
  getDataInfo: () => invoke<DataInfo>("get_data_info"),
  predictPullConflicts: (path: string, vcs: string) =>
    invoke<string[]>("predict_pull_conflicts", { path, vcs }),
  autoResolveConflicts: (path: string, vcs: string, files: string[]) =>
    invoke<AutoResolveFileResult[]>("auto_resolve_conflicts", {
      path,
      vcs,
      files,
    }),
  resolveManualSide: (
    path: string,
    vcs: string,
    file: string,
    side: "ours" | "theirs",
    kind: string,
  ) => invoke<string>("resolve_manual_side", { path, vcs, file, side, kind }),
  unresolveConflict: (path: string, vcs: string, file: string) =>
    invoke<string>("unresolve_conflict", { path, vcs, file }),
  diagnose: (path: string, vcs: string) =>
    invoke<Diagnosis>("diagnose", { path, vcs }),
  undoLastCommit: (path: string, vcs: string) =>
    invoke<string>("undo_last_commit", { path, vcs }),
  getAutoLog: () => invoke<UpdateLogEntry[]>("get_auto_log"),
  appendAutoLog: (entry: UpdateLogEntry) =>
    invoke<void>("append_auto_log", { entry }),
};
