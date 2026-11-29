use crate::models::{DiffResult, FileChange, LogEntry, RepoStatus};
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
                    });
                }
            }
        } else if let Some(rest) = line.strip_prefix("u ") {
            // u <XY> <sub> <m1> <m2> <m3> <mW> <h1> <h2> <h3> <path>：未合并（冲突）
            let fields: Vec<&str> = rest.splitn(10, ' ').collect();
            if fields.len() == 10 {
                clean = false;
                st.changes.push(FileChange {
                    path: fields[9].to_string(),
                    status: "conflict".into(),
                    staged: false,
                    conflict: true,
                });
            }
        } else if let Some(rest) = line.strip_prefix("? ") {
            clean = false;
            st.changes.push(FileChange {
                path: rest.to_string(),
                status: "untracked".into(),
                staged: false,
                conflict: false,
            });
        }
    }

    st.conflict_count = st.changes.iter().filter(|c| c.conflict).count();
    st.clean = clean && st.changes.is_empty();
    st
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
