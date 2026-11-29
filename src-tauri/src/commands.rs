use crate::models::{
    BlockChoice, ConflictFile, DiffResult, LogEntry, OpResult, Project, RepoStatus, ScanHit,
    Settings, ToolsInfo,
};
use crate::proc;
use crate::scan;
use crate::store::Store;
use crate::vcs::{self, git, svn};
use std::sync::Mutex;
use tauri::State;

type SettingsMutex = Mutex<Settings>;

// ---------- 存取 ----------

#[tauri::command]
pub fn load_projects(store: State<'_, Store>) -> Result<Vec<Project>, String> {
    Ok(store.load_projects())
}

#[tauri::command]
pub fn save_projects(store: State<'_, Store>, projects: Vec<Project>) -> Result<(), String> {
    store.save_projects(&projects)
}

#[tauri::command]
pub fn load_settings(settings: State<'_, SettingsMutex>) -> Result<Settings, String> {
    Ok(settings.lock().unwrap().clone())
}

#[tauri::command]
pub fn save_settings(
    store: State<'_, Store>,
    settings: State<'_, SettingsMutex>,
    new_settings: Settings,
) -> Result<(), String> {
    *settings.lock().unwrap() = new_settings.clone();
    store.save_settings(&new_settings)
}

/// 检测路径的 VCS 类型
#[tauri::command]
pub fn detect_vcs(path: String) -> Option<String> {
    let p = std::path::PathBuf::from(&path);
    if p.join(".git").exists() {
        Some("git".into())
    } else if p.join(".svn").exists() {
        Some("svn".into())
    } else {
        None
    }
}

#[tauri::command]
pub async fn scan_repositories(
    root: String,
    depth: u32,
) -> Result<Vec<ScanHit>, String> {
    tokio::task::spawn_blocking(move || scan::scan_repositories(&root, depth))
        .await
        .map_err(|e| e.to_string())
}

// ---------- 状态 / diff / 历史 ----------

#[tauri::command]
pub async fn get_status(
    path: String,
    vcs: String,
    settings: State<'_, SettingsMutex>,
) -> Result<RepoStatus, String> {
    if vcs == "git" {
        Ok(git::status(&path).await)
    } else {
        let exe = svn_exe(&settings);
        Ok(svn::status(&path, &exe).await)
    }
}

#[tauri::command]
pub async fn get_diff(
    path: String,
    vcs: String,
    file: String,
    untracked: bool,
    settings: State<'_, SettingsMutex>,
) -> Result<DiffResult, String> {
    if vcs == "git" {
        git::diff(&path, &file, untracked).await
    } else {
        let exe = svn_exe(&settings);
        svn::diff(&path, &file, untracked, &exe).await
    }
}

#[tauri::command]
pub async fn get_log(
    path: String,
    vcs: String,
    limit: u32,
    settings: State<'_, SettingsMutex>,
) -> Result<Vec<LogEntry>, String> {
    if vcs == "git" {
        git::log(&path, limit).await
    } else {
        let exe = svn_exe(&settings);
        svn::log(&path, limit, &exe).await
    }
}

#[tauri::command]
pub async fn get_conflict(path: String, file: String) -> Result<ConflictFile, String> {
    tokio::task::spawn_blocking(move || vcs::read_conflict_file(&path, &file))
        .await
        .map_err(|e| e.to_string())?
}

#[tauri::command]
pub async fn resolve_blocks(
    path: String,
    file: String,
    resolutions: Vec<BlockChoice>,
) -> Result<(), String> {
    tokio::task::spawn_blocking(move || {
        let mut p = std::path::PathBuf::from(&path);
        p.push(&file);
        vcs::resolve_blocks_in_file(&p.to_string_lossy(), &resolutions)
    })
    .await
    .map_err(|e| e.to_string())?
}

// ---------- 操作 ----------

#[tauri::command]
pub async fn stage_files(
    path: String,
    vcs: String,
    files: Vec<String>,
    settings: State<'_, SettingsMutex>,
) -> Result<String, String> {
    if files.is_empty() {
        return Ok(String::new());
    }
    if vcs == "git" {
        git::stage(&path, &files).await
    } else {
        let exe = svn_exe(&settings);
        svn::add(&path, &files, &exe).await
    }
}

