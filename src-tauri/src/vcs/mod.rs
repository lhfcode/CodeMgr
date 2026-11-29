pub mod git;
pub mod svn;

use crate::models::{BlockChoice, ConflictBlock, ConflictFile};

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
            start = line_no;
            continue;
        }
        if mode == 1 && (line.starts_with("=======") || line.starts_with("|||||||")) {
            mode = if line.starts_with("=======") { 2 } else { 8 };
            continue;
        }
        if mode == 8 && line.starts_with("=======") {
            mode = 2;
            continue;
        }
        if mode == 2 && line.starts_with(">>>>>>>") {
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
                    // 未选择的块保留原样
                    out_lines.push("<<<<<<<".to_string());
                    out_lines.extend(ours.iter().cloned());
                    out_lines.extend(theirs.iter().cloned());
                    out_lines.push(">>>>>>>".to_string());
                }
            }
            mode = 0;
            continue;
        }
        match mode {
            0 => out_lines.push(line.to_string()),
            1 => ours.push(line.to_string()),
            2 => theirs.push(line.to_string()),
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
    Ok(ConflictFile {
        path: file.to_string(),
        blocks: parse_conflict_blocks(&content),
    })
}
