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

#[path = "update_guard.rs"]
mod update_guard;
#[path = "mark_receipts.rs"]
mod mark_receipts;
use mark_receipts::Receipt;

#[path = "tool_cache.rs"]
mod tool_cache;
use tool_cache::ToolCache;

static SVN_TOOL: std::sync::LazyLock<ToolCache> = std::sync::LazyLock::new(ToolCache::default);
static VSCODE_TOOL: std::sync::LazyLock<ToolCache> = std::sync::LazyLock::new(ToolCache::default);

type SettingsMutex = Mutex<Settings>;

// 撤销入口只承认当前进程创建的最后一次提交。即使两条分支碰巧指向相同 OID，
// 也不能把另一分支的 tip 当作这次操作的目标。
static COMMIT_RECEIPTS: std::sync::LazyLock<Mutex<HashMap<std::path::PathBuf, (String, String)>>> =
    std::sync::LazyLock::new(|| Mutex::new(HashMap::new()));

fn receipt_key(path: &str) -> Result<std::path::PathBuf, String> {
    std::path::Path::new(path).canonicalize().map_err(|e| format!("无法确认仓库路径：{e}"))
}


/// 状态扫描全局并发闸：避免多仓库并行刷新产生命令风暴
static STATUS_SEM: std::sync::LazyLock<tokio::sync::Semaphore> =
    std::sync::LazyLock::new(|| tokio::sync::Semaphore::new(4));

/// 优先精确匹配登记路径；Windows 拼写不同只接受同一实际目录，不靠小写字符串放宽边界。
fn ensure_known_project(store: &Store, path: &str) -> Result<(), String> {
    store.registered_vcs(path).map(drop)
}

fn ensure_write_project(store: &Store, path: &str, vcs: &str) -> Result<(), String> {
    if store.registered_vcs(path)? != vcs || !matches!(vcs, "git" | "svn") {
        return Err("仓库类型与登记记录不符，未执行写操作".into());
    }
    Ok(())
}

// ---------- 存取 ----------

#[tauri::command]
pub fn load_projects(store: State<'_, Store>) -> Result<Vec<Project>, String> {
    store.check_data_dir()?;
    store.load_projects()
}

#[tauri::command]
pub fn save_projects(store: State<'_, Store>, projects: Vec<Project>) -> Result<(), String> {
    store.save_projects(&projects)
}

#[tauri::command]
pub fn load_settings(store: State<'_, Store>, settings: State<'_, SettingsMutex>) -> Result<Settings, String> {
    let mut current = settings.lock().map_err(|_| "无法读取设置状态")?;
    let disk = store.load_settings()?;
    if current.svn_path != disk.svn_path { SVN_TOOL.invalidate(); }
    if current.vscode_path != disk.vscode_path { VSCODE_TOOL.invalidate(); }
    *current = disk.clone();
    Ok(disk)
}

#[tauri::command]
pub fn save_settings(
    store: State<'_, Store>,
    settings: State<'_, SettingsMutex>,
    new_settings: Settings,
) -> Result<(), String> {
    let mut current = settings.lock().map_err(|_| "无法更新设置状态")?;
    store.save_settings(&new_settings)?;
    SVN_TOOL.invalidate();
    VSCODE_TOOL.invalidate();
    *current = new_settings;
    Ok(())
}

/// 检测路径的 VCS 类型；目录本身不是仓库时向上最多 4 层定位仓库根，
/// 返回根路径供调用方登记（拖拽子目录/文件时避免登记错误路径）
#[tauri::command]
pub fn detect_vcs(path: String) -> Option<crate::models::DetectedVcs> {
    let mut dir = std::path::PathBuf::from(&path);
    for _ in 0..4 {
        if dir.join(".git").exists() {
            return Some(crate::models::DetectedVcs {
                vcs: "git".into(),
                root: dir.to_string_lossy().replace('/', "\\").to_owned(),
            });
        }
        if dir.join(".svn").exists() {
            return Some(crate::models::DetectedVcs {
                vcs: "svn".into(),
                root: dir.to_string_lossy().replace('/', "\\").to_owned(),
            });
        }
        if !dir.pop() {
            break;
        }
    }
    None
}