#[tauri::command]
pub async fn unstage_files(
    path: String,
    vcs: String,
    files: Vec<String>,
) -> Result<String, String> {
    if vcs == "git" {
        git::unstage(&path, &files).await
    } else {
        Err("svn 无暂存区".into())
    }
}

#[tauri::command]
pub async fn commit(
    path: String,
    vcs: String,
    message: String,
    files: Vec<String>,
    settings: State<'_, SettingsMutex>,
) -> Result<OpResult, String> {
    if message.trim().is_empty() {
        return Err("提交信息不能为空".into());
    }
    if vcs == "git" {
        git::stage(&path, &files).await?;
        let output = git::commit(&path, &message).await?;
        Ok(OpResult {
            ok: true,
            output,
            has_conflict: false,
        })
    } else {
        let exe = svn_exe(&settings);
        // 未版本控制的文件先 add
        let mut untracked: Vec<String> = Vec::new();
        for f in &files {
            if std::path::PathBuf::from(&path).join(f.as_str()).exists()
                && is_unversioned(&path, f, &exe).await
            {
                untracked.push(f.clone());
            }
        }
        if !untracked.is_empty() {
            svn::add(&path, &untracked, &exe).await?;
        }
        svn::commit(&path, &message, &files, &exe).await
    }
}

/// 判断文件是否未被 svn 版本控制（依赖 `svn status` 单文件调用开销过大，改为检查 status 输出）
async fn is_unversioned(path: &str, file: &str, exe: &str) -> bool {
    if let Ok(out) = svn::run_svn(exe, &["status", "--depth", "empty", file], path, 20).await {
        if out.success() {
            return out.stdout.starts_with('?');
        }
    }
    false
}

#[tauri::command]
pub async fn push(path: String, vcs: String) -> Result<OpResult, String> {
    if vcs == "git" {
        let output = git::push(&path).await?;
        Ok(OpResult {
            ok: true,
            output,
            has_conflict: false,
        })
    } else {
        Err("svn 提交即为推送，无需 push".into())
    }
}

#[tauri::command]
pub async fn pull(
    path: String,
    vcs: String,
    settings: State<'_, SettingsMutex>,
) -> Result<OpResult, String> {
    if vcs == "git" {
        git::pull(&path).await
    } else {
        let exe = svn_exe(&settings);
        svn::update(&path, &exe).await
    }
}

#[tauri::command]
pub async fn check_remote_svn(
    path: String,
    settings: State<'_, SettingsMutex>,
) -> Result<OpResult, String> {
    let exe = svn_exe(&settings);
    svn::check_remote(&path, &exe).await
}

#[tauri::command]
pub async fn mark_resolved(
    path: String,
    vcs: String,
    files: Vec<String>,
    settings: State<'_, SettingsMutex>,
) -> Result<String, String> {
    if vcs == "git" {
        git::mark_resolved(&path, &files).await
    } else {
        let exe = svn_exe(&settings);
        svn::resolve(&path, &files, &exe).await
    }
}

// ---------- 快捷打开 / 工具探测 ----------

#[tauri::command]
pub async fn open_in(path: String, target: String, settings: State<'_, SettingsMutex>) -> Result<(), String> {
    let path = path.clone();
    match target.as_str() {
        "explorer" => proc::spawn_detached("explorer.exe", &[&path], None),
        "vscode" => {
            let configured = settings
                .lock()
                .unwrap()
                .vscode_path
                .clone()
                .unwrap_or_default();
            let exe = if !configured.is_empty() {
                configured
            } else {
                detect_vscode().unwrap_or_else(|| "code".into())
            };
            proc::spawn_detached(&exe, &[&path], None)
        }
        "terminal" => {
            // Windows Terminal（App Execution Alias）。注意不能经 `cmd /c start` 间接启动：
            // alias 是重解析点，start 会去访问 C:\Program Files\WindowsApps 真实包目录并弹权限错误
            let wt = std::env::var("LOCALAPPDATA")
                .ok()
                .map(|d| format!("{}\\Microsoft\\WindowsApps\\wt.exe", d))
                .unwrap_or_default();
            if !wt.is_empty()
                && std::path::Path::new(&wt).exists()
                && proc::spawn_visible(&wt, &["-d", &path], None).is_ok()
            {
                return Ok(());
            }
            // 回退：直接启动 cmd，工作目录即项目路径
            proc::spawn_visible("cmd.exe", &[], Some(&path))
        }
        _ => Err(format!("未知目标: {}", target)),
    }
}

