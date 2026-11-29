use crate::models::{BranchInfo, DiffResult, FileChange, LogEntry, RepoStatus};
use crate::proc;
use std::collections::HashMap;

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

    let out = match git(
        path,
        &["status", "--porcelain=v2", "--branch"],
        TIMEOUT_FAST,
    )
    .await
    {
        Ok(o) if o.success() => o,
        Ok(o) => {
            st.error = Some(format!("git status 失败: {}", o.stderr.trim()));
            return st;
        }
        Err(e) => {
            st.error = Some(e);
            return st;
        }
    };

    let mut clean = true;
    // 收集未合并文件 (path, XY 码)，之后统一建模冲突类型/块数
    let mut unmerged: Vec<(String, String)> = Vec::new();

    for line in out.stdout.lines() {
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
                let new_path = fields[8].split('\t').next().unwrap_or("").to_string();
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

    // 冲突精确建模：XY 码定类型，diff --check 数块数，numstat 识别二进制
    if !unmerged.is_empty() {
        let marker_counts = leftover_marker_counts(path).await;
        let binaries = binary_conflict_files(path, &unmerged).await;
        for (p, xy) in &unmerged {
            let kind = match xy.as_str() {
                "DD" => "deleted",
                "AU" | "UD" | "UA" | "DU" => "delete_modify",
                "AA" => {
                    if binaries.contains(p) {
                        "binary"
                    } else {
                        "text"
                    }
                }
                _ => {
                    if binaries.contains(p) {
                        "binary"
                    } else {
                        "text"
                    }
                }
            };
            let blocks = if kind == "text" {
                marker_counts.get(p).copied()
            } else {
                None
            };
            st.changes.push(FileChange {
                path: p.clone(),
                status: "conflict".into(),
                staged: false,
                conflict: true,
                conflict_kind: kind.into(),
                conflict_blocks: blocks,
            });
        }
    }

    st.conflict_count = st.changes.iter().filter(|c| c.conflict).count();
    st.clean = clean && st.changes.is_empty();
    st
}

/// `git diff --check` 统计每个冲突文件的 leftover conflict marker 行数
/// 冲突块数 ≈ marker 行数 / 3（<<<<<<< ======= >>>>>>> 各一行）
async fn leftover_marker_counts(path: &str) -> HashMap<String, u32> {
    let mut map = HashMap::new();
    let out = match git(path, &["diff", "--check"], TIMEOUT_FAST).await {
        Ok(o) if o.success() => o,
        _ => return map,
    };
    for line in out.stdout.lines() {
        // 形如 "path:line: leftover conflict marker"
        if !line.contains("leftover conflict marker") {
            continue;
        }
        if let Some(idx) = line.rfind(':') {
            // 去掉 ":line: leftover..."，剩下 path
            let before_line = &line[..idx];
            let path_end = before_line.rfind(':').unwrap_or(before_line.len());
            let file = &line[..path_end];
            *map.entry(file.to_string()).or_insert(0) += 1;
        }
    }
    map
}

/// 识别二进制冲突文件（numstat 中 added/deleted 为 "-"）
async fn binary_conflict_files(path: &str, unmerged: &[(String, String)]) -> Vec<String> {
    let out = match git(path, &["diff", "--numstat"], TIMEOUT_FAST).await {
        Ok(o) if o.success() => o,
        _ => return Vec::new(),
    };
    let unmerged_set: std::collections::HashSet<&str> =
        unmerged.iter().map(|(p, _)| p.as_str()).collect();
    out.stdout
        .lines()
        .filter(|l| l.starts_with("-\t-\t"))
        .filter_map(|l| l.splitn(3, '\t').nth(2))
        .filter(|p| unmerged_set.contains(*p))
        .map(|p| p.to_string())
        .collect()
}

