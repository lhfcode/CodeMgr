use crate::models::{
    AutoResolveFileResult, BlockChoice, ConflictFile, DataInfo, Diagnosis, DiffResult, LogEntry,
    OpResult, Project, RepoStatus, ScanHit, Settings, ToolsInfo, UpdateLogEntry,
};
use crate::proc;
use crate::scan;
use crate::store::Store;
use crate::vcs::{self, git, svn};
use std::collections::HashMap;
use std::sync::Mutex;
use tauri::State;

type SettingsMutex = Mutex<Settings>;

/// 状态扫描全局并发闸：避免多仓库并行刷新产生命令风暴
static STATUS_SEM: std::sync::LazyLock<tokio::sync::Semaphore> =
    std::sync::LazyLock::new(|| tokio::sync::Semaphore::new(4));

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

/// 检测路径的 VCS 类型；目录本身不是仓库时向上最多 4 层定位仓库根
#[tauri::command]
pub fn detect_vcs(path: String) -> Option<String> {
    let mut dir = std::path::PathBuf::from(&path);
    for _ in 0..4 {
        if dir.join(".git").exists() {
            return Some("git".into());
        }
        if dir.join(".svn").exists() {
            return Some("svn".into());
        }
        if !dir.pop() {
            break;
        }
    }
    None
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
    let _permit = STATUS_SEM.acquire().await.unwrap();
    let mut st = if vcs == "git" {
        git::status(&path).await
    } else {
        let exe = svn_exe(&settings);
        svn::status(&path, &exe).await
    };
    st.last_fetched = last_fetched_time(&path, &vcs);
    Ok(st)
}

/// 上次拉取时间：git 读 .git/FETCH_HEAD mtime；svn 读数据目录时间戳记录
fn last_fetched_time(path: &str, vcs: &str) -> Option<i64> {
    let mut ts = None;
    if vcs == "git" {
        ts = git::fetch_head_mtime(path);
    }
    if ts.is_none() {
        // 从数据目录的 last-update.json 读取（svn / 手动记录）
        let f = crate::paths::data_root().join("last-update.json");
        if let Ok(text) = std::fs::read_to_string(&f) {
            if let Ok(map) = serde_json::from_str::<HashMap<String, i64>>(&text) {
                ts = map.get(path).copied();
            }
        }
    }
    ts
}

/// 记录一次成功拉取的时间戳
fn record_update_time(path: &str) {
    let f = crate::paths::data_root().join("last-update.json");
    let mut map: HashMap<String, i64> = std::fs::read_to_string(&f)
        .ok()
        .and_then(|t| serde_json::from_str(&t).ok())
        .unwrap_or_default();
    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_millis() as i64)
        .unwrap_or(0);
    map.insert(path.to_string(), now);
    if let Ok(text) = serde_json::to_string(&map) {
        let _ = std::fs::write(&f, text);
    }
}

/// pull / svn update 前的冲突预判（git merge-tree 干跑）
#[tauri::command]
pub async fn predict_pull_conflicts(path: String, vcs: String) -> Result<Vec<String>, String> {
    if vcs == "git" {
        // Some(空列表) = 可安全更新；Some(files) = 预计冲突；None = 无法预判
        match git::predict_pull_conflicts(&path).await? {
            Some(files) => Ok(files),
            None => Ok(Vec::new()),
        }
    } else {
        Ok(Vec::new()) // svn 无干跑能力
    }
}

/// 一键自动解决安全冲突（one-side-change / whitespace-only + 工程文件保护）
#[tauri::command]
pub async fn auto_resolve_conflicts(
    path: String,
    vcs: String,
    files: Vec<String>,
    settings: State<'_, SettingsMutex>,
) -> Result<Vec<AutoResolveFileResult>, String> {
    let exe = svn_exe(&settings);
    let mut results = Vec::new();
    for file in &files {
        let working = tokio::fs::read_to_string(std::path::PathBuf::from(&path).join(file))
            .await
            .unwrap_or_default();
        let base = if vcs == "git" {
            git::stage_content(&path, file, 0).await.ok()
        } else {
            svn::conflict_base_content(&path, file)
        };

        let mut r = crate::conflict_engine::auto_resolve_file(file, &working, base.as_deref());

        // 写回成功后标记解决
        if r.resolved_blocks > 0 {
            let mark = if vcs == "git" {
                git::mark_resolved(&path, std::slice::from_ref(file)).await
            } else {
                svn::resolve(&path, std::slice::from_ref(file), &exe).await
            };
            if let Err(e) = mark {
                r.skipped = true;
                r.skip_reason = format!("标记解决失败: {}", e);
                r.resolved_blocks = 0;
            }
        }
        results.push(r);
    }
    Ok(results)
}

