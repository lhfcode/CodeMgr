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
    /// 未跟踪文件：全文内容按新增展示
    pub untracked: bool,
    pub full_content: Option<String>,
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

/// 命令执行结果（用于更新/提交等操作的输出展示）
#[derive(Debug, Clone, Serialize)]
pub struct OpResult {
    pub ok: bool,
    pub output: String,
    /// 更新/提交后是否出现冲突
    pub has_conflict: bool,
}

/// 工具自动探测结果
#[derive(Debug, Clone, Serialize)]
pub struct ToolsInfo {
    pub svn_path: Option<String>,
    pub vscode_path: Option<String>,
}
