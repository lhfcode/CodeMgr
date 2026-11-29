/// 数据目录解析：便携版跟随 exe，标准版在用户级目录（设计对齐 x-hub 的 paths.rs）
///
/// - 便携判定 = exe 同目录存在 `portable` 标志文件（空文件即可）
/// - 便携版：数据固定在 `exe目录\data`
/// - 标准版：数据在 `%APPDATA%\com.lhfly.codemgr`
use std::path::PathBuf;
use std::sync::OnceLock;

pub const PORTABLE_MARKER: &str = "portable";
pub const PORTABLE_DATA_DIR: &str = "data";
const DATA_DIR_NAME: &str = "com.lhfly.codemgr";

fn exe_dir() -> Option<PathBuf> {
    std::env::current_exe()
        .ok()?
        .parent()
        .map(std::path::Path::to_path_buf)
}

pub fn is_portable() -> bool {
    exe_dir()
        .map(|d| d.join(PORTABLE_MARKER).exists())
        .unwrap_or(false)
}

fn default_data_root() -> PathBuf {
    dirs::config_dir()
        .unwrap_or_else(|| PathBuf::from("."))
        .join(DATA_DIR_NAME)
}

/// 解析数据根目录（结果进程内缓存一次）
pub fn data_root() -> PathBuf {
    static ROOT: OnceLock<PathBuf> = OnceLock::new();
    ROOT.get_or_init(resolve_data_root).clone()
}

fn resolve_data_root() -> PathBuf {
    // 便携版：数据跟随 exe 目录
    if let Some(dir) = exe_dir() {
        if dir.join(PORTABLE_MARKER).exists() {
            return dir.join(PORTABLE_DATA_DIR);
        }
    }
    // 标准版：用户级目录
    let default = default_data_root();
    let _ = std::fs::create_dir_all(&default);
    default
}

/// 数据目录模式（供设置页展示）："portable" | "default"
pub fn data_path_mode() -> &'static str {
    if is_portable() {
        "portable"
    } else {
        "default"
    }
}
