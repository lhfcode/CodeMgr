use crate::models::{BranchInfo, DiffResult, FileChange, LogEntry, RepoStatus};
use crate::proc;

const TIMEOUT_FAST: u64 = 20;
const TIMEOUT_NET: u64 = 300;

async fn git(cwd: &str, args: &[&str], timeout_secs: u64) -> Result<proc::CmdOutput, String> {
    let mut full = vec![
        "-c",
        "core.quotepath=false",
        "-c",
        "i18n.logoutputencoding=utf-8",
    ];
    full.extend_from_slice(args);
    proc::run("git", &full, cwd, timeout_secs).await
}

/// 解析 porcelain v2 的 XY 状态字符为统一状态名
fn map_status(c: char) -> &'static str {
    match c {
        'A' => "added",
        'M' | 'T' => "modified",
        'D' => "deleted",
        'R' => "renamed",
        'C' => "copied",
        _ => "modified",
    }
}

pub async fn status(path: &str) -> RepoStatus {
    let mut st = RepoStatus {
        vcs: "git".into(),
        ..Default::default()
    };

    let out = match selected_git(path, None, &["status", "--porcelain=v2", "--branch", "-z", "-uall"]).await {
        Ok(s) => s,
        Err(e) => {
            st.error = Some(e);
            return st;
        }
    };

    let mut clean = true;
    // 收集未合并文件 (path, XY 码)，之后统一建模冲突类型/块数
    let mut unmerged: Vec<(String, String)> = Vec::new();

    let mut records = out.split_terminator('\0');
    while let Some(line) = records.next() {
        if let Some(name) = line.strip_prefix("# branch.head ") {
            st.branch = name.trim().to_string();
        } else if let Some(ab) = line.strip_prefix("# branch.ab ") {
            // 形如 "+2 -1"
            let mut it = ab.split_whitespace();
            if let Some(a) = it.next() {
                st.ahead = a.trim_start_matches('+').parse().unwrap_or(0);
            }
            if let Some(b) = it.next() {
                st.behind = b.trim_start_matches('-').parse().unwrap_or(0);
            }
        } else if let Some(rest) = line.strip_prefix("1 ") {
            // 1 <XY> <sub> <mH> <mI> <mW> <hH> <hI> <path>
            // strip 后共 8 个字段（path 可能含空格，占最后一段）
            let fields: Vec<&str> = rest.splitn(8, ' ').collect();
            if fields.len() == 8 {
                let xy = fields[0];
                let (x, y) = (xy.chars().next().unwrap_or('.'), xy.chars().nth(1).unwrap_or('.'));
                if x != '!' && y != '!' {
                    let staged = x != '.';
                    let status_name = if x == '.' { map_status(y) } else { map_status(x) };
                    clean = false;
                    st.changes.push(FileChange {
                        path: fields[7].to_string(),
                        status: status_name.to_string(),
                        staged,
                        conflict: false,
                        conflict_kind: String::new(),
                        conflict_blocks: None,
                    });
                }
            }
        } else if let Some(rest) = line.strip_prefix("2 ") {
            // 2 <XY> <sub> <mH> <mI> <mW> <hH> <hI> <X><score> <path>\t<origPath>
            let fields: Vec<&str> = rest.splitn(9, ' ').collect();
            if fields.len() == 9 {
                let xy = fields[0];
                let (x, y) = (xy.chars().next().unwrap_or('.'), xy.chars().nth(1).unwrap_or('.'));
                let new_path = fields[8].to_string();
                records.next(); // -z: rename 的原路径是下一个独立字段
                if x != '!' && y != '!' {
                    let staged = x != '.';
                    let status_name = if x == '.' { map_status(y) } else { map_status(x) };
                    clean = false;
                    st.changes.push(FileChange {
                        path: new_path,
                        status: status_name.to_string(),
                        staged,
                        conflict: false,
                        conflict_kind: String::new(),
                        conflict_blocks: None,
                    });
                }
            }
        } else if let Some(rest) = line.strip_prefix("u ") {
            // u <XY> <sub> <m1> <m2> <m3> <mW> <h1> <h2> <h3> <path>：未合并（冲突）
            let fields: Vec<&str> = rest.splitn(10, ' ').collect();
            if fields.len() == 10 {
                clean = false;
                unmerged.push((fields[9].to_string(), fields[0].to_string()));
            }
        } else if let Some(rest) = line.strip_prefix("? ") {
            clean = false;
            st.changes.push(FileChange {
                path: rest.to_string(),
                status: "untracked".into(),
                staged: false,
                conflict: false,
                conflict_kind: String::new(),
                conflict_blocks: None,
            });
        }
    }

    if !unmerged.is_empty() {
        match conflict_changes(path.into(), unmerged).await {
            Ok(changes) => st.changes.extend(changes),
            Err(e) => st.error = Some(format!("检查冲突文件失败：{e}")),
        }
    }

    st.conflict_count = st.changes.iter().filter(|c| c.conflict).count();
    st.clean = clean && st.changes.is_empty();
    st
}

