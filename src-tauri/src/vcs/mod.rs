pub mod git;
pub mod svn;

use std::collections::HashMap;

use crate::models::{BlockChoice, CompareRow, ConflictBlock, ConflictCompare, ConflictFile};

use std::io::{Read, Seek, SeekFrom, Write};
use std::path::Path;

const PREVIEW_BYTES: usize = 256 * 1024;

fn check_preview_path(root: &str, file: &str) -> Result<(), String> {
    let rel = Path::new(file);
    if file.is_empty() || !rel.components().all(|c| matches!(c, std::path::Component::Normal(_))) {
        return Err("预览目标必须是项目内的相对文件路径".into());
    }
    if Path::new(root).join(rel).is_dir() {
        return Err("不能预览整个目录".into());
    }
    Ok(())
}

fn read_preview(reader: impl Read) -> Result<(String, bool), String> {
    // 多读一个字节区分恰好达到上限与确实发生截断；不依赖可能过时的 metadata.len()。
    let mut bytes = Vec::new();
    reader.take(PREVIEW_BYTES as u64 + 1).read_to_end(&mut bytes)
        .map_err(|e| format!("读取预览失败：{e}"))?;
    let truncated = bytes.len() > PREVIEW_BYTES;
    bytes.truncate(PREVIEW_BYTES);
    if bytes.contains(&0) {
        return Err("检测到二进制内容（NUL），无法预览为文本".into());
    }
    let n = match std::str::from_utf8(&bytes) {
        Ok(_) => bytes.len(),
        Err(e) if truncated && e.error_len().is_none() => e.valid_up_to(),
        Err(_) => return Err("文件不是有效的 UTF-8 文本，无法预览".into()),
    };
    bytes.truncate(n);
    Ok((String::from_utf8(bytes).expect("validated UTF-8"), truncated))
}

async fn untracked_preview(root: &str, file: &str) -> Result<crate::models::DiffResult, String> {
    let (root, file) = (root.to_owned(), file.to_owned());
    tokio::task::spawn_blocking(move || {
        let root = Path::new(&root).canonicalize().map_err(|e| e.to_string())?;
        let target = root.join(&file);
        let actual = target.canonicalize().map_err(|e| format!("无法读取预览文件：{e}"))?;
        if !actual.starts_with(&root) || actual != target || !actual.is_file() {
            return Err("不支持链接、项目外路径或非普通文件的预览".into());
        }
        let f = std::fs::File::open(actual).map_err(|e| format!("打开预览文件失败：{e}"))?;
        let (content, truncated) = read_preview(f)?;
        Ok(crate::models::DiffResult {
            file, text: String::new(), untracked: true, full_content: Some(content), truncated,
        })
    }).await.map_err(|e| e.to_string())?
}

fn tracked_preview(file: &str, output: (crate::proc::CmdOutput, bool)) -> Result<crate::models::DiffResult, String> {
    let (out, mut truncated) = output;
    let success = out.success();
    let mut text = if !success && !out.stderr.is_empty() { out.stderr } else { out.stdout };
    // 解码后的 UTF-8 长度可能大于原始输出，IPC 的预览正文也单独限量。
    if text.len() > PREVIEW_BYTES {
        let mut n = PREVIEW_BYTES;
        while !text.is_char_boundary(n) { n -= 1; }
        text.truncate(n);
        truncated = true;
    }
    if !success {
        let note = if truncated { "（命令输出已截断）" } else { "" };
        return Err(format!("差异命令失败（退出码 {:?}）{note}：{}", out.code, text.trim_end()));
    }
    if text.as_bytes().contains(&0) {
        return Err("差异包含二进制内容，无法预览为文本".into());
    }
    Ok(crate::models::DiffResult {
        file: file.into(), text, untracked: false, full_content: None, truncated,
    })
}

#[cfg(test)]
mod diff_preview_tests;

/// Byte offsets refer to the original UTF-8 snapshot, including its original line endings.
pub(crate) struct RawBlock<'a> {
    pub start_line: usize,
    end_line: usize,
    start: usize,
    end: usize,
    pub ours: &'a str,
    pub base: Option<&'a str>,
    pub theirs: &'a str,
}