#[tauri::command]
pub fn detect_tools() -> ToolsInfo {
    ToolsInfo {
        svn_path: detect_svn(),
        vscode_path: detect_vscode(),
    }
}

/// 读取仓库远程地址（规范化后）
#[tauri::command]
pub async fn get_remote_url(
    path: String,
    vcs: String,
    settings: State<'_, SettingsMutex>,
) -> Result<String, String> {
    if vcs == "git" {
        let raw = git::remote_url(&path).await?;
        Ok(git::normalize_remote_url(&raw))
    } else {
        let exe = svn_exe(&settings);
        svn::repo_url(&path, &exe).await
    }
}

/// 数据目录信息（供设置页展示）
#[derive(serde::Serialize)]
pub struct DataInfo {
    pub path: String,
    /// "portable" | "default"
    pub mode: String,
}

#[tauri::command]
pub fn get_data_info() -> DataInfo {
    DataInfo {
        path: crate::paths::data_root()
            .to_string_lossy()
            .into_owned(),
        mode: crate::paths::data_path_mode().into(),
    }
}

/// 在系统浏览器中打开仓库远程页面
#[tauri::command]
pub async fn open_repo_home(
    path: String,
    vcs: String,
    settings: State<'_, SettingsMutex>,
) -> Result<(), String> {
    let url = if vcs == "git" {
        let raw = git::remote_url(&path).await?;
        let url = git::normalize_remote_url(&raw);
        if url.is_empty() {
            return Err("未找到 origin 远程地址".into());
        }
        url
    } else {
        let exe = svn_exe(&settings);
        svn::repo_url(&path, &exe).await?
    };

    if url.starts_with("http://")
        || url.starts_with("https://")
        || url.starts_with("file:///")
    {
        proc::spawn_detached("cmd.exe", &["/C", "start", "", &url], None)
    } else {
        Err(format!("仓库地址无法在浏览器打开: {}", url))
    }
}

// ---------- helpers ----------

fn svn_exe(settings: &SettingsMutex) -> String {
    let cfg = settings.lock().unwrap().svn_path.clone().unwrap_or_default();
    if !cfg.is_empty() {
        return cfg;
    }
    detect_svn().unwrap_or_else(|| "svn".into())
}

/// 自动探测 svn.exe：常见安装目录
pub fn detect_svn() -> Option<String> {
    let mut candidates: Vec<String> = Vec::new();
    for base in ["C:\\Program Files", "C:\\Program Files (x86)", "D:\\", "D:\\soft", "D:\\tools"] {
        candidates.push(format!("{}\\TortoiseSVN\\bin\\svn.exe", base));
        candidates.push(format!("{}\\Subversion\\bin\\svn.exe", base));
        candidates.push(format!("{}\\svn\\bin\\svn.exe", base));
    }
    for c in candidates {
        if std::path::Path::new(&c).exists() {
            return Some(c);
        }
    }
    // PATH 查找
    if let Ok(out) = std::process::Command::new("where").arg("svn.exe").output() {
        if out.status.success() {
            let first = String::from_utf8_lossy(&out.stdout)
                .lines()
                .next()
                .unwrap_or("")
                .trim()
                .to_string();
            if !first.is_empty() {
                return Some(first);
            }
        }
    }
    None
}

/// 自动探测 VS Code
pub fn detect_vscode() -> Option<String> {
    if let Ok(home) = std::env::var("USERPROFILE") {
        let c = format!("{}\\AppData\\Local\\Programs\\Microsoft VS Code\\Code.exe", home);
        if std::path::Path::new(&c).exists() {
            return Some(c);
        }
    }
    for base in ["C:\\Program Files\\Microsoft VS Code", "C:\\Program Files (x86)\\Microsoft VS Code"] {
        let c = format!("{}\\Code.exe", base);
        if std::path::Path::new(&c).exists() {
            return Some(c);
        }
    }
    None
}