/// Inspect each worktree file serially off the runtime, keeping at most one snapshot alive.
async fn conflict_changes(
    root: std::path::PathBuf,
    files: Vec<(String, String)>,
) -> Result<Vec<FileChange>, tokio::task::JoinError> {
    tokio::task::spawn_blocking(move || {
        files.into_iter().map(|(path, xy)| {
            let (kind, blocks) = match xy.as_str() {
                "DD" => ("deleted", None),
                "AU" | "UD" | "UA" | "DU" => ("delete_modify", None),
                _ => inspect_conflict(&root.join(&path)),
            };
            FileChange {
                path,
                status: "conflict".into(),
                staged: false,
                conflict: true,
                conflict_kind: kind.into(),
                conflict_blocks: blocks,
            }
        }).collect()
    }).await
}

fn inspect_conflict(path: &std::path::Path) -> (&'static str, Option<u32>) {
    use std::io::Read;
    // Don't intentionally follow conflict symlinks or open special files such as FIFOs.
    if !path.symlink_metadata().is_ok_and(|m| m.is_file()) {
        return ("text", None);
    }
    let Ok(mut f) = std::fs::File::open(path) else {
        return ("text", None);
    };
    let mut bytes = Vec::new();
    // One open, one pass: a NUL in Git's 8000-byte prefix needs no further I/O.
    if (&mut f).take(8000).read_to_end(&mut bytes).is_err() {
        return ("text", None);
    }
    if bytes.contains(&0) {
        return ("binary", None);
    }
    if f.read_to_end(&mut bytes).is_err() {
        return ("text", None);
    }
    let Ok(text) = std::str::from_utf8(&bytes) else {
        return ("binary", None);
    };
    // Borrow ranges directly. No display rows or cloned lines just to get a count.
    let count = super::strict_blocks(text).ok().and_then(|b| u32::try_from(b.len()).ok());
    ("text", count)
}

#[cfg(test)]
pub fn count_conflict_blocks(root: &str, file: &str) -> Option<u32> {
    inspect_conflict(&std::path::Path::new(root).join(file)).1
}

#[cfg(test)]
pub fn is_binary_file(root: &str, file: &str) -> bool {
    inspect_conflict(&std::path::Path::new(root).join(file)).0 == "binary"
}

#[cfg(test)]
#[path = "git_io_tests.rs"]
mod git_io_tests;

pub async fn diff(path: &str, file: &str, untracked: bool) -> Result<DiffResult, String> {
    let (root, preview_file) = (path.to_owned(), file.to_owned());
    tokio::task::spawn_blocking(move || super::check_preview_path(&root, &preview_file))
        .await.map_err(|e| e.to_string())??;
    if untracked {
        return super::untracked_preview(path, file).await;
    }
    let mut args = vec!["-c", "core.quotepath=false", "-c", "i18n.logoutputencoding=utf-8",
        "--literal-pathspecs", "diff", "--no-color", "--no-ext-diff", "--no-textconv", "--unified=3"];
    args.extend(["HEAD", "--", file]);
    let mut output = proc::run_preview("git", &args, path, TIMEOUT_FAST, super::PREVIEW_BYTES).await?;
    if !output.0.success() {
        // 只在没有 HEAD 时重试；有 HEAD 的命令错误必须保留。
        let head = git(path, &["rev-parse", "--verify", "--quiet", "HEAD"], TIMEOUT_FAST).await?;
        if head.code == Some(1) {
            let rev = args.len() - 3;
            // 空树 OID 随仓库哈希格式而异。stdin 由守卫接到 null，计算空树无需写对象。
            let empty = git(path, &["hash-object", "-t", "tree", "--stdin"], TIMEOUT_FAST).await?;
            if !empty.success() { return Err("无法确定新仓库的空树基准".into()); }
            args[rev] = empty.stdout.trim();
            output = proc::run_preview("git", &args, path, TIMEOUT_FAST, super::PREVIEW_BYTES).await?;
        }
    }
    super::tracked_preview(file, output)
}