/// manual 冲突（二进制 / 删除 / 一侧删一侧改）按侧快速解决
#[tauri::command]
pub async fn resolve_manual_side(
    path: String,
    vcs: String,
    file: String,
    side: String,
    kind: String,
    settings: State<'_, SettingsMutex>,
) -> Result<String, String> {
    if vcs == "git" {
        git::resolve_manual_side(&path, &file, &side, &kind).await
    } else {
        let exe = svn_exe(&settings);
        svn::resolve_manual_copy(&path, &file, &side)?;
        svn::resolve(&path, std::slice::from_ref(&file), &exe).await
    }
}

/// 撤销冲突解决：重建未合并状态
#[tauri::command]
pub async fn unresolve_conflict(
    path: String,
    vcs: String,
    file: String,
    settings: State<'_, SettingsMutex>,
) -> Result<String, String> {
    if vcs == "git" {
        git::unresolve(&path, &file).await
    } else {
        let exe = svn_exe(&settings);
        // svn：辅助文件仍在，直接从 .mine 恢复并重新标记冲突
        svn::resolve_manual_copy(&path, &file, "ours")?;
        // 冲突状态恢复：svn 无干净重建命令，重新制造 C 状态不可靠；返回提示
        let _ = exe;
        Ok("已恢复本地内容；如需重新出现冲突请重新 update".into())
    }
}

/// 仓库诊断
#[tauri::command]
pub async fn diagnose(path: String, vcs: String, settings: State<'_, SettingsMutex>) -> Result<Diagnosis, String> {
    if vcs == "git" {
        git::diagnose_git(&path).await
    } else {
        let exe = svn_exe(&settings);
        let mut diag = Diagnosis::default();
        let svn_dir = std::path::PathBuf::from(&path).join(".svn");
        diag.size_mb = git::dir_size_bytes(&svn_dir) as f64 / 1024.0 / 1024.0;
        if let Ok(out) = svn::run_svn(
            &exe,
            &["info", "--show-item", "last-changed-date"],
            &path,
            30,
        )
        .await
        {
            diag.last_commit_date = Some(out.stdout.trim().to_string());
        }
        Ok(diag)
    }
}

/// 撤销最近一次 git 提交
#[tauri::command]
pub async fn undo_last_commit(path: String, vcs: String) -> Result<String, String> {
    if vcs != "git" {
        return Err("svn 提交不可撤销".into());
    }
    git::undo_commit(&path).await
}

/// 追加自动更新日志（保留最近 100 条）
#[tauri::command]
pub fn append_auto_log(entry: UpdateLogEntry) {
    let f = crate::paths::data_root().join("auto-update-log.json");
    let mut list: Vec<UpdateLogEntry> = std::fs::read_to_string(&f)
        .ok()
        .and_then(|t| serde_json::from_str(&t).ok())
        .unwrap_or_default();
    list.insert(0, entry);
    list.truncate(100);
    if let Ok(text) = serde_json::to_string_pretty(&list) {
        let _ = std::fs::write(&f, text);
    }
}

#[tauri::command]
pub fn get_auto_log() -> Vec<UpdateLogEntry> {
    let f = crate::paths::data_root().join("auto-update-log.json");
    std::fs::read_to_string(&f)
        .ok()
        .and_then(|t| serde_json::from_str(&t).ok())
        .unwrap_or_default()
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
    let r = if vcs == "git" {
        git::pull(&path).await
    } else {
        let exe = svn_exe(&settings);
        svn::update(&path, &exe).await
    };
    if let Ok(r) = &r {
        if r.ok {
            record_update_time(&path);
        }
    }
    r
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

/// 自动探测 VS Code：常见路径 → PATH → 注册表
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
    // PATH 中的 code 命令（code.cmd）→ 推导 Code.exe 同目录
    if let Ok(out) = std::process::Command::new("where").arg("code.cmd").output() {
        if out.status.success() {
            let first = String::from_utf8_lossy(&out.stdout)
                .lines()
                .next()
                .unwrap_or("")
                .trim()
                .to_string();
            if !first.is_empty() {
                let cmd_dir = std::path::Path::new(&first)
                    .parent()
                    .map(|p| p.to_path_buf());
                if let Some(dir) = cmd_dir {
                    let exe = dir.join("Code.exe");
                    if exe.exists() {
                        return Some(exe.to_string_lossy().into_owned());
                    }
                }
            }
        }
    }
    // 注册表（用户级/系统级 Applications\Code.exe）
    for hive in ["HKCU", "HKLM"] {
        let key = format!("{}\\SOFTWARE\\Classes\\Applications\\Code.exe\\shell\\open\\command", hive);
        if let Ok(out) = std::process::Command::new("reg").args(["query", &key, "/ve"]).output() {
            if out.status.success() {
                let val = String::from_utf8_lossy(&out.stdout);
                // 形如 REG_SZ  "D:\...\Code.exe" "%1"
                if let Some(start) = val.find('"') {
                    if let Some(end) = val[start + 1..].find('"') {
                        let path = &val[start + 1..start + 1 + end];
                        if std::path::Path::new(path).exists() {
                            return Some(path.to_string());
                        }
                    }
                }
            }
        }
    }
    None
}
