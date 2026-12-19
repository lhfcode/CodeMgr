use crate::models::{DiffResult, FileChange, LogEntry, RepoStatus};
use crate::proc;

const TIMEOUT_FAST: u64 = 30;
const TIMEOUT_NET: u64 = 600;

pub async fn run_svn(
    exe: &str,
    args: &[&str],
    cwd: &str,
    timeout_secs: u64,
) -> Result<proc::CmdOutput, String> {
    proc::run(exe, args, cwd, timeout_secs).await
}

/// svn status has seven fixed ASCII columns followed by one separator; do not trim the path.
fn status_entry(line: &str) -> Option<FileChange> {
    let b = line.as_bytes();
    if b.len() <= 8
        || b[7] != b' '
        || !b" ACDIMRX?!~".contains(&b[0])
        || !b" CM".contains(&b[1])
        || !b" L".contains(&b[2])
        || !b" +".contains(&b[3])
        || !b" SX".contains(&b[4])
        || !b" KOTB".contains(&b[5])
        || !b" C".contains(&b[6])
    {
        return None;
    }
    let kind = if b[6] == b'C' {
        "tree"
    } else if b[1] == b'C' {
        "property"
    } else if b[0] == b'C' {
        "text"
    } else {
        ""
    };
    let status = if !kind.is_empty() {
        "conflict"
    } else {
        match b[0] {
            b'M' | b'~' => "modified",
            b'A' => "added",
            b'D' => "deleted",
            b'R' => "replaced",
            b'?' => "untracked",
            b'!' => "missing",
            b' ' if b[1] == b'M' => "modified",
            _ => return None,
        }
    };
    Some(FileChange {
        path: line[8..].into(),
        status: status.into(),
        staged: false,
        conflict: !kind.is_empty(),
        conflict_kind: kind.into(),
        conflict_blocks: None,
    })
}

// A content C alone can mean binary. SVN decides whether to merge by MIME type;
// even ASCII bytes (and literal marker-looking lines) may be application/octet-stream.
async fn text_blocks(root: &str, file: &str, exe: &str) -> Option<u32> {
    let target = format!("{file}@");
    let mime = run_svn(
        exe,
        &["propget", "svn:mime-type", "--", &target],
        root,
        TIMEOUT_FAST,
    )
    .await
    .ok()?;
    if mime.success() {
        let mime = mime.stdout.trim();
        if !mime.starts_with("text/") && !matches!(mime, "image/x-xbitmap" | "image/x-xpixmap") {
            return None;
        }
    } else if !mime.stderr.contains("W200017") {
        return None;
    } // property absent
    let p = std::path::Path::new(root).join(file);
    tokio::task::spawn_blocking(move || {
        if !std::fs::symlink_metadata(&p).ok()?.is_file() {
            return None;
        }
        let s = std::fs::read_to_string(p).ok()?;
        if s.as_bytes().contains(&0) {
            return None;
        }
        // Invalid markers still denote a text conflict with zero editable blocks.
        Some(super::strict_blocks(&s).map_or(0, |blocks| blocks.len() as u32))
    })
    .await
    .ok()?
}

pub async fn editable_conflict(root: &str, file: &str, exe: &str) -> Result<bool, String> {
    let target = format!("{file}@");
    let out = run_svn(
        exe,
        &["status", "--depth", "empty", "--", &target],
        root,
        TIMEOUT_FAST,
    )
    .await?;
    if !out.success() {
        return Err(out.all());
    }
    let mut entries = out.stdout.lines().filter_map(status_entry);
    if entries.next().is_some_and(|c| {
        c.conflict_kind == "text" && std::path::Path::new(&c.path) == std::path::Path::new(file)
    }) && entries.next().is_none() {
        // Inability to verify MIME/working bytes is not proof that the conflict went away.
        return text_blocks(root, file, exe).await.map(|_| true)
            .ok_or_else(|| "无法确认是可安全编辑的 SVN 文本冲突，请刷新或使用 SVN 工具处理".into());
    }
    Ok(false)
}

#[cfg(test)]
async fn require_text_conflict(root: &str, file: &str, exe: &str) -> Result<(), String> {
    editable_conflict(root, file, exe).await?.then_some(()).ok_or_else(|| "文件不处于 SVN 文本冲突状态".into())
}