pub async fn log(path: &str, limit: u32) -> Result<Vec<LogEntry>, String> {
    let out = git(
        path,
        &[
            "log",
            "--pretty=format:%h%x09%an%x09%ad%x09%s",
            "--date=format:%Y-%m-%d %H:%M",
            &format!("-n {}", limit),
        ],
        TIMEOUT_FAST,
    )
    .await?;
    if !out.success() {
        return Err(out.stderr.trim().to_string());
    }
    let mut entries = Vec::new();
    for line in out.stdout.lines() {
        let parts: Vec<&str> = line.splitn(4, '\t').collect();
        if parts.len() == 4 {
            entries.push(LogEntry {
                hash: parts[0].into(),
                author: parts[1].into(),
                date: parts[2].into(),
                message: parts[3].into(),
            });
        }
    }
    Ok(entries)
}

// This path handles machine data (NUL-delimited filenames and full object IDs).
// Never apply the console's GBK/lossy decoding to a path used for authorization.
async fn selected_git(
    path: &str,
    index: Option<&std::path::Path>,
    args: &[&str],
) -> Result<String, String> {
    let out = git_machine_output(path, index, args, TIMEOUT_NET).await?;
    checked_machine_output(out, args)
}

async fn git_machine_output(
    path: &str,
    index: Option<&std::path::Path>,
    args: &[&str],
    timeout: u64,
) -> Result<std::process::Output, String> {
    let mut cmd = tokio::process::Command::new("git");
    cmd.current_dir(path)
        .args(["--literal-pathspecs", "--no-replace-objects"])
        .args(args)
        .stdin(std::process::Stdio::null())
        .kill_on_drop(true);
    #[cfg(windows)]
    cmd.creation_flags(0x0800_0000);
    if let Some(idx) = index {
        cmd.env("GIT_INDEX_FILE", idx);
    }
    proc::run_output(cmd, timeout).await
}

fn checked_machine_output(out: std::process::Output, args: &[&str]) -> Result<String, String> {
    if !out.status.success() {
        return Err(format!(
            "{} {}",
            proc::decode(&out.stderr),
            proc::decode(&out.stdout)
        )
        .trim()
        .to_owned());
    }
    // A commit has already updated HEAD. Non-UTF-8 subject bytes must not
    // turn that success into a failure before publishing its index. Its ID
    // is ASCII and checked against rev-parse independently below.
    if args.contains(&"commit") && args.first() == Some(&"-c") {
        return Ok(String::from_utf8_lossy(&out.stdout).into_owned());
    }
    String::from_utf8(out.stdout).map_err(|_| "Git 输出不是 UTF-8，无法安全匹配所选路径".into())
}

async fn repo_metadata_path(path: &str, name: &str) -> Result<std::path::PathBuf, String> {
    let s = selected_git(
        path,
        None,
        &["rev-parse", "--path-format=absolute", "--git-path", name],
    )
    .await?;
    Ok(std::path::PathBuf::from(s.trim_end_matches(['\r', '\n'])))
}

// Use Git's own lock name. The private working index lives in that file; Git's
// normal lock/rename protocol on GIT_INDEX_FILE consequently uses index.lock.lock.
struct IndexLock(std::path::PathBuf);
impl IndexLock {
    fn acquire(index: &std::path::Path) -> Result<Self, String> {
        let mut name = index.as_os_str().to_owned();
        name.push(".lock");
        let lock = std::path::PathBuf::from(name);
        std::fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&lock)
            .map_err(|e| format!("无法锁定 Git 索引（请检查是否有其他 Git 操作）：{e}"))?;
        Ok(Self(lock))
    }
    // Move ownership of the lock into the copy job. Cancelling the async caller
    // must not release index.lock until the (possibly large) copy has finished.
    async fn snapshot(index: &std::path::Path, allow_missing: bool) -> Result<(Self, bool), String> {
        let index = index.to_owned();
        tokio::task::spawn_blocking(move || {
            let lock = Self::acquire(&index)?;
            match index.symlink_metadata() {
                Ok(meta) if meta.is_file() => {
                    std::fs::copy(&index, &lock.0).map_err(|e| e.to_string())?;
                    Ok((lock, true))
                }
                Ok(_) => Err("不支持非普通 Git 索引".into()),
                Err(e) if allow_missing && e.kind() == std::io::ErrorKind::NotFound => Ok((lock, false)),
                Err(e) => Err(e.to_string()),
            }
        }).await.map_err(|e| e.to_string())?
    }

    fn publish(mut self, index: &std::path::Path) -> Result<(), String> {
        std::fs::rename(&self.0, index).map_err(|e| format!("索引更新失败，请检查仓库：{e}"))?;
        // We no longer own index.lock: another Git process may acquire it now.
        self.0.clear();
        Ok(())
    }
}
impl Drop for IndexLock {
    fn drop(&mut self) {
        if !self.0.as_os_str().is_empty() {
            let _ = std::fs::remove_file(&self.0);
        }
    }
}

