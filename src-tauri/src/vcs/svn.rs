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

/// svn status 第一列状态映射
fn map_status(c: char) -> Option<(&'static str, bool)> {
    // 返回 (统一状态名, 是否冲突)
    let r = match c {
        'M' => ("modified", false),
        'A' => ("added", false),
        'D' => ("deleted", false),
        'R' => ("replaced", false),
        'C' => ("conflict", true),
        '?' => ("untracked", false),
        '!' => ("missing", false),
        '~' => ("modified", false),
        _ => return None,
    };
    Some(r)
}

pub async fn status(path: &str, exe: &str) -> RepoStatus {
    let mut st = RepoStatus {
        vcs: "svn".into(),
        ..Default::default()
    };

    // 分支信息：revision + URL 末段
    if let Ok(out) = run_svn(exe, &["info", "--show-item", "revision"], path, TIMEOUT_FAST).await {
        if out.success() {
            let rev = out.stdout.trim().to_string();
            if let Ok(u) = run_svn(exe, &["info", "--show-item", "url"], path, TIMEOUT_FAST).await {
                let url = u.stdout.trim().trim_end_matches('/').to_string();
                let seg = url.rsplit('/').next().unwrap_or("").to_string();
                st.branch = if seg.is_empty() {
                    format!("r{}", rev)
                } else {
                    format!("r{} · {}", rev, seg)
                };
            } else {
                st.branch = format!("r{}", rev);
            }
        }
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

    let mut clean = true;
    for line in out.stdout.lines() {
        let first = match line.chars().next() {
            Some(c) => c,
            None => continue,
        };
        if first == ' ' {
            continue;
        }
        let path_str = if line.len() > 8 {
            line[8..].trim().to_string()
        } else {
            continue;
        };
        if let Some((name, conflict)) = map_status(first) {
            clean = false;
            st.changes.push(FileChange {
                path: path_str,
                status: name.to_string(),
                staged: false,
                conflict,
                conflict_kind: if conflict { "text".into() } else { String::new() },
                conflict_blocks: None,
            });
        }
    }

    st.conflict_count = st.changes.iter().filter(|c| c.conflict).count();
    st.clean = clean && st.changes.is_empty();
    st
}

pub async fn diff(path: &str, file: &str, untracked: bool, exe: &str) -> Result<DiffResult, String> {
    let file = file.to_string();
    if untracked {
        let base = path.to_string();
        let rel = file.clone();
        let full =
            tokio::task::spawn_blocking(move || std::fs::read_to_string(join(&base, &rel)))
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

    let out = run_svn(exe, &["diff", "--internal-diff", &file], path, TIMEOUT_FAST).await?;
    Ok(DiffResult {
        file,
        text: if out.success() { out.stdout } else { out.all() },
        untracked: false,
        full_content: None,
    })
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
        let seg_end = seg_start.find("</logentry>").map(|i| i + "</logentry>".len());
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
    val_start
        .split('"')
        .next()
        .unwrap_or("")
        .to_string()
}

fn extract_tag(source: &str, tag: &str) -> Option<String> {
    let open = format!("<{}>", tag);
    let close = format!("</{}>", tag);
    let s = source.find(&open)? + open.len();
    let e = source[s..].find(&close)? + s;
    Some(source[s..e].to_string())
}

fn xml_unescape(s: &str) -> String {
    s.replace("&lt;", "<")
        .replace("&gt;", ">")
        .replace("&quot;", "\"")
        .replace("&apos;", "'")
        .replace("&amp;", "&")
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
    let mut args = vec!["add".to_string(), "--force".to_string()];
    args.extend(files.iter().cloned());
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
    let mut args = vec!["commit".to_string(), "-m".to_string(), message.to_string()];
    args.extend(files.iter().cloned());
    let refs: Vec<&str> = args.iter().map(|s| s.as_str()).collect();
    let out = run_svn(exe, &refs, path, TIMEOUT_NET).await?;
    let all = out.all();
    let has_conflict = all.contains('C')
        && all
            .lines()
            .any(|l| l.chars().next().map(|c| c == 'C').unwrap_or(false));
    Ok(crate::models::OpResult {
        ok: out.success() && !has_conflict,
        output: all.trim().to_string(),
        has_conflict,
    })
}

/// svn update
pub async fn update(path: &str, exe: &str) -> Result<crate::models::OpResult, String> {
    let out = run_svn(exe, &["update"], path, TIMEOUT_NET).await?;
    let all = out.all();
    let has_conflict = all
        .lines()
        .any(|l| l.starts_with('C') || l.contains("Summary of conflicts"));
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

/// 标记冲突已解决
pub async fn resolve(path: &str, files: &[String], exe: &str) -> Result<String, String> {
    let mut ok = Vec::new();
    let mut errs = Vec::new();
    for f in files {
        let out = run_svn(exe, &["resolve", "--accept", "working", f], path, TIMEOUT_FAST).await?;
        if out.success() {
            ok.push(f.clone());
        } else {
            errs.push(format!("{}: {}", f, out.all().trim()));
        }
    }
    if errs.is_empty() {
        Ok("已标记解决".into())
    } else {
        Err(errs.join("\n"))
    }
}

fn join(base: &str, rel: &str) -> String {
    let mut p = std::path::PathBuf::from(base);
    p.push(rel);
    p.to_string_lossy().into_owned()
}

/// 读取 svn 冲突文件的 base 内容（.r<oldRev> 辅助文件，取 revision 较小者）
pub fn conflict_base_content(path: &str, file: &str) -> Option<String> {
    // file 可能含子目录：辅助文件与工作文件同目录，按 basename 匹配
    let full = std::path::PathBuf::from(path).join(file);
    let dir = full.parent()?.to_path_buf();
    let base_name = full.file_name()?.to_string_lossy().into_owned();
    let mut revs: Vec<(u32, std::path::PathBuf)> = Vec::new();
    let read_dir = std::fs::read_dir(&dir).ok()?;
    for entry in read_dir.flatten() {
        let name = entry.file_name().to_string_lossy().into_owned();
        if let Some(stripped) = name.strip_prefix(&format!("{}.", base_name)) {
            if let Some(num) = stripped.strip_prefix(".r") {
                if let Ok(rev) = num.parse::<u32>() {
                    revs.push((rev, entry.path()));
                }
            }
        }
    }
    revs.sort_by_key(|(rev, _)| *rev);
    let (_, base_path) = revs.first()?;
    std::fs::read_to_string(base_path).ok()
}

/// manual 冲突按侧解决：ours = .mine 工作区内容；theirs = 较大 revision 的 .r 文件
pub fn resolve_manual_copy(path: &str, file: &str, side: &str) -> Result<(), String> {
    let full = std::path::PathBuf::from(path).join(file);
    let dir = full
        .parent()
        .ok_or_else(|| "无效的文件路径".to_string())?
        .to_path_buf();
    let base_name = full
        .file_name()
        .ok_or_else(|| "无效的文件路径".to_string())?
        .to_string_lossy()
        .into_owned();
    let mut revs: Vec<(u32, std::path::PathBuf)> = Vec::new();
    if let Ok(read_dir) = std::fs::read_dir(&dir) {
        for entry in read_dir.flatten() {
            let name = entry.file_name().to_string_lossy().into_owned();
            if let Some(stripped) = name.strip_prefix(&format!("{}.", base_name)) {
                if let Some(num) = stripped.strip_prefix(".r") {
                    if let Ok(rev) = num.parse::<u32>() {
                        revs.push((rev, entry.path()));
                    }
                }
            }
        }
    }
    revs.sort_by_key(|(rev, _)| *rev);
    let target = match side {
        // ours：svn 冲突时工作区文件保持本地内容，直接用
        "ours" => None,
        _ => revs.last().map(|(_, p)| p.clone()),
    };
    if let Some(src) = target {
        let content = std::fs::read_to_string(&src)
            .map_err(|e| format!("读取 {} 失败: {}", src.display(), e))?;
        let dst = join(path, file);
        std::fs::write(&dst, content).map_err(|e| format!("写入失败: {}", e))?;
    }
    Ok(())
}