pub(crate) fn strict_blocks(content: &str) -> Result<Vec<RawBlock<'_>>, String> {
    enum State {
        Outside,
        Ours,
        Base,
        Theirs,
    }
    let mut state = State::Outside;
    let (mut start, mut start_line, mut width, mut side_start) = (0, 0, 0, 0);
    let (mut ours, mut base) = ("", None);
    let mut blocks = Vec::new();
    // Keep the UTF-8 BOM as common context even when the first line is a marker.
    let text = content.strip_prefix('\u{feff}').unwrap_or(content);
    let mut pos = content.len() - text.len();
    for (i, raw) in text.split_inclusive('\n').enumerate() {
        let begin = pos;
        pos += raw.len();
        let line = raw.trim_end_matches('\n');
        let line = line.strip_suffix('\r').unwrap_or(line);
        let Some(&ch) = line.as_bytes().first() else {
            continue;
        };
        if !matches!(ch, b'<' | b'|' | b'=' | b'>') {
            continue;
        }
        let n = line.bytes().take_while(|&b| b == ch).count();
        if n < 7 {
            continue;
        }
        let rest = &line[n..];
        let invalid = || format!("第 {} 行冲突标记格式或顺序错误", i + 1);
        if !(rest.is_empty() || (ch != b'=' && rest.starts_with([' ', '\t']))) {
            return Err(invalid());
        }
        if !matches!(state, State::Outside) && n != width {
            return Err(invalid());
        }
        match (&state, ch) {
            (State::Outside, b'<') => {
                (start, start_line, width, side_start) = (begin, i + 1, n, pos);
                base = None;
                state = State::Ours;
            }
            (State::Ours, b'|') => {
                ours = &content[side_start..begin];
                side_start = pos;
                state = State::Base;
            }
            (State::Ours | State::Base, b'=') => {
                let side = &content[side_start..begin];
                if matches!(state, State::Base) {
                    base = Some(side);
                } else {
                    ours = side;
                }
                side_start = pos;
                state = State::Theirs;
            }
            (State::Theirs, b'>') => {
                blocks.push(RawBlock {
                    start_line,
                    end_line: i + 1,
                    start,
                    end: pos,
                    ours,
                    base,
                    theirs: &content[side_start..begin],
                });
                state = State::Outside;
            }
            _ => return Err(invalid()),
        }
    }
    if !matches!(state, State::Outside) {
        return Err(format!("第 {} 行冲突标记未闭合", start_line));
    }
    Ok(blocks)
}