async fn staged_names(path: &str, idx: &std::path::Path) -> Result<String, String> {
    selected_git(
        path,
        Some(idx),
        &[
            "diff",
            "--cached",
            "--name-only",
            "--no-renames",
            "--no-relative",
            "--ignore-submodules=none",
            "--ita-visible-in-index",
            "-z",
            "--",
        ],
    )
    .await
}

fn full_oid(s: &str) -> bool {
    matches!(s.len(), 40 | 64)
        && s.bytes()
            .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
}

async fn require_repo_root(path: &str) -> Result<(), String> {
    if [
        "GIT_DIR",
        "GIT_WORK_TREE",
        "GIT_INDEX_FILE",
        "GIT_COMMON_DIR",
        "GIT_NAMESPACE",
    ]
    .iter()
    .any(|k| std::env::var_os(k).is_some())
        || selected_git(path, None, &["rev-parse", "--show-prefix"])
            .await?
            .trim_end_matches(['\r', '\n'])
            != ""
        || selected_git(path, None, &["rev-parse", "--is-inside-work-tree"])
            .await?
            .trim()
            != "true"
    {
        return Err("需要在没有 Git 路径覆盖的工作区根目录操作".into());
    }
    Ok(())
}

#[allow(dead_code)] // minimal VCS API; the command layer also needs a branch receipt
pub async fn commit_selected(
    path: &str,
    files: &[String],
    message: &str,
) -> Result<(String, String), String> {
    commit_selected_with_branch(path, files, message)
        .await
        .map(|(s, h, _)| (s, h))
}

