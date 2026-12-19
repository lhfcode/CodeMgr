use serde::{Deserialize, Serialize};

/// 项目条目（以 path 作为唯一标识）
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Project {
    pub name: String,
    pub path: String,
    /// "git" | "svn"
    pub vcs: String,
    /// 分组名，空字符串表示默认分组
    #[serde(default)]
    pub group: String,
    /// 显示别名（重名仓库消歧）
    #[serde(default)]
    pub alias: String,
    /// 列表色点颜色（空 = 无色标）
    #[serde(default)]
    pub color: String,
    /// 参与定时自动更新
    #[serde(default)]
    pub auto_update: bool,
}

/// 单个文件的变更信息
#[derive(Debug, Clone, Serialize, Default)]
pub struct FileChange {
    pub path: String,
    /// modified / added / deleted / renamed / untracked / conflict / replaced
    pub status: String,
    /// 是否已暂存（git 专用；svn 恒为 false）
    pub staged: bool,
    pub conflict: bool,
    /// 冲突类型："" = 非冲突；"text" = 文本冲突（有标记）；
    /// "binary" = 二进制冲突；"deleted" = 双方删除；"delete_modify" = 一侧删一侧改
    #[serde(default)]
    pub conflict_kind: String,
    /// 文本冲突块数（git 由 diff --check 统计；text 类型有效）
    #[serde(default)]
    pub conflict_blocks: Option<u32>,
}

/// 仓库状态
#[derive(Debug, Clone, Serialize, Default)]
pub struct RepoStatus {
    pub vcs: String,
    /// git: 分支名；svn: "rN · url末段"
    pub branch: String,
    pub ahead: i32,
    pub behind: i32,
    pub changes: Vec<FileChange>,
    pub conflict_count: usize,
    pub clean: bool,
    pub error: Option<String>,
    /// 上次成功拉取/更新的毫秒时间戳（null = 无记录）
    #[serde(default)]
    pub last_fetched: Option<i64>,
    pub last_fetched_error: Option<String>,
}

/// 提交历史条目
#[derive(Debug, Clone, Serialize)]
pub struct LogEntry {
    pub hash: String,
    pub author: String,
    pub date: String,
    pub message: String,
}

/// 单文件 diff
#[derive(Debug, Clone, Serialize)]
pub struct DiffResult {
    pub file: String,
    /// unified diff 文本；untracked 时为空
    pub text: String,
    /// 未跟踪文件：有限预览按新增展示
    pub untracked: bool,
    pub full_content: Option<String>,
    /// 源文件前缀或命令输出被截断，并非完整差异。
    pub truncated: bool,
}

/// 一个冲突块
#[derive(Debug, Clone, Serialize)]
pub struct ConflictBlock {
    /// 1-based 起始行（<<<<<<< 所在行）
    pub start_line: usize,
    /// 1-based 结束行（>>>>>>> 所在行）
    pub end_line: usize,
    pub ours: Vec<String>,
    pub theirs: Vec<String>,
}

/// 冲突文件解析结果
#[derive(Debug, Clone, Serialize)]
pub struct ConflictFile {
    pub path: String,
    pub blocks: Vec<ConflictBlock>,
    /// 双栏对比数据（左=本地候选，右=传入候选）
    pub compare: ConflictCompare,
    /// 打开预览时的原始文本，保留换行与末尾字节。
    pub snapshot: String,
}

/// 双栏对比的一行：左右两侧按行对齐
#[derive(Debug, Clone, Serialize)]
pub struct CompareRow {
    /// 本地候选文件中的 1-based 行号（None = 该侧无对应行，前端画占位）
    pub local: Option<usize>,
    /// 传入候选文件中的 1-based 行号（None = 该侧无对应行）
    pub remote: Option<usize>,
    /// 所属冲突块的 start_line（与 ConflictBlock.start_line 一致，前端用它关联 choices）；None = 两侧相同的上下文行
    pub block: Option<usize>,
}

/// 冲突文件的双栏对比数据
#[derive(Debug, Clone, Serialize, Default)]
pub struct ConflictCompare {
    /// 本地候选全文（所有冲突块取本地）
    pub local: Vec<String>,
    /// 传入候选全文（所有冲突块取传入）
    pub remote: Vec<String>,
    /// 对齐后的行
    pub rows: Vec<CompareRow>,
}