fn display_blocks(blocks: &[RawBlock<'_>]) -> Vec<ConflictBlock> {
    blocks
        .iter()
        .map(|b| ConflictBlock {
            start_line: b.start_line,
            end_line: b.end_line,
            ours: b.ours.lines().map(str::to_owned).collect(),
            theirs: b.theirs.lines().map(str::to_owned).collect(),
        })
        .collect()
}

#[cfg(test)]
pub fn parse_conflict_blocks(content: &str) -> Vec<ConflictBlock> {
    strict_blocks(content)
        .map(|b| display_blocks(&b))
        .unwrap_or_default()
}

/// 构造双栏对比数据：左=本地候选（各冲突块取本地），右=传入候选（各冲突块取传入）
/// 两侧除冲突块外完全相同，因此按块对齐即可，无需 diff
#[cfg(test)]
pub fn build_compare(content: &str) -> ConflictCompare {
    let blocks = parse_conflict_blocks(content);
    compare_blocks(content, &blocks)
}

fn compare_blocks(content: &str, blocks: &[ConflictBlock]) -> ConflictCompare {
    // 以冲突块的起始行号为键，便于逐行扫描时命中
    let index: HashMap<usize, &ConflictBlock> = blocks.iter().map(|b| (b.start_line, b)).collect();

    let lines: Vec<&str> = content.lines().collect();
    let mut local: Vec<String> = Vec::new();
    let mut remote: Vec<String> = Vec::new();
    let mut rows: Vec<CompareRow> = Vec::new();
    let mut i = 0usize;

    while i < lines.len() {
        let line_no = i + 1;
        if let Some(b) = index.get(&line_no) {
            // 按块对齐：取两侧行数较大者，较少的一侧缺行处为 None 占位；
            // 两侧都为空（手改标记等极端情况）也保留一行，保证块头在选择视图中可见
            let n = b.ours.len().max(b.theirs.len()).max(1);
            for k in 0..n {
                let l = b.ours.get(k).map(|s| {
                    local.push(s.clone());
                    local.len()
                });
                let r = b.theirs.get(k).map(|s| {
                    remote.push(s.clone());
                    remote.len()
                });
                rows.push(CompareRow {
                    local: l,
                    remote: r,
                    block: Some(b.start_line),
                });
            }
            // 跳过整块：直接续到 >>>>>>> 所在行之后
            i = b.end_line;
            continue;
        }

        // 冲突块外的上下文行：两侧完全相同
        local.push(lines[i].to_string());
        remote.push(lines[i].to_string());
        rows.push(CompareRow {
            local: Some(local.len()),
            remote: Some(remote.len()),
            block: None,
        });
        i += 1;
    }

    ConflictCompare {
        local,
        remote,
        rows,
    }
}

/// Render from original slices; unknown/duplicate choices are always rejected.
pub fn render_resolution(
    content: &str,
    choices: &[BlockChoice],
    require_all: bool,
) -> Result<String, String> {
    let blocks = strict_blocks(content)?;
    if choices.is_empty() {
        return Err("没有任何冲突块被选择".into());
    }
    let mut selected = HashMap::new();
    for c in choices {
        if !matches!(c.choice.as_str(), "ours" | "theirs" | "both")
            || selected.insert(c.start_line, c.choice.as_str()).is_some()
        {
            return Err(format!("第 {} 行冲突选择无效或重复", c.start_line));
        }
    }
    let mut out = String::with_capacity(content.len());
    let mut pos = 0;
    for b in blocks {
        out.push_str(&content[pos..b.start]);
        match selected.remove(&b.start_line) {
            Some("ours") => out.push_str(b.ours),
            Some("theirs") => out.push_str(b.theirs),
            Some("both") => {
                out.push_str(b.ours);
                out.push_str(b.theirs);
            }
            None if !require_all => out.push_str(&content[b.start..b.end]),
            _ => return Err(format!("第 {} 行冲突块缺少选择", b.start_line)),
        }
        pos = b.end;
    }
    if !selected.is_empty() {
        return Err("选择与当前冲突块不匹配".into());
    }
    out.push_str(&content[pos..]);
    Ok(out)
}

/// Compare and update the same existing handle; never create a file at a stale target.
pub fn write_snapshot(path: &Path, before: &str, after: &str) -> Result<(), String> {
    if !path.is_absolute() {
        return Err("写入目标必须是绝对路径".into());
    }
    let mut opts = std::fs::OpenOptions::new();
    opts.read(true).write(true);
    #[cfg(windows)]
    {
        use std::os::windows::fs::OpenOptionsExt;
        opts.share_mode(1); // FILE_SHARE_READ: deny concurrent writes/deletion during comparison and update.
    }
    let mut f = opts
        .open(path)
        .map_err(|e| format!("打开写入目标失败: {e}"))?;
    let mut current = Vec::new();
    f.read_to_end(&mut current)
        .map_err(|e| format!("读取文件失败: {e}"))?;
    if current != before.as_bytes() {
        return Err("工作区文件已变化，请刷新后重试".into());
    }
    f.seek(SeekFrom::Start(0))
        .and_then(|_| f.write_all(after.as_bytes()))
        .and_then(|_| f.set_len(after.len() as u64))
        .map_err(|e| format!("写入文件失败: {e}"))
}

#[cfg(test)]
pub fn resolve_blocks_in_file_with_path(
    path: &Path,
    choices: &[BlockChoice],
    content: &str,
) -> Result<(), String> {
    let output = render_resolution(content, choices, true)?;
    write_snapshot(path, content, &output)
}

/// 读取冲突文件内容并解析
pub fn read_conflict_file(project_path: &str, file: &str) -> Result<ConflictFile, String> {
    let mut p = std::path::PathBuf::from(project_path);
    p.push(file);
    let content = std::fs::read_to_string(&p).map_err(|e| format!("读取文件失败: {}", e))?;
    let blocks = display_blocks(&strict_blocks(&content)?);
    Ok(ConflictFile {
        path: file.to_string(),
        compare: compare_blocks(&content, &blocks),
        snapshot: content,
        blocks,
    })
}