pub async fn commit_selected_with_branch(
    path: &str,
    files: &[String],
    message: &str,
) -> Result<(String, String, Option<String>), String> {
    use std::{collections::HashSet, path::Path};
    if files.is_empty() || message.trim().is_empty() {
        return Err("请选择文件并填写提交信息".into());
    }
    require_repo_root(path).await?;
    let selected: HashSet<_> = files.iter().map(String::as_str).collect();
    for &f in &selected {
        if f.contains('\0')
            || f.split('/')
                .any(|p| p.is_empty() || matches!(p, "." | "..") || p.eq_ignore_ascii_case(".git"))
            || (cfg!(windows) && (f.contains('\\') || f.contains(':')))
            || tokio::fs::metadata(Path::new(path).join(f)).await.is_ok_and(|m| m.is_dir())
        {
            return Err(format!(
                "请选择工作区内的具体文件，不支持目录或非规范路径：{f:?}"
            ));
        }
    }
    // A pre-commit/commit-msg hook can stage additional paths after our last
    // check. Don't silently disable user policy or promise isolation in that case.
    let hooks = repo_metadata_path(path, "hooks").await?;
    for name in [
        "pre-commit",
        "prepare-commit-msg",
        "commit-msg",
        "post-index-change",
        "post-commit",
        "reference-transaction",
    ] {
        if tokio::fs::try_exists(hooks.join(name)).await.map_err(|e| e.to_string())? {
            return Err(format!(
                "检测到 {name} 钩子，无法保证提交范围；未提交，请使用 Git 客户端"
            ));
        }
    }
    let configured_hooks = git(
        path,
        &["config", "--get-regexp", r"^hook\..*\.event$"],
        TIMEOUT_FAST,
    )
    .await?;
    match configured_hooks.code {
        Some(1) => (), // no such configuration
        Some(0) => return Err("存在自定义 Git 钩子配置，未提交，请使用 Git 客户端".into()),
        _ => return Err(configured_hooks.all()),
    }
    let index = repo_metadata_path(path, "index").await?;
    let (lock, copied) = IndexLock::snapshot(&index, true).await?;
    let idx = Some(lock.0.as_path());
    if !copied {
        selected_git(path, idx, &["read-tree", "--empty"]).await?;
    }
    if !selected_git(path, idx, &["ls-files", "--unmerged", "-z"])
        .await?
        .is_empty()
    {
        return Err("仍有未解决冲突，未暂存或提交任何文件".into());
    }
    let check_scope = |names: &str| -> Result<(), String> {
        for name in names.split_terminator('\0') {
            if !selected.contains(name) {
                return Err(format!(
                    "存在未选择的暂存路径 {name:?}（重命名需要包含新旧路径），未提交"
                ));
            }
        }
        Ok(())
    };
    check_scope(&staged_names(path, &lock.0).await?)?;
    // A staged deletion already has no index/worktree entry for 'add' to match.
    let deleted = selected_git(
        path,
        idx,
        &[
            "diff",
            "--cached",
            "--name-only",
            "--no-renames",
            "--no-relative",
            "--diff-filter=D",
            "-z",
            "--",
        ],
    )
    .await?;
    let deleted: HashSet<_> = deleted.split_terminator('\0').collect();
    let mut add = vec!["add", "-A", "--"];
    for &f in &selected {
        if deleted.contains(f)
            && matches!(tokio::fs::symlink_metadata(Path::new(path).join(f)).await, Err(e) if e.kind() == std::io::ErrorKind::NotFound)
        {
            continue;
        }
        add.push(f);
    }
    if add.len() > 3 {
        selected_git(path, idx, &add).await?;
    }
    check_scope(&staged_names(path, &lock.0).await?)?;
    let output = selected_git(
        path,
        idx,
        &[
            "-c",
            "core.abbrev=no",
            "-c",
            "color.ui=false",
            "-c",
            "core.quotepath=true",
            "commit",
            "-m",
            message,
        ],
    )
    .await?;
    // Capture branch and HEAD before releasing the index lock. Once commit
    // succeeds the new index must be published even if reading the receipt fails.
    let branch = selected_git(path, None, &["symbolic-ref", "-q", "HEAD"])
        .await
        .ok()
        .map(|s| s.trim_end_matches(['\r', '\n']).to_owned())
        .filter(|s| s.starts_with("refs/heads/"));
    let head = selected_git(path, None, &["rev-parse", "--verify", "HEAD"]).await;
    lock.publish(&index).map_err(|e| format!("提交已完成但{e}"))?;
    // Read the ID printed by *this commit*, never offer undo for an unrelated
    // HEAD installed between process exit and a subsequent rev-parse.
    let head = head.map_err(|_| "提交已完成，但无法读取 HEAD；请刷新，不要重复提交")?;
    let head = head.trim();
    // The subject is user-controlled and can itself contain " <oid>]". Only
    // the first full ID token closing the summary header identifies this commit.
    let reported = output
        .lines()
        .next()
        .filter(|line| line.starts_with('['))
        .and_then(|line| {
            line.split_ascii_whitespace()
                .skip(1)
                .find_map(|word| word.strip_suffix(']').filter(|oid| full_oid(oid)))
        });
    if reported != Some(head) {
        return Err("提交已完成，但无法确认新 HEAD；请刷新，不要重复提交".into());
    }
    Ok((output.trim().to_owned(), head.to_owned(), branch))
}

#[allow(dead_code)] // minimal VCS API for callers without a branch receipt
pub async fn undo_expected_commit(path: &str, expected: &str) -> Result<String, String> {
    undo_checked(path, expected, None).await
}

pub async fn undo_on_branch(path: &str, expected: &str, branch: &str) -> Result<String, String> {
    undo_checked(path, expected, Some(branch)).await
}