/// 一次拖放对应一次 IPC；磁盘检查在线程池执行，结果与输入逐项对应。
#[tauri::command]
pub async fn detect_many_vcs(paths: Vec<String>) -> Result<Vec<Option<crate::models::DetectedVcs>>, String> {
    tokio::task::spawn_blocking(move || paths.into_iter().map(detect_vcs).collect())
        .await.map_err(|e| e.to_string())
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
    store: State<'_, Store>,
    path: String,
    vcs: String,
    settings: State<'_, SettingsMutex>,
) -> Result<RepoStatus, String> {
    ensure_known_project(&store, &path)?;
    let _permit = STATUS_SEM.acquire().await.unwrap();
    let prior = if mark_receipts::is_empty() { Vec::new() } else {
        let (repo, vcs) = (path.clone(), vcs.clone());
        tokio::task::spawn_blocking(move || receipt_key(&repo).ok()
            .map(|root| mark_receipts::for_status(&root, &vcs)).unwrap_or_default())
            .await.map_err(|e| e.to_string())?
    };
    let mut st = if vcs == "git" {
        git::status(&path).await
    } else {
        let exe = svn_exe(&settings).await?;
        svn::status(&path, &exe).await
    };
    if st.error.is_none() {
        for (file, token) in prior {
            if !st.changes.iter().any(|c| c.conflict && std::path::Path::new(&c.path) == std::path::Path::new(&file)) {
                mark_receipts::forget(&token);
            }
        }
    }
    match tokio::task::spawn_blocking(move || last_fetched_time(&path, &vcs)).await {
        Ok(Ok(time)) => st.last_fetched = time,
        Ok(Err(e)) => st.last_fetched_error = Some(e),
        Err(e) => st.last_fetched_error = Some(e.to_string()),
    }
    Ok(st)
}

fn last_fetched_time(path: &str, vcs: &str) -> Result<Option<i64>, String> {
    if vcs == "git" {
        if let Some(time) = git::fetch_head_mtime(path) { return Ok(Some(time)); }
    }
    crate::update_records::read_time(&crate::paths::data_root(), path)
}

/// pull / svn update 前的冲突预判（git merge-tree 干跑）
#[tauri::command]
pub async fn predict_pull_conflicts(
    store: State<'_, Store>,
    path: String, vcs: String) -> Result<Option<Vec<String>>, String> {
    ensure_known_project(&store, &path)?;
    if vcs == "git" {
        git::predict_pull_conflicts(&path).await
    } else {
        Ok(None) // SVN 不支持干跑；不可与明确无冲突混淆
    }
}

// 串行化本应用的文本解决操作；路径、预览和标记对象在请求进入时即固定。
static TEXT_RESOLUTION: std::sync::LazyLock<std::sync::Arc<tokio::sync::Mutex<()>>> =
    std::sync::LazyLock::new(|| std::sync::Arc::new(tokio::sync::Mutex::new(())));

fn conflict_target(root: &str, file: &str) -> Result<std::path::PathBuf, String> {
    use std::path::Path;
    crate::repo_path::validate_write_file(root, file)?;
    let rel = Path::new(file);
    let root = Path::new(root).canonicalize().map_err(|e| e.to_string())?;
    let path = root.join(rel);
    let actual = path.canonicalize().map_err(|e| e.to_string())?;
    if !actual.starts_with(&root) || !actual.is_file() || actual != path {
        return Err("不支持项目外、链接或非普通文件的冲突写回".into());
    }
    Ok(actual)
}

// Snapshot Git's literal stage records, not just the fact that a path is unmerged.
async fn unmerged_state(root: &str, vcs: &str, file: &str, exe: &str) -> Result<Option<String>, String> {
    match vcs {
        "git" => {
            let out = proc::run("git", &["--literal-pathspecs", "ls-files", "-u", "-z", "--", file], root, 20).await?;
            if !out.success() { return Err(out.all()); }
            Ok((!out.stdout.is_empty()).then_some(out.stdout))
        }
        "svn" => svn::editable_conflict(root, file, exe).await.map(|editable| editable.then(String::new)),
        _ => Err("不支持的版本控制类型".into()),
    }
}