/// 冲突块解决选择
#[derive(Debug, Clone, Deserialize)]
pub struct BlockChoice {
    pub start_line: usize,
    /// "ours" | "theirs" | "both"
    pub choice: String,
}

/// 应用设置
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Settings {
    pub svn_path: Option<String>,
    pub vscode_path: Option<String>,
    pub scan_depth: u32,
    /// 自动刷新间隔秒数，0 表示关闭
    pub auto_refresh_secs: u32,
    /// 启动时自动检查更新
    #[serde(default = "default_true")]
    pub auto_check_update: bool,
    /// 定时自动拉取间隔（分钟），0 = 关闭
    #[serde(default)]
    pub auto_update_interval_mins: u32,
}

fn default_true() -> bool {
    true
}

impl Default for Settings {
    fn default() -> Self {
        Settings {
            svn_path: None,
            vscode_path: None,
            scan_depth: 3,
            auto_refresh_secs: 0,
            auto_check_update: true,
            auto_update_interval_mins: 0,
        }
    }
}

/// 扫描到的仓库
#[derive(Debug, Clone, Serialize)]
pub struct ScanHit {
    pub name: String,
    pub path: String,
    pub vcs: String,
}

/// detect_vcs 的探测结果：类型 + 仓库根路径
#[derive(Debug, Clone, Serialize)]
pub struct DetectedVcs {
    pub vcs: String,
    pub root: String,
}

/// 命令执行结果（用于更新/提交等操作的输出展示）
#[derive(Debug, Clone, Serialize)]
pub struct OpResult {
    pub ok: bool,
    pub output: String,
    /// 更新/提交后是否出现冲突
    pub has_conflict: bool,
}

#[derive(Debug, serde::Serialize)]
pub struct PullResult {
    #[serde(flatten)]
    pub operation: OpResult,
    pub record_warning: Option<String>,
}

/// 仅在 Git 提交成功后返回实际生成的提交 ID，用于精确撤销。
#[derive(Debug, Serialize)]
pub struct CommitResult {
    #[serde(flatten)]
    pub operation: OpResult,
    pub commit_oid: Option<String>,
}

/// 工具自动探测结果
#[derive(Debug, Clone, Serialize)]
pub struct ToolsInfo {
    pub svn_path: Option<String>,
    pub vscode_path: Option<String>,
}

/// 数据目录信息（供设置页展示）
#[derive(Debug, Clone, Serialize)]
pub struct DataInfo {
    pub path: String,
    /// "portable" | "default"
    pub mode: String,
}

/// 仓库诊断结果
#[derive(Debug, Clone, Serialize, Default)]
pub struct Diagnosis {
    /// 仓库数据目录大小（MB）
    pub size_mb: f64,
    /// 最近一次提交时间（git: HEAD；svn: last-changed-date）
    pub last_commit_date: Option<String>,
    /// 不活跃本地分支（超过 90 天未提交）
    pub inactive_branches: Vec<BranchInfo>,
    /// 本地分支与远程同名（origin/ 前缀消歧后重名）
    pub duplicate_branches: Vec<String>,
}

#[derive(Debug, Clone, Serialize)]
pub struct BranchInfo {
    pub name: String,
    pub last_commit: String,
}

/// 冲突自动求解报告（按文件）
#[derive(Debug, Clone, Serialize)]
pub struct AutoResolveFileResult {
    pub file: String,
    pub total_blocks: u32,
    pub resolved_blocks: u32,
    /// 被跳过的原因（工程文件保护 / 无 base 信息 / 存在需人工判断的块）
    pub skipped: bool,
    pub skip_reason: String,
    /// 每块的决策与理由
    pub decisions: Vec<AutoResolveDecision>,
}

#[derive(Debug, Clone, Serialize)]
pub struct AutoResolveDecision {
    pub start_line: usize,
    /// "ours" | "theirs"
    pub choice: String,
    pub reason: String,
}

/// 批量/自动更新执行日志条目
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct UpdateLogEntry {
    /// ISO 时间
    pub time: String,
    /// "manual" | "auto"
    pub kind: String,
    pub project: String,
    pub path: String,
    pub ok: bool,
    pub has_conflict: bool,
    /// 输出摘要（截断）
    pub summary: String,
}