async fn undo_checked(
    path: &str,
    expected: &str,
    expected_branch: Option<&str>,
) -> Result<String, String> {
    if !full_oid(expected) {
        return Err("必须提供完整、规范的提交 OID".into());
    }
    require_repo_root(path).await?;
    let index = repo_metadata_path(path, "index").await?;
    let _lock = IndexLock::acquire(&index)?; // exclude ordinary checkout/reset/commit
    let branch = selected_git(path, None, &["symbolic-ref", "-q", "HEAD"])
        .await
        .map_err(|_| "游离 HEAD 或无法确定当前分支，不能撤销")?;
    let branch = branch.trim_end_matches(['\r', '\n']);
    if expected_branch.is_some_and(|b| b != branch) {
        return Err("当前分支已变化，未撤销提交".into());
    }
    if !branch.starts_with("refs/heads/")
        || selected_git(path, None, &["rev-parse", "--verify", "HEAD"])
            .await?
            .trim()
            != expected
    {
        return Err("HEAD 已变化，未撤销提交".into());
    }
    // The receipt contains an OID, not the branch name. If multiple local
    // branch tips share it, a switch to a sibling branch is indistinguishable.
    if expected_branch.is_none() {
        let tips = selected_git(
            path,
            None,
            &[
                "for-each-ref",
                "--points-at",
                expected,
                "--format=%(refname)",
                "refs/heads/",
            ],
        )
        .await?;
        if tips.lines().ne(std::iter::once(branch)) {
            return Err("多个分支指向此提交，无法确认原分支，未撤销".into());
        }
    }
    let git_dir = index.parent().ok_or("无法定位工作树元数据")?;
    for marker in [
        "MERGE_HEAD",
        "CHERRY_PICK_HEAD",
        "REVERT_HEAD",
        "rebase-apply",
        "rebase-merge",
        "sequencer",
        "BISECT_START",
    ] {
        if tokio::fs::try_exists(git_dir.join(marker)).await.map_err(|e| e.to_string())?
        {
            return Err("仓库操作进行中，不能撤销".into());
        }
    }
    if !selected_git(path, None, &["ls-files", "--unmerged", "-z"])
        .await?
        .is_empty()
    {
        return Err("仓库有冲突，不能撤销".into());
    }
    let parents = selected_git(path, None, &["show", "-s", "--format=%P", expected, "--"]).await?;
    let parent = parents.trim();
    if !full_oid(parent) {
        return Err("不能撤销根提交或合并提交".into());
    }
    if !selected_git(
        path,
        None,
        &[
            "for-each-ref",
            "--count=1",
            "--format=%(refname)",
            "--contains",
            expected,
            "refs/remotes/",
        ],
    )
    .await?
    .is_empty()
    {
        return Err("已知远程分支包含此提交，不能撤销".into());
    }
    selected_git(
        path,
        None,
        &[
            "update-ref",
            "-m",
            "CodeMgr: undo selected commit",
            branch,
            parent,
            expected,
        ],
    )
    .await?;
    Ok("已撤销提交（保留暂存区和工作区）".into())
}

#[cfg(test)]
#[path = "git_selected_tests.rs"]
mod git_selected_tests;

pub async fn push(path: &str) -> Result<String, String> {
    let out = git(path, &["push"], TIMEOUT_NET).await?;
    if out.success() {
        Ok(out.all().trim().to_string())
    } else {
        Err(out.all().trim().to_string())
    }
}

pub async fn pull(path: &str) -> Result<crate::models::OpResult, String> {
    let out = git(path, &["pull", "--no-edit"], TIMEOUT_NET).await?;
    let all = out.all();
    let has_conflict = all.contains("CONFLICT");
    Ok(crate::models::OpResult {
        ok: out.success() && !has_conflict,
        output: all.trim().to_string(),
        has_conflict,
    })
}

/// 读取 origin 远程地址
pub async fn remote_url(path: &str) -> Result<String, String> {
    let out = git(path, &["remote", "get-url", "origin"], TIMEOUT_FAST).await?;
    if out.success() {
        Ok(out.stdout.trim().to_string())
    } else {
        Err(out.all().trim().to_string())
    }
}

/// 将 git 远程地址规范化为可在浏览器打开的 URL
/// git@host:path.git → https://host/path；去掉 .git 后缀
pub fn normalize_remote_url(raw: &str) -> String {
    let u = raw.trim().trim_end_matches('/');
    if let Some(rest) = u.strip_prefix("git@") {
        if let Some(pos) = rest.find(':') {
            let host = &rest[..pos];
            let path = rest[pos + 1..].trim_start_matches('/');
            let path = path.strip_suffix(".git").unwrap_or(path);
            return format!("https://{}/{}", host, path);
        }
    }
    let trimmed = u.strip_suffix(".git").unwrap_or(u);
    trimmed.to_string()
}


/// pull 前冲突预判：merge-tree 干跑 HEAD vs 上游分支
/// 返回 Some(冲突文件列表)；None = 无法预判（无上游 / git 版本不支持）
pub async fn predict_pull_conflicts(path: &str) -> Result<Option<Vec<String>>, String> {
    // 只比较本地记录的上游快照，不刷新远端。
    let up = git(
        path,
        &["--no-lazy-fetch", "rev-parse", "--verify", "@{upstream}^{commit}"],
        TIMEOUT_FAST,
    )
    .await?;
    if !up.success() || !full_oid(up.stdout.trim()) {
        return Ok(None);
    }
    let out = git_machine_output(
        path,
        None,
        &[
            "--no-lazy-fetch",
            "merge-tree",
            "--write-tree",
            "--name-only",
            "--no-messages",
            "-z",
            "HEAD",
            up.stdout.trim(),
        ],
        TIMEOUT_FAST,
    )
    .await?;
    // 退出码 1 = 有冲突；0 = 干净。冲突但无路径时不能宣称干净。
    if out.status.code() == Some(1) {
        Ok(std::str::from_utf8(&out.stdout).ok().and_then(predicted_conflict_paths))
    } else if out.status.success() {
        Ok(Some(Vec::new()))
    } else {
        Ok(None)
    }
}