#[derive(Debug, serde::Serialize)]
#[serde(tag = "status", rename_all = "snake_case")]
pub enum MarkResult {
    Resolved,
    MarkPending { token: String, message: String },
    WrittenStale { message: String },
}

enum VerificationError { Changed(String), Unavailable(String) }
impl From<String> for VerificationError {
    fn from(message: String) -> Self { Self::Unavailable(message) }
}

// No code on the retry path opens the target for writing or renders choices.
async fn verify_receipt(root: &str, exe: &str, r: &Receipt) -> Result<Option<std::fs::File>, VerificationError> {
    if unmerged_state(root, &r.vcs, &r.file, exe).await?.as_deref() != Some(&r.unmerged) {
        return Err(VerificationError::Changed("文件不再冲突或未合并版本已变化".into()));
    }
    let (root, r) = (root.to_owned(), r.clone());
    tokio::task::spawn_blocking(move || {
        if receipt_key(&root)? != r.root { return Err(VerificationError::Changed("仓库路径已改变".into())); }
        let target = conflict_target(&root, &r.file)?;
        let mut options = std::fs::OpenOptions::new();
        options.read(true);
        #[cfg(windows)]
        if r.vcs == "git" {
            use std::os::windows::fs::OpenOptionsExt;
            options.share_mode(1);
        }
        let mut verified = options.open(target).map_err(|e| e.to_string())?;
        if !r.matches_bytes(&mut verified).map_err(|e| e.to_string())? {
            return Err(VerificationError::Changed("写入后文件内容已改变".into()));
        }
        // Return the live read guard, not merely the hash comparison result.
        Ok((r.vcs == "git").then_some(verified))
    }).await.map_err(|e| VerificationError::Unavailable(e.to_string()))?
}

async fn mark_verified(root: &str, exe: &str, r: &Receipt, _read_guard: Option<std::fs::File>) -> MarkResult {
    let mark = if r.vcs == "git" {
        proc::run("git", &["--literal-pathspecs", "add", "--", &r.file], root, 20).await
    } else {
        svn::run_svn(exe, &["resolve", "--accept", "working", "--", &format!("{}@", r.file)], root, 30).await
    };
    match mark.and_then(|o| if o.success() { Ok(()) } else { Err(o.all()) }) {
        Ok(()) => { mark_receipts::forget(&r.token); MarkResult::Resolved }
        Err(e) => {
            mark_receipts::remember(r);
            MarkResult::MarkPending { token: r.token.clone(), message: format!("内容已写入，但标记解决失败：{e}") }
        }
    }
}

async fn apply_text_result(root: &str, vcs: &str, file: &str, exe: &str,
    before: String, after: String, complete: bool) -> Result<MarkResult, String> {
    let guard = std::sync::Arc::new(TEXT_RESOLUTION.clone().lock_owned().await);
    let write_guard = guard.clone(); // spawn_blocking continues even if the IPC future is dropped.
    let stages = unmerged_state(root, vcs, file, exe).await?.ok_or("文件已不处于文本冲突状态，请刷新")?;
    let (root_owned, vcs_owned, file_owned) = (root.to_owned(), vcs.to_owned(), file.to_owned());
    let receipt = tokio::task::spawn_blocking(move || -> Result<Option<Receipt>, String> {
        let _guard = write_guard;
        let target = conflict_target(&root_owned, &file_owned)?;
        let key = receipt_key(&root_owned)?;
        vcs::write_snapshot(&target, &before, &after)?;
        if let Some(old) = mark_receipts::lookup(&key, &vcs_owned, &file_owned) { mark_receipts::forget(&old.token); }
        Ok(complete.then(|| Receipt::new(key, &vcs_owned, &file_owned, stages, &after)))
    }).await.map_err(|e| e.to_string())??;
    let Some(receipt) = receipt else { return Ok(MarkResult::Resolved); };
    match verify_receipt(root, exe, &receipt).await {
        Ok(guard) => Ok(mark_verified(root, exe, &receipt, guard).await),
        Err(VerificationError::Unavailable(e)) => {
            mark_receipts::remember(&receipt);
            Ok(MarkResult::MarkPending { token: receipt.token, message: format!("内容已写入，但暂不能复核；未执行标记：{e}") })
        }
        Err(VerificationError::Changed(e)) => Ok(MarkResult::WrittenStale { message: format!("内容已写入，但无法安全标记；请刷新：{e}") }),
    }
}