pub async fn diff(path: &str, file: &str, untracked: bool) -> Result<DiffResult, String> {
    let file = file.to_string();
    if untracked {
        let base = path.to_string();
        let rel = file.clone();
        let full = tokio::task::spawn_blocking(move || std::fs::read_to_string(path_join(&base, &rel)))
            .await
            .map_err(|e| e.to_string())?
            .unwrap_or_default();
        return Ok(DiffResult {
            file,
            text: String::new(),
            untracked: true,
            full_content: Some(full),
        });
    }

    let out = git(
        path,
        &["diff", "--no-color", "--unified=3", "HEAD", "--", &file],
        TIMEOUT_FAST,
    )
    .await?;
    if !out.success() {
        // HEAD 不存在（空仓库首次提交）时退回到工作区 diff
        let out2 = git(
            path,
            &["diff", "--no-color", "--unified=3", "--", &file],
            TIMEOUT_FAST,
        )
        .await?;
        return Ok(DiffResult {
            file,
            text: out2.stdout,
            untracked: false,
            full_content: None,
        });
    }
    Ok(DiffResult {
        file,
        text: out.stdout,
        untracked: false,
        full_content: None,
    })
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

pub async fn stage(path: &str, files: &[String]) -> Result<String, String> {
    let mut args = vec!["add".to_string(), "--".to_string()];
    args.extend(files.iter().cloned());
    let refs: Vec<&str> = args.iter().map(|s| s.as_str()).collect();
    let out = git(path, &refs, TIMEOUT_FAST).await?;
    if out.success() {
        Ok("已暂存所选文件".into())
    } else {
        Err(out.all().trim().to_string())
    }
}

pub async fn unstage(path: &str, files: &[String]) -> Result<String, String> {
    let mut args = vec!["reset".to_string(), "HEAD".to_string(), "--".to_string()];
    args.extend(files.iter().cloned());
    let refs: Vec<&str> = args.iter().map(|s| s.as_str()).collect();
    let out = git(path, &refs, TIMEOUT_FAST).await?;
    if out.success() {
        Ok("已取消暂存".into())
    } else {
        Err(out.all().trim().to_string())
    }
}

pub async fn commit(path: &str, message: &str) -> Result<String, String> {
    let out = git(path, &["commit", "-m", message], TIMEOUT_NET).await?;
    if out.success() {
        Ok(out.stdout.trim().to_string())
    } else {
        Err(out.all().trim().to_string())
    }
}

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

/// 冲突解决后标记（git add 使其进入已解决状态）
pub async fn mark_resolved(path: &str, files: &[String]) -> Result<String, String> {
    stage(path, files).await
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

fn path_join(base: &str, rel: &str) -> String {
    let mut p = std::path::PathBuf::from(base);
    p.push(rel);
    p.to_string_lossy().into_owned()
}

/// 读取 unmerged 文件的 stage 内容：0=base(:1) 1=ours(:2) 2=theirs(:3)
pub async fn stage_content(path: &str, file: &str, stage: u32) -> Result<String, String> {
    let n = match stage {
        0 => "1",
        1 => "2",
        2 => "3",
        _ => return Err("无效 stage".into()),
    };
    let out = git(path, &["show", &format!(":{}:{}", n, file)], TIMEOUT_FAST).await?;
    if out.success() {
        Ok(out.stdout)
    } else {
        Err(format!("stage {} 不存在: {}", n, file))
    }
}

/// pull 前冲突预判：merge-tree 干跑 HEAD vs 上游分支
/// 返回 Some(冲突文件列表)；None = 无法预判（无上游 / git 版本不支持）
pub async fn predict_pull_conflicts(path: &str) -> Result<Option<Vec<String>>, String> {
    // 先确认有上游
    let up = git(path, &["rev-parse", "--abbrev-ref", "--symbolic-full-name", "@{upstream}"], TIMEOUT_FAST).await?;
    if !up.success() {
        return Ok(None);
    }
    let out = git(
        path,
        &[
            "merge-tree",
            "--write-tree",
            "--name-only",
            "HEAD",
            up.stdout.trim(),
        ],
        TIMEOUT_FAST,
    )
    .await?;
    // 退出码 1 = 有冲突；0 = 干净
    if out.code == Some(1) {
        let files: Vec<String> = out
            .stdout
            .lines()
            .skip(1) // 第一行是 write-tree 的 tree oid
            .filter(|l| !l.trim().is_empty())
            .map(|l| l.to_string())
            .collect();
        Ok(Some(files))
    } else if out.success() {
        Ok(Some(Vec::new()))
    } else {
        Ok(None)
    }
}

/// manual 冲突（二进制/删除/一侧删一侧改）按侧快速解决
/// side: "ours" | "theirs"
pub async fn resolve_manual_side(
    path: &str,
    file: &str,
    side: &str,
    kind: &str,
) -> Result<String, String> {
    // 记录是否为"删除侧"选择
    let ours_is_delete = matches!(kind, "DD" | "UD" | "DU");
    let theirs_is_delete = matches!(kind, "DD" | "AU" | "UA");

    let accept_delete = match side {
        "ours" => ours_is_delete,
        _ => theirs_is_delete,
    };

    if accept_delete {
        // 接受删除：工作区可能已无文件（双方删除）→ 直接 add 记录删除；否则 git rm
        let exists = std::path::PathBuf::from(path).join(file).exists();
        if exists {
            let out = git(path, &["rm", "--quiet", "--", file], TIMEOUT_FAST).await?;
            if !out.success() {
                return Err(out.all().trim().to_string());
            }
            Ok("已接受删除并标记解决".into())
        } else {
            stage(path, &[file.to_string()]).await?;
            Ok("已接受删除并标记解决".into())
        }
    } else {
        let out = git(path, &["checkout", &format!("--{}", side), "--", file], TIMEOUT_FAST).await?;
        if !out.success() {
            return Err(out.all().trim().to_string());
        }
        stage(path, &[file.to_string()]).await
    }
}

/// 撤销冲突解决：重建未合并状态（merge 进行中可用 checkout -m）
pub async fn unresolve(path: &str, file: &str) -> Result<String, String> {
    let out = git(path, &["checkout", "-m", "--", file], TIMEOUT_FAST).await?;
    if out.success() {
        Ok("已恢复冲突状态".into())
    } else {
        Err(out.all().trim().to_string())
    }
}

/// 撤销最近一次提交（保留改动在暂存区）
pub async fn undo_commit(path: &str) -> Result<String, String> {
    let out = git(path, &["reset", "--soft", "HEAD~1"], TIMEOUT_FAST).await?;
    if out.success() {
        Ok("已撤销最近一次提交（改动保留在暂存区）".into())
    } else {
        Err(out.all().trim().to_string())
    }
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

/// git 仓库诊断：体积 / 最近提交 / 不活跃分支(>90天) / 本地远程重名分支
pub async fn diagnose_git(path: &str) -> Result<crate::models::Diagnosis, String> {
    let mut diag = crate::models::Diagnosis::default();

    // .git 目录体积
    let git_dir = std::path::PathBuf::from(path).join(".git");
    diag.size_mb = (dir_size_bytes(&git_dir) as f64) / 1024.0 / 1024.0;

    // HEAD 最近提交时间
    let last = git(path, &["log", "-1", "--format=%ad", "--date=format:%Y-%m-%d %H:%M"], TIMEOUT_FAST).await?;
    if last.success() {
        diag.last_commit_date = Some(last.stdout.trim().to_string());
    }

    // 本地分支 + 最后提交时间
    let refs = git(
        path,
        &[
            "for-each-ref",
            "refs/heads",
            "--format=%(refname:short)%00%(committerdate:unix)%00%(committerdate:format:%Y-%m-%d)",
        ],
        TIMEOUT_FAST,
    )
    .await?;
    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs() as i64)
        .unwrap_or(0);
    let mut local_names: Vec<String> = Vec::new();
    for line in refs.stdout.lines() {
        let parts: Vec<&str> = line.split('\u{0}').collect();
        if parts.len() < 3 {
            continue;
        }
        let name = parts[0].to_string();
        let ts: i64 = parts[1].parse().unwrap_or(0);
        local_names.push(name.clone());
        if now - ts > 90 * 24 * 3600 {
            diag.inactive_branches.push(BranchInfo {
                name,
                last_commit: parts[2].to_string(),
            });
        }
    }

    // 远程分支，找与本地重名的
    let rrefs = git(
        path,
        &["for-each-ref", "refs/remotes/origin", "--format=%(refname:short)"],
        TIMEOUT_FAST,
    )
    .await?;
    let remote_set: std::collections::HashSet<&str> =
        rrefs.stdout.lines().map(|l| l.trim()).collect();
    for name in &local_names {
        if remote_set.contains(name.as_str()) {
            diag.duplicate_branches.push(name.clone());
        }
    }

    Ok(diag)
}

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