fn predicted_conflict_paths(output: &str) -> Option<Vec<String>> {
    let mut records = output.strip_suffix('\0')?.split('\0');
    if !full_oid(records.next()?) {
        return None;
    }
    let paths: Vec<_> = records.map(str::to_string).collect();
    (!paths.is_empty() && paths.iter().all(|p| !p.is_empty())).then_some(paths)
}

/// manual 冲突（二进制/删除/一侧删一侧改）按侧快速解决
/// side: "ours" | "theirs"
pub async fn resolve_manual_side(
    path: &str,
    file: &str,
    side: &str,
    _kind: &str, // UI 快照仅用于展示，不决定索引操作。
) -> Result<String, String> {
    let (wanted, checkout) = match side {
        "ours" => ("2", "--ours"),
        "theirs" => ("3", "--theirs"),
        _ => return Err("未知的冲突侧".into()),
    };
    require_repo_root(path).await?;
    // 读取与写入使用同一份锁定的索引，防止检查之后另一 Git 操作先解决冲突。
    let index = repo_metadata_path(path, "index").await?;
    let (lock, _) = IndexLock::snapshot(&index, false).await?;
    let idx = Some(lock.0.as_path());
    let entries = selected_git(path, idx, &["ls-files", "--unmerged", "-z", "--", file]).await?;
    let mut has_selected = false;
    if entries.is_empty() {
        return Err("文件已不在冲突索引中，请刷新".into());
    }
    for entry in entries.split_terminator('\0') {
        let (meta, name) = entry.split_once('\t').ok_or("无效的 Git 索引记录")?;
        let stage = meta.rsplit_once(' ').map(|(_, s)| s);
        if name != file || !matches!(stage, Some("1" | "2" | "3")) {
            return Err("请选择一个精确的冲突文件路径".into());
        }
        has_selected |= stage == Some(wanted);
    }
    if tokio::fs::symlink_metadata(std::path::Path::new(path).join(file)).await.is_ok_and(|m| m.is_dir()) {
        return Err("拒绝按文件操作目录，请使用 Git 客户端处理".into());
    }
    let message = if has_selected {
        selected_git(path, idx, &["checkout", checkout, "--", file]).await?;
        selected_git(path, idx, &["add", "--", file]).await?;
        "已接受所选版本并标记解决"
    } else {
        selected_git(path, idx, &["rm", "--quiet", "--", file]).await?;
        "已接受删除并标记解决"
    };
    lock.publish(&index)?;
    Ok(message.into())
}

#[cfg(test)]
#[path = "git_manual_side_tests.rs"]
mod git_manual_side_tests;

/// 撤销冲突解决：重建未合并状态（merge 进行中可用 checkout -m）
pub async fn unresolve(path: &str, file: &str) -> Result<String, String> {
    let (root, target) = (path.to_owned(), file.to_owned());
    tokio::task::spawn_blocking(move || crate::repo_path::validate_write_file(&root, &target))
        .await.map_err(|e| e.to_string())??;
    require_repo_root(path).await?;
    let records = selected_git(path, None, &["ls-files", "--resolve-undo", "-z", "--", file]).await?;
    if records.is_empty() || !records.split_terminator('\0').all(|r| r.split_once('\t').is_some_and(|(_, p)| p == file)) {
        return Err("没有该文件的解决前索引记录，未改动工作区".into());
    }
    let dirty = selected_git(path, None, &["status", "--porcelain=v1", "--untracked-files=all", "-z", "--", file]).await?;
    if dirty.split_terminator('\0').any(|r| r.as_bytes().get(1) != Some(&b' ')) {
        return Err("文件有未暂存的改动或冲突，请先备份，未恢复冲突".into());
    }
    selected_git(path, None, &["checkout", "-m", "--", file]).await?;
    Ok("已恢复冲突状态".into())
}

/// 递归计算目录大小（字节）
pub fn dir_size_bytes(dir: &std::path::Path) -> u64 {
    let mut total = 0u64;
    if let Ok(rd) = std::fs::read_dir(dir) {
        for e in rd.flatten() {
            let Ok(meta) = e.metadata() else { continue };
            if meta.is_file() {
                total += meta.len();
            } else if meta.is_dir() {
                total += dir_size_bytes(&e.path());
            }
        }
    }
    total
}

