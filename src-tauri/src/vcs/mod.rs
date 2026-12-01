pub mod git;
pub mod svn;

use std::collections::HashMap;

use crate::models::{BlockChoice, ConflictBlock, CompareRow, ConflictCompare, ConflictFile};

/// 解析文件中的冲突标记块
/// 支持 git 风格（<<<<<<< / ======= / >>>>>>>）与 svn diff3 风格（含 ||||||| base 段）
pub fn parse_conflict_blocks(content: &str) -> Vec<ConflictBlock> {
    let mut blocks = Vec::new();
    let mut ours: Vec<String> = Vec::new();
    let mut theirs: Vec<String> = Vec::new();
    let mut mode: u8 = 0; // 0=外部 1=ours 2=theirs
    let mut start = 0usize;

    for (idx, line) in content.lines().enumerate() {
        let line_no = idx + 1;
        if mode == 0 && line.starts_with("<<<<<<<") {
            mode = 1;
            ours.clear();
            theirs.clear();
            start = line_no;
        } else if mode == 1 && line.starts_with("=======") {
            mode = 2;
        } else if mode == 1 && line.starts_with("|||||||") {
            // diff3 base 段：跳过到 =======
            mode = 8;
        } else if mode == 8 && line.starts_with("=======") {
            mode = 2;
        } else if mode == 2 && line.starts_with(">>>>>>>") {
            blocks.push(ConflictBlock {
                start_line: start,
                end_line: line_no,
                ours: ours.clone(),
                theirs: theirs.clone(),
            });
            mode = 0;
        } else if mode == 1 {
            ours.push(line.to_string());
        } else if mode == 2 {
            theirs.push(line.to_string());
        }
        // mode 8: base 内容丢弃
    }
    blocks
}

/// 构造双栏对比数据：左=本地候选（各冲突块取本地），右=传入候选（各冲突块取传入）
/// 两侧除冲突块外完全相同，因此按块对齐即可，无需 diff
pub fn build_compare(content: &str) -> ConflictCompare {
    let blocks = parse_conflict_blocks(content);
    // 以冲突块的起始行号为键，便于逐行扫描时命中
    let index: HashMap<usize, &ConflictBlock> =
        blocks.iter().map(|b| (b.start_line, b)).collect();

    let lines: Vec<&str> = content.lines().collect();
    let mut local: Vec<String> = Vec::new();
    let mut remote: Vec<String> = Vec::new();
    let mut rows: Vec<CompareRow> = Vec::new();
    let mut i = 0usize;

    while i < lines.len() {
        let line_no = i + 1;
        if lines[i].starts_with("<<<<<<<") {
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

/// 按用户选择重写文件，解决冲突块（从磁盘读取）
pub fn resolve_blocks_in_file(
    file_path: &str,
    choices: &[BlockChoice],
) -> Result<(), String> {
    let content = std::fs::read_to_string(file_path)
        .map_err(|e| format!("读取文件失败: {}", e))?;
    resolve_blocks_in_file_with_path(file_path, choices, &content)
}

/// 按用户选择重写文件（使用调用方提供的内容，供自动求解引擎复用）
pub fn resolve_blocks_in_file_with_path(
    file_path: &str,
    choices: &[BlockChoice],
    content: &str,
) -> Result<(), String> {
    let mut out_lines: Vec<String> = Vec::new();
    let mut mode: u8 = 0;
    let mut ours: Vec<String> = Vec::new();
    let mut theirs: Vec<String> = Vec::new();
    // 当前块的原始行（含 <<<<<<< / ||||||| / ======= / >>>>>>> 标记），
    // 未选择的块必须原样写回，避免只剩半边标记导致文件损坏
    let mut raw_block: Vec<String> = Vec::new();
    let mut start = 0usize;
    let mut written_blocks = 0usize;

    let find_choice = |start_line: usize| -> Option<&BlockChoice> {
        choices.iter().find(|c| c.start_line == start_line)
    };

    for (idx, line) in content.lines().enumerate() {
        let line_no = idx + 1;
        if mode == 0 && line.starts_with("<<<<<<<") {
            mode = 1;
            ours.clear();
            theirs.clear();
            raw_block.clear();
            raw_block.push(line.to_string());
            start = line_no;
            continue;
        }
        if mode == 1 && (line.starts_with("=======") || line.starts_with("|||||||")) {
            raw_block.push(line.to_string());
            mode = if line.starts_with("=======") { 2 } else { 8 };
            continue;
        }
        if mode == 8 && line.starts_with("=======") {
            raw_block.push(line.to_string());
            mode = 2;
            continue;
        }
        if mode == 2 && line.starts_with(">>>>>>>") {
            raw_block.push(line.to_string());
            match find_choice(start) {
                Some(c) => {
                    match c.choice.as_str() {
                        "ours" => out_lines.extend(ours.iter().cloned()),
                        "theirs" => out_lines.extend(theirs.iter().cloned()),
                        "both" => {
                            out_lines.extend(ours.iter().cloned());
                            out_lines.extend(theirs.iter().cloned());
                        }
                        _ => {}
                    }
                    written_blocks += 1;
                }
                None => {
                    // 未选择的块原样保留（标记行、base 段都不动）
                    out_lines.extend(raw_block.iter().cloned());
                }
            }
            mode = 0;
            continue;
        }
        match mode {
            0 => out_lines.push(line.to_string()),
            1 => {
                ours.push(line.to_string());
                raw_block.push(line.to_string());
            }
            2 => {
                theirs.push(line.to_string());
                raw_block.push(line.to_string());
            }
            // diff3 base 段：只保留原始行
            8 => raw_block.push(line.to_string()),
            _ => {}
        }
    }

    if written_blocks == 0 {
        return Err("没有任何冲突块被解决".into());
    }

    // 保持原文件行尾风格（CRLF 文件不能被改写成 LF，否则 diff 全文件污染）
    let eol = if content.contains("\r\n") { "\r\n" } else { "\n" };
    let mut output = out_lines.join(eol);
    if content.ends_with('\n') {
        output.push_str(eol);
    }
    std::fs::write(file_path, output).map_err(|e| format!("写入文件失败: {}", e))
}

/// 读取冲突文件内容并解析
pub fn read_conflict_file(project_path: &str, file: &str) -> Result<ConflictFile, String> {
    let mut p = std::path::PathBuf::from(project_path);
    p.push(file);
    let content = std::fs::read_to_string(&p)
        .map_err(|e| format!("读取文件失败: {}", e))?;
    let blocks = parse_conflict_blocks(&content);
    Ok(ConflictFile {
        path: file.to_string(),
        compare: build_compare(&content),
        blocks,
    })
}