// svn info --xml on cwd emits one entry. Limit attribute lookup to its opening tag:
// nested <commit revision="..."> is the last-changed revision, a different value.
fn info_branch(xml: &str) -> Option<String> {
    let (_, entry) = xml.split_once("<entry")?;
    let (head, body) = entry.split_once('>')?;
    let (body, _) = body.split_once("</entry>")?;
    let rev = head.split_ascii_whitespace().find_map(|attr| {
        attr.strip_prefix("revision=\"")?.strip_suffix('"')
    })?;
    if rev.is_empty() || !rev.bytes().all(|c| c.is_ascii_digit()) {
        return None;
    }
    let url = extract_tag(body, "url").unwrap_or_default();
    let url = xml_unescape(url.trim());
    match url.trim_end_matches('/').rsplit('/').next() {
        Some(segment) if !segment.is_empty() => Some(format!("r{rev} · {segment}")),
        _ => Some(format!("r{rev}")),
    }
}

pub async fn status(path: &str, exe: &str) -> RepoStatus {
    let mut st = RepoStatus {
        vcs: "svn".into(),
        ..Default::default()
    };

    // Read working revision (not last-changed revision) and URL for cwd in one process.
    match run_svn(exe, &["info", "--xml"], path, TIMEOUT_FAST).await {
        Ok(out) if out.success() => match info_branch(&out.stdout) {
            Some(branch) => st.branch = branch,
            None => st.error = Some("svn info 未返回有效的工作副本版本".into()),
        },
        Ok(out) => st.error = Some(format!("svn info 失败: {}", out.all().trim())),
        Err(e) => st.error = Some(e),
    }

    let out = match run_svn(exe, &["status"], path, TIMEOUT_FAST).await {
        Ok(o) if o.success() => o,
        Ok(o) => {
            st.error = Some(format!("svn status 失败: {}", o.all().trim()));
            return st;
        }
        Err(e) => {
            st.error = Some(e);
            return st;
        }
    };

    for mut change in out.stdout.lines().filter_map(status_entry) {
        if change.conflict_kind == "text" {
            change.conflict_blocks = text_blocks(path, &change.path, exe).await;
            if change.conflict_blocks.is_none() {
                change.conflict_kind = "binary".into();
            }
        }
        st.changes.push(change);
    }
    st.conflict_count = st.changes.iter().filter(|c| c.conflict).count();
    st.clean = st.error.is_none() && st.changes.is_empty();
    st
}

pub async fn diff(
    path: &str,
    file: &str,
    untracked: bool,
    exe: &str,
) -> Result<DiffResult, String> {
    super::check_preview_path(path, file)?;
    if untracked {
        return super::untracked_preview(path, file).await;
    }
    // 单目标工作区 diff 将 @ 视作文件名的一部分；./ 强制本地目标。
    let target = format!("./{file}");
    let out = proc::run_preview(exe, &["diff", "--internal-diff", "--depth", "empty", "--", &target],
        path, TIMEOUT_FAST, super::PREVIEW_BYTES).await?;
    super::tracked_preview(file, out)
}

pub async fn log(path: &str, limit: u32, exe: &str) -> Result<Vec<LogEntry>, String> {
    let out = run_svn(
        exe,
        &["log", "--xml", "-l", &limit.to_string()],
        path,
        TIMEOUT_FAST,
    )
    .await?;
    if !out.success() {
        return Err(out.all().trim().to_string());
    }
    Ok(parse_log_xml(&out.stdout))
}

/// 解析 `svn log --xml` 输出（结构固定，手写轻量解析）
/// 注意：属性可能与标签不同行，如 `<logentry\n   revision="5">`
fn parse_log_xml(xml: &str) -> Vec<LogEntry> {
    let mut entries = Vec::new();
    let mut rest = xml;
    while let Some(pos) = rest.find("<logentry") {
        let seg_start = &rest[pos..];
        let seg_end = seg_start
            .find("</logentry>")
            .map(|i| i + "</logentry>".len());
        let seg = match seg_end {
            Some(e) => &seg_start[..e],
            None => break,
        };
        let hash = extract_attr(seg, "<logentry", "revision");
        let author = extract_tag(seg, "author").unwrap_or_default();
        let date = extract_tag(seg, "date").unwrap_or_default();
        let message = extract_tag(seg, "msg").unwrap_or_default();
        entries.push(LogEntry {
            hash: format!("r{}", hash),
            author,
            date: format_svn_date(&date),
            message: xml_unescape(&message),
        });
        let consumed = seg_start.as_ptr() as usize + seg.len() - xml.as_ptr() as usize;
        rest = &xml[consumed.min(xml.len())..];
    }
    entries
}

fn extract_attr(source: &str, tag_open: &str, attr: &str) -> String {
    let Some(i) = source.find(tag_open) else {
        return String::new();
    };
    let head = &source[i..];
    let pat = format!("{}=\"", attr);
    let Some(a) = head.find(&pat) else {
        return String::new();
    };
    let val_start = &head[a + pat.len()..];
    val_start.split('"').next().unwrap_or("").to_string()
}