fn diagnosis_error(command: &str, out: &proc::CmdOutput) -> String {
    let code = out.code.map_or_else(|| "signal".into(), |v| v.to_string());
    format!("git {command} ({code}): {}", out.stderr.trim())
}

async fn diagnosis_refs(path: &str, namespace: &str, format: &str) -> Result<String, String> {
    let out = git(path, &["for-each-ref", namespace, format], TIMEOUT_FAST).await?;
    // Git may skip a broken ref with only a warning and still exit 0. Such a
    // partial inventory cannot justify a clean diagnosis either.
    if !out.success() || !out.stderr.trim().is_empty() {
        return Err(diagnosis_error(&format!("for-each-ref {namespace}"), &out));
    }
    Ok(out.stdout)
}

async fn unborn_head(path: &str) -> Result<bool, String> {
    let head = git(path, &["symbolic-ref", "--quiet", "HEAD"], TIMEOUT_FAST).await?;
    let branch = head.stdout.trim_end();
    if !head.success() || !branch.starts_with("refs/heads/") {
        return Ok(false);
    }
    let check = git(path, &["show-ref", "--verify", "--quiet", branch], TIMEOUT_FAST).await?;
    Ok(check.code == Some(1) && check.stderr.is_empty())
}

/// git 仓库诊断：体积 / 最近提交 / 不活跃分支(>90天) / 本地远程重名分支
/// 注意：size_mb 由调用方以 spawn_blocking 计算后填入（避免阻塞 async runtime）
pub async fn diagnose_git(path: &str) -> Result<crate::models::Diagnosis, String> {
    let mut diag = crate::models::Diagnosis::default();
    let last = git(path, &["log", "-1", "--no-show-signature", "--format=%ad", "--date=format:%Y-%m-%d %H:%M", "HEAD", "--"], TIMEOUT_FAST).await?;
    if last.success() {
        let date = last.stdout.trim();
        if !date.is_empty() {
            diag.last_commit_date = Some(date.to_owned());
        }
    } else if !unborn_head(path).await? {
        return Err(diagnosis_error("log HEAD", &last));
    }

    let refs = diagnosis_refs(path, "refs/heads", "--format=%(refname:lstrip=2)%00%(committer)%00%(committerdate:format:%Y-%m-%d)").await?;
    let remotes = diagnosis_refs(path, "refs/remotes/origin", "--format=%(refname:lstrip=3)%00%(symref)").await?;
    let remote_names: std::collections::HashSet<_> = remotes.lines()
        .filter_map(|row| row.strip_suffix('\0')) // omit symbolic origin/HEAD
        .collect();
    let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH)
        .map_err(|e| format!("无法读取当前时间：{e}"))?.as_secs();
    for row in refs.lines() {
        let mut fields = row.split('\0');
        let (Some(name), Some(committer), Some(date)) = (fields.next(), fields.next(), fields.next()) else {
            continue;
        };
        if remote_names.contains(name) {
            diag.duplicate_branches.push(name.to_owned());
        }
        // %(committerdate:unix) itself can render a malformed header as 0.
        // Read the timestamp following the email instead; a real 0 remains valid.
        let ts = committer.rsplit_once("> ")
            .and_then(|(_, stamp)| stamp.split_once(' '))
            .filter(|(_, zone)| zone.len() == 5 && zone.starts_with(['+', '-'])
                && zone.as_bytes()[1..].iter().all(u8::is_ascii_digit))
            .and_then(|(seconds, _)| seconds.parse::<u64>().ok());
        if !date.is_empty() && ts.is_some_and(|ts| now.saturating_sub(ts) > 90 * 24 * 3600) {
            diag.inactive_branches.push(BranchInfo { name: name.to_owned(), last_commit: date.to_owned() });
        }
    }
    Ok(diag)
}

#[cfg(test)]
#[path = "git_diagnosis_tests.rs"]
mod git_diagnosis_tests;

/// 上次拉取时间：.git/FETCH_HEAD 的 mtime
pub fn fetch_head_mtime(path: &str) -> Option<i64> {
    let fh = std::path::PathBuf::from(path).join(".git").join("FETCH_HEAD");
    let meta = std::fs::metadata(&fh).ok()?;
    meta.modified()
        .ok()?
        .duration_since(std::time::UNIX_EPOCH)
        .ok()
        .map(|d| d.as_millis() as i64)
}