async fn auto_text_file(root: &str, vcs: &str, file: &str, exe: &str) -> Result<AutoResolveFileResult, String> {
    let (repo, name) = (root.to_owned(), file.to_owned());
    let (working, (mut report, output)) = tokio::task::spawn_blocking(move || -> Result<_, String> {
        let working = std::fs::read_to_string(conflict_target(&repo, &name)?).map_err(|e| e.to_string())?;
        let plan = crate::conflict_engine::plan_auto_resolution(&name, &working);
        Ok((working, plan))
    }).await.map_err(|e| e.to_string())??;
    if let Some(after) = output {
        match apply_text_result(root, vcs, file, exe, working, after, report.resolved_blocks == report.total_blocks).await? {
            MarkResult::Resolved => (),
            MarkResult::WrittenStale { message } => return Err(message),
            MarkResult::MarkPending { message, .. } => {
                report.skipped = true;
                report.skip_reason = message;
            }
        }
    }
    Ok(report)
}

#[tauri::command]
pub async fn auto_resolve_conflicts(store: State<'_, Store>, path: String, vcs: String,
    files: Vec<String>, settings: State<'_, SettingsMutex>) -> Result<Vec<AutoResolveFileResult>, String> {
    ensure_write_project(&store, &path, &vcs)?;
    let repo = path.clone();
    let files = tokio::task::spawn_blocking(move || {
        crate::repo_path::validate_write_files(&repo, &files).map(|()| files)
    }).await.map_err(|e| e.to_string())??;
    let exe = if vcs == "svn" { svn_exe(&settings).await? } else { String::new() };
    let mut results = Vec::new();
    for file in files {
        results.push(auto_text_file(&path, &vcs, &file, &exe).await.unwrap_or_else(|e| AutoResolveFileResult {
            file, total_blocks: 0, resolved_blocks: 0, skipped: true, skip_reason: e, decisions: Vec::new(),
        }));
    }
    Ok(results)
}

/// manual 冲突（二进制 / 删除 / 一侧删一侧改）按侧快速解决
#[tauri::command]
pub async fn resolve_manual_side(store: State<'_, Store>, path: String, vcs: String, file: String, side: String, kind: String) -> Result<String, String> {
    ensure_write_project(&store, &path, &vcs)?;
    crate::repo_path::validate_write_file(&path, &file)?;
    if vcs != "git" { return Err("此冲突不能按文件内容选择一侧，请在 SVN 客户端处理".into()); }
    let _guard = TEXT_RESOLUTION.lock().await;
    let result = git::resolve_manual_side(&path, &file, &side, &kind).await?;
    forget_file_receipt(&path, &vcs, &file);
    Ok(result)
}

/// 撤销冲突解决：重建未合并状态
#[tauri::command]
pub async fn unresolve_conflict(store: State<'_, Store>, path: String, vcs: String, file: String) -> Result<String, String> {
    ensure_write_project(&store, &path, &vcs)?;
    crate::repo_path::validate_write_file(&path, &file)?;
    if vcs != "git" { return Err("SVN 不支持在此恢复已解决的冲突，请使用 SVN 客户端".into()); }
    let _guard = TEXT_RESOLUTION.lock().await;
    let result = git::unresolve(&path, &file).await?;
    forget_file_receipt(&path, &vcs, &file);
    Ok(result)
}

fn forget_file_receipt(path: &str, vcs: &str, file: &str) {
    if let Ok(root) = receipt_key(path) {
        if let Some(receipt) = mark_receipts::lookup(&root, vcs, file) { mark_receipts::forget(&receipt.token); }
    }
}

