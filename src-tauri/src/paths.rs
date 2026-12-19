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

fn default_data_root() -> PathBuf {
    dirs::config_dir()
        .unwrap_or_else(|| PathBuf::from("."))
        .join(DATA_DIR_NAME)
}

/// 路径和模式取自同一次启动判断；增删 portable 标记须重启生效。
fn location() -> &'static (PathBuf, &'static str) {
    static LOCATION: OnceLock<(PathBuf, &'static str)> = OnceLock::new();
    LOCATION.get_or_init(|| resolve_location(exe_dir(), default_data_root()))
}
fn resolve_location(exe: Option<PathBuf>, default: PathBuf) -> (PathBuf, &'static str) {
    if let Some(dir) = exe.filter(|p| p.join(PORTABLE_MARKER).is_file()) {
        (dir.join(PORTABLE_DATA_DIR), "portable")
    } else { (default, "default") }
}
pub fn data_root() -> PathBuf { location().0.clone() }
pub fn data_path_mode() -> &'static str { location().1 }

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn portable_mode_and_root_are_one_snapshot() {
        let dir = std::env::temp_dir().join(uuid::Uuid::new_v4().to_string());
        std::fs::create_dir(&dir).unwrap();
        let standard = dir.join("standard");
        let resolve = || resolve_location(Some(dir.clone()), standard.clone());
        assert_eq!(resolve(), (standard.clone(), "default"));
        std::fs::write(dir.join(PORTABLE_MARKER), b"").unwrap();
        let snapshot = resolve();
        std::fs::remove_file(dir.join(PORTABLE_MARKER)).unwrap();
        assert_eq!(snapshot, (dir.join("data"), "portable"));
        assert_eq!(resolve(), (standard, "default"));
        std::fs::remove_dir(dir).unwrap();
    }
}