fn extract_tag(source: &str, tag: &str) -> Option<String> {
    let open = format!("<{}>", tag);
    let close = format!("</{}>", tag);
    let s = source.find(&open)? + open.len();
    let e = source[s..].find(&close)? + s;
    Some(source[s..e].to_string())
}

// Decode XML once; in particular, &amp;#38; is literal text, not a second reference.
fn xml_unescape(mut s: &str) -> String {
    let mut text = String::with_capacity(s.len());
    while let Some((prefix, rest)) = s.split_once('&') {
        text.push_str(prefix);
        let Some((entity, tail)) = rest.split_once(';') else {
            text.push('&');
            s = rest;
            break;
        };
        let decoded = match entity {
            "amp" => Some('&'),
            "lt" => Some('<'),
            "gt" => Some('>'),
            "quot" => Some('"'),
            "apos" => Some('\''),
            _ => entity.strip_prefix("#x").and_then(|n| u32::from_str_radix(n, 16).ok())
                .or_else(|| entity.strip_prefix('#')?.parse().ok())
                .and_then(char::from_u32),
        };
        if let Some(ch) = decoded {
            text.push(ch);
        } else {
            text.push('&');
            text.push_str(entity);
            text.push(';');
        }
        s = tail;
    }
    text.push_str(s);
    text
}

/// svn date 形如 2026-01-02T15:04:05.123456Z，截取为友好显示
fn format_svn_date(d: &str) -> String {
    if d.len() >= 19 {
        let date_part = &d[..19];
        return date_part.replace('T', " ");
    }
    d.to_string()
}

pub async fn add(path: &str, files: &[String], exe: &str) -> Result<String, String> {
    if files.is_empty() {
        return Ok(String::new());
    }
    let mut args = vec!["add".to_string(), "--force".into(), "--depth".into(), "empty".into(), "--".into()];
    args.extend(files.iter().map(|f| format!("./{f}@")));
    let refs: Vec<&str> = args.iter().map(|s| s.as_str()).collect();
    let out = run_svn(exe, &refs, path, TIMEOUT_FAST).await?;
    if out.success() {
        Ok(out.all().trim().to_string())
    } else {
        Err(out.all().trim().to_string())
    }
}

pub async fn commit(
    path: &str,
    message: &str,
    files: &[String],
    exe: &str,
) -> Result<crate::models::OpResult, String> {
    let mut args = vec!["commit".to_string(), "-m".into(), message.into(), "--depth".into(), "empty".into(), "--".into()];
    args.extend(files.iter().map(|f| format!("./{f}@")));
    let refs: Vec<&str> = args.iter().map(|s| s.as_str()).collect();
    let out = run_svn(exe, &refs, path, TIMEOUT_NET).await?;
    let all = out.all();
    // “Committed revision …” 是成功回执，不是冲突。E155015 是工作副本冲突错误。
    let has_conflict = !out.success() && out.stderr.contains("E155015");
    Ok(crate::models::OpResult {
        ok: out.success(),
        output: all.trim().to_string(),
        has_conflict,
    })
}

/// svn update
pub async fn update(path: &str, exe: &str) -> Result<crate::models::OpResult, String> {
    let out = run_svn(exe, &["update", "--accept", "postpone"], path, TIMEOUT_NET).await?;
    let all = out.all();
    // Includes remaining conflicts, even if this update emitted no conflict notification.
    let current = run_svn(exe, &["status"], path, TIMEOUT_FAST).await?;
    if !current.success() {
        return Err(format!("{}\n{}", all.trim(), current.all().trim()));
    }
    let has_conflict = current
        .stdout
        .lines()
        .filter_map(status_entry)
        .any(|c| c.conflict);
    Ok(crate::models::OpResult {
        ok: out.success() && !has_conflict,
        output: all.trim().to_string(),
        has_conflict,
    })
}

/// 远端检查（较慢，手动触发）：svn status -u
pub async fn check_remote(path: &str, exe: &str) -> Result<crate::models::OpResult, String> {
    let out = run_svn(exe, &["status", "-u"], path, TIMEOUT_NET).await?;
    Ok(crate::models::OpResult {
        ok: out.success(),
        output: out.all().trim().to_string(),
        has_conflict: false,
    })
}

/// 读取仓库 URL（svn info）
pub async fn repo_url(path: &str, exe: &str) -> Result<String, String> {
    let out = run_svn(exe, &["info", "--show-item", "url"], path, TIMEOUT_FAST).await?;
    if out.success() {
        Ok(out.stdout.trim().to_string())
    } else {
        Err(out.all().trim().to_string())
    }
}

#[cfg(test)]
#[path = "svn_status_tests.rs"]
mod svn_status_tests;