/// 仓库诊断
#[tauri::command]
pub async fn diagnose(
    store: State<'_, Store>,
    path: String, vcs: String, settings: State<'_, SettingsMutex>) -> Result<Diagnosis, String> {
    ensure_known_project(&store, &path)?;
    if vcs == "git" {
        // .git 体积计算是同步递归 IO，放 blocking 线程
        let p2 = path.clone();
        let size = tokio::task::spawn_blocking(move || {
            git::dir_size_bytes(&std::path::PathBuf::from(&p2).join(".git"))
        })
        .await
        .map_err(|e| e.to_string())?;
        let mut diag = git::diagnose_git(&path).await?;
        diag.size_mb = size as f64 / 1024.0 / 1024.0;
        Ok(diag)
    } else {
        let exe = svn_exe(&settings).await?;
        let p2 = path.clone();
        let size = tokio::task::spawn_blocking(move || {
            git::dir_size_bytes(&std::path::PathBuf::from(&p2).join(".svn"))
        })
        .await
        .map_err(|e| e.to_string())?;
        let mut diag = Diagnosis {
            size_mb: size as f64 / 1024.0 / 1024.0,
            ..Default::default()
        };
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
pub async fn undo_last_commit(
    store: State<'_, Store>,
    path: String, vcs: String, expected_head: String) -> Result<String, String> {
    ensure_write_project(&store, &path, &vcs)?;
    if vcs != "git" {
        return Err("svn 提交不可撤销".into());
    }
    let key = receipt_key(&path)?;
    let branch = COMMIT_RECEIPTS.lock().map_err(|_| "无法读取提交凭据")?
        .get(&key).filter(|(oid, _)| oid == &expected_head).map(|(_, b)| b.clone())
        .ok_or("未找到本次提交的撤销凭据；请刷新仓库状态")?;
    git::undo_on_branch(&path, &expected_head, &branch).await?;
    let mut receipts = COMMIT_RECEIPTS.lock().map_err(|_| "无法更新提交凭据")?;
    if receipts.get(&key).is_some_and(|(oid, b)| oid == &expected_head && b == &branch) {
        receipts.remove(&key);
    }
    Ok("已撤销本次提交，暂存区与工作区保持不变".into())
}

/// 日志写入与 VCS 操作本身的成败是两件不同的事。
#[tauri::command]
pub async fn append_auto_log(entry: UpdateLogEntry) -> Result<(), String> {
    tokio::task::spawn_blocking(move || crate::update_records::append_log(&crate::paths::data_root(), entry))
        .await.map_err(|e| e.to_string())?
}

#[tauri::command]
pub async fn get_auto_log() -> Result<Vec<UpdateLogEntry>, String> {
    tokio::task::spawn_blocking(|| crate::update_records::read_log(&crate::paths::data_root()))
        .await.map_err(|e| e.to_string())?
}

#[tauri::command]
pub async fn get_diff(
    store: State<'_, Store>,
    path: String,
    vcs: String,
    file: String,
    untracked: bool,
    settings: State<'_, SettingsMutex>,
) -> Result<DiffResult, String> {
    ensure_known_project(&store, &path)?;
    if vcs == "git" {
        git::diff(&path, &file, untracked).await
    } else {
        let exe = svn_exe(&settings).await?;
        svn::diff(&path, &file, untracked, &exe).await
    }
}

#[tauri::command]
pub async fn get_log(
    store: State<'_, Store>,
    path: String,
    vcs: String,
    limit: u32,
    settings: State<'_, SettingsMutex>,
) -> Result<Vec<LogEntry>, String> {
    ensure_known_project(&store, &path)?;
    if vcs == "git" {
        git::log(&path, limit).await
    } else {
        let exe = svn_exe(&settings).await?;
        svn::log(&path, limit, &exe).await
    }
}

#[tauri::command]
pub async fn get_conflict(
    store: State<'_, Store>,
    path: String, file: String) -> Result<ConflictFile, String> {
    ensure_known_project(&store, &path)?;
    tokio::task::spawn_blocking(move || {
        conflict_target(&path, &file)?;
        vcs::read_conflict_file(&path, &file)
    })
        .await
        .map_err(|e| e.to_string())?
}

#[tauri::command]
pub async fn resolve_and_mark(store: State<'_, Store>, path: String, vcs: String, file: String,
    resolutions: Vec<BlockChoice>, snapshot: String, settings: State<'_, SettingsMutex>) -> Result<MarkResult, String> {
    ensure_write_project(&store, &path, &vcs)?;
    let exe = if vcs == "svn" { svn_exe(&settings).await? } else { String::new() };
    let (snapshot, after) = tokio::task::spawn_blocking(move || {
        vcs::render_resolution(&snapshot, &resolutions, true).map(|after| (snapshot, after))
    }).await.map_err(|e| e.to_string())??;
    apply_text_result(&path, &vcs, &file, &exe, snapshot, after, true).await
}

// Callers serialize lookup, verification, and mark with manual/automatic text writes.
async fn pending_verified(path: &str, vcs: &str, file: &str, exe: &str, token: Option<&str>)
    -> Result<Option<(Receipt, Option<std::fs::File>)>, String> {
    if mark_receipts::is_empty() { return Ok(None); }
    let repo = path.to_owned();
    let key = tokio::task::spawn_blocking(move || receipt_key(&repo)).await.map_err(|e| e.to_string())??;
    let Some(r) = mark_receipts::lookup(&key, vcs, file) else { return Ok(None); };
    if token.is_some_and(|t| t != r.token) { return Ok(None); }
    match verify_receipt(path, exe, &r).await {
        Ok(guard) => Ok(Some((r, guard))),
        Err(VerificationError::Unavailable(e)) => Err(format!("暂不能复核，未执行标记：{e}")),
        Err(VerificationError::Changed(e)) => {
            mark_receipts::forget(&r.token);
            if token.is_some() { Err(format!("无法复核收据，未执行标记：{e}")) } else { Ok(None) }
        }
    }
}

#[tauri::command]
pub async fn get_pending_mark(store: State<'_, Store>, path: String, vcs: String, file: String,
    settings: State<'_, SettingsMutex>) -> Result<Option<String>, String> {
    ensure_write_project(&store, &path, &vcs)?;
    let exe = if vcs == "svn" { svn_exe(&settings).await? } else { String::new() };
    let _guard = TEXT_RESOLUTION.lock().await;
    Ok(pending_verified(&path, &vcs, &file, &exe, None).await?.map(|(r, _)| r.token))
}

async fn retry_mark(path: &str, vcs: &str, file: &str, exe: &str, token: &str) -> Result<MarkResult, String> {
    let _guard = TEXT_RESOLUTION.lock().await;
    let (r, guard) = pending_verified(path, vcs, file, exe, Some(token)).await?
        .ok_or("标记收据不存在或已失效，请刷新")?;
    Ok(mark_verified(path, exe, &r, guard).await)
}

#[tauri::command]
pub async fn retry_mark_resolved(store: State<'_, Store>, path: String, vcs: String, file: String, token: String,
    settings: State<'_, SettingsMutex>) -> Result<MarkResult, String> {
    ensure_write_project(&store, &path, &vcs)?;
    let exe = if vcs == "svn" { svn_exe(&settings).await? } else { String::new() };
    retry_mark(&path, &vcs, &file, &exe, &token).await
}

#[cfg(test)]
#[path = "conflict_command_tests.rs"]
mod conflict_command_tests;

// ---------- 操作 ----------

#[tauri::command]
pub async fn commit(
    store: State<'_, Store>,
    path: String,
    vcs: String,
    message: String,
    files: Vec<String>,
    settings: State<'_, SettingsMutex>,
) -> Result<crate::models::CommitResult, String> {
    use crate::models::CommitResult;
    ensure_write_project(&store, &path, &vcs)?;
    crate::repo_path::validate_write_files(&path, &files)?;
    if files.is_empty() {
        return Err("未选择要提交的文件".into());
    }
    if message.trim().is_empty() {
        return Err("提交信息不能为空".into());
    }
    if vcs == "git" {
        let key = receipt_key(&path)?;
        let (output, oid, branch) = git::commit_selected_with_branch(&path, &files, &message).await?;
        let mut receipts = COMMIT_RECEIPTS.lock().map_err(|_| "提交已完成，但无法登记撤销凭据")?;
        let commit_oid = if let Some(branch) = branch {
            receipts.insert(key, (oid.clone(), branch));
            Some(oid)
        } else {
            receipts.remove(&key);
            None
        };
        Ok(CommitResult {
            operation: OpResult { ok: true, output, has_conflict: false },
            commit_oid,
        })
    } else {
        let exe = svn_exe(&settings).await?;
        // 一次 svn status 拿全量未版本控制集合，避免逐文件 N+1 子进程调用
        let unversioned: std::collections::HashSet<String> =
            match svn::run_svn(&exe, &["status"], &path, 30).await {
                Ok(out) if out.success() => out
                    .stdout
                    .lines()
                    .filter(|l| l.starts_with('?'))
                    .filter_map(|l| l.get(8..).map(|s| s.trim().to_string()))
                    .collect(),
                _ => std::collections::HashSet::new(),
            };
        let untracked: Vec<String> = files
            .iter()
            .filter(|f| {
                std::path::PathBuf::from(&path).join(f.as_str()).exists()
                    && unversioned.contains(*f)
            })
            .cloned()
            .collect();
        if !untracked.is_empty() {
            svn::add(&path, &untracked, &exe).await?;
        }
        let operation = svn::commit(&path, &message, &files, &exe).await?;
        Ok(CommitResult { operation, commit_oid: None })
    }
}

#[tauri::command]
pub async fn push(
    store: State<'_, Store>,
    path: String, vcs: String) -> Result<OpResult, String> {
    ensure_write_project(&store, &path, &vcs)?;
    if vcs == "git" {
        // 网络错误不能证明远端未收到提交。尝试 push 即失效，不向后续调用承诺可撤销。
        let key = receipt_key(&path)?;
        COMMIT_RECEIPTS.lock().map_err(|_| "无法更新提交凭据")?.remove(&key);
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
    store: State<'_, Store>,
    path: String,
    vcs: String,
    settings: State<'_, SettingsMutex>,
) -> Result<crate::models::PullResult, String> {
    ensure_write_project(&store, &path, &vcs)?;
    let _update = update_guard::try_acquire(std::path::Path::new(&path))?;
    let r = if vcs == "git" {
        git::pull(&path).await
    } else {
        let exe = svn_exe(&settings).await?;
        svn::update(&path, &exe).await
    };
    let operation = r?;
    let warning = if operation.ok {
        tokio::task::spawn_blocking(move || {
            let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH)
                .map_err(|e| e.to_string())?.as_millis() as i64;
            crate::update_records::record_time(&crate::paths::data_root(), &path, now)
        }).await.map_err(|e| e.to_string()).and_then(|r| r).err()
    } else { None };
    Ok(crate::models::PullResult { operation, record_warning: warning })
}

#[tauri::command]
pub async fn check_remote_svn(
    store: State<'_, Store>,
    path: String,
    settings: State<'_, SettingsMutex>,
) -> Result<OpResult, String> {
    ensure_known_project(&store, &path)?;
    let exe = svn_exe(&settings).await?;
    svn::check_remote(&path, &exe).await
}

// ---------- 快捷打开 / 工具探测 ----------

// The argv elements stay separate all the way to Command::args (no shell quoting).
fn vscode_args(root: &str, file: Option<&str>, line: Option<u32>) -> Result<Vec<String>, String> {
    let Some(file) = file else {
        if line.is_some() { return Err("定位行号必须同时指定文件".into()); }
        return Ok(vec![root.to_owned()]);
    };
    if line == Some(0) { return Err("定位行号必须从 1 开始".into()); }
    crate::repo_path::validate_write_file(root, file)
        .map_err(|_| format!("不能打开 {file:?}：只允许项目内的普通文件，不支持链接、目录或非法路径"))?;
    let path = std::path::Path::new(root).join(file);
    let root = std::path::Path::new(root).canonicalize().map_err(|e| e.to_string())?;
    let target = path.canonicalize().map_err(|e| match e.kind() {
        std::io::ErrorKind::NotFound => format!("文件不存在：{file:?}"),
        _ => format!("无法访问文件 {file:?}：{e}"),
    })?;
    if !target.starts_with(&root) || !target.is_file() {
        return Err(format!("不是项目内的普通文件：{file:?}"));
    }
    // Keep normal Windows path spelling for the editor instead of introducing a verbatim prefix.
    let path = path.to_str().ok_or("VS Code 不支持此文件路径的编码")?;
    Ok(match line {
        Some(n) => vec!["--goto".into(), format!("{path}:{n}:1")],
        None => vec![path.to_owned()],
    })
}

#[cfg(test)]
#[path = "open_in_tests.rs"]
mod open_in_tests;

#[tauri::command]
pub async fn open_in(
    store: State<'_, Store>,
    path: String, target: String, file: Option<String>, line: Option<u32>,
    settings: State<'_, SettingsMutex>) -> Result<(), String> {
    ensure_known_project(&store, &path)?;
    if target != "vscode" && (file.is_some() || line.is_some()) {
        return Err("文件定位仅支持 VS Code".into());
    }
    match target.as_str() {
        "explorer" => proc::spawn_detached("explorer.exe", &[&path], None),
        "vscode" => {
            let args = vscode_args(&path, file.as_deref(), line)?;
            let configured = settings.lock().map_err(|_| "无法读取设置状态")?.vscode_path.clone();
            let exe = VSCODE_TOOL.resolve(configured, detect_vscode).await?
                .unwrap_or_else(|| if cfg!(windows) { "code.exe" } else { "code" }.into());
            // Windows implicitly runs .cmd/.bat through cmd.exe. Never pass a file to one.
            #[cfg(windows)]
            if !std::path::Path::new(&exe).extension().is_some_and(|x| x.eq_ignore_ascii_case("exe")) {
                return Err("请指定 VS Code 的 .exe 可执行文件，不支持脚本启动器".into());
            }
            proc::spawn_detached(&exe, &args.iter().map(String::as_str).collect::<Vec<_>>(), None)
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
pub async fn detect_tools() -> Result<ToolsInfo, String> {
    // 设置页的手动重新探测只更新自动发现值，不覆盖显式设置。
    SVN_TOOL.invalidate();
    VSCODE_TOOL.invalidate();
    let (svn_path, vscode_path) = tokio::try_join!(
        SVN_TOOL.resolve(None, detect_svn),
        VSCODE_TOOL.resolve(None, detect_vscode),
    )?;
    Ok(ToolsInfo { svn_path, vscode_path })
}

/// 读取仓库远程地址（规范化后）
#[tauri::command]
pub async fn get_remote_url(
    store: State<'_, Store>,
    path: String,
    vcs: String,
    settings: State<'_, SettingsMutex>,
) -> Result<String, String> {
    ensure_known_project(&store, &path)?;
    repo_browser_url(&path, &vcs, &settings).await.map(|url| url.into())
}

async fn repo_browser_url(path: &str, vcs: &str, settings: &SettingsMutex) -> Result<tauri::Url, String> {
    let raw = if vcs == "git" {
        git::normalize_remote_url(&git::remote_url(path).await?)
    } else {
        svn::repo_url(path, &svn_exe(settings).await?).await?
    };
    crate::browser::repository_url(&raw)
}

#[tauri::command]
pub fn open_external(url: String) -> Result<(), String> {
    crate::browser::open(crate::browser::external_url(&url)?)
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
    store: State<'_, Store>,
    path: String,
    vcs: String,
    settings: State<'_, SettingsMutex>,
) -> Result<(), String> {
    ensure_known_project(&store, &path)?;
    crate::browser::open(repo_browser_url(&path, &vcs, &settings).await?)
}

// ---------- helpers ----------

async fn svn_exe(settings: &SettingsMutex) -> Result<String, String> {
    let configured = settings.lock().map_err(|_| "无法读取设置状态")?.svn_path.clone();
    Ok(SVN_TOOL.resolve(configured, detect_svn).await?.unwrap_or_else(|| "svn".into()))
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
                    // Standard installs put the CLI in bin/ but the executable one level up.
                    for base in std::iter::once(dir.as_path()).chain(dir.parent()) {
                        let exe = base.join("Code.exe");
                        if exe.is_file() { return Some(exe.to_string_lossy().into_owned()); }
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
