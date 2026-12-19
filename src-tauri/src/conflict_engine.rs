//! Conservative, side-effect-free conflict resolution planning.
use crate::models::{AutoResolveDecision, AutoResolveFileResult};

/// 工程文件保护清单：这些文件禁止自动解决
const PROTECTED_EXTENSIONS: &[&str] = &[
    ".csproj", ".pbxproj", ".sln", ".vcxproj", ".targets", ".user",
];

fn is_protected(file: &str) -> bool {
    let lower = file.to_lowercase();
    PROTECTED_EXTENSIONS.iter().any(|ext| lower.ends_with(ext))
}

fn decide_block(ours: &str, theirs: &str, base: Option<&str>) -> Option<(String, String)> {
    if ours.trim().is_empty() || theirs.trim().is_empty() {
        return None;
    }
    if ours == theirs {
        return Some(("ours".into(), "两侧逐字相同".into()));
    }
    // Never choose between whitespace-only differences, even with an embedded ancestor.
    if ours
        .lines()
        .map(str::trim)
        .eq(theirs.lines().map(str::trim))
    {
        return None;
    }
    match base {
        Some(b) if b == ours => Some(("theirs".into(), "本地与此块 base 逐字相同，取传入".into())),
        Some(b) if b == theirs => Some(("ours".into(), "传入与此块 base 逐字相同，取本地".into())),
        _ => None,
    }
}

pub fn plan_auto_resolution(
    file: &str,
    working_content: &str,
) -> (AutoResolveFileResult, Option<String>) {
    let mut result = AutoResolveFileResult {
        file: file.to_string(),
        total_blocks: 0,
        resolved_blocks: 0,
        skipped: false,
        skip_reason: String::new(),
        decisions: Vec::new(),
    };

    if is_protected(file) {
        result.skipped = true;
        result.skip_reason = "工程文件保护，需人工解决".into();
        return (result, None);
    }
    let blocks = match crate::vcs::strict_blocks(working_content) {
        Ok(b) => b,
        Err(e) => {
            result.skipped = true;
            result.skip_reason = e;
            return (result, None);
        }
    };
    result.total_blocks = blocks.len() as u32;

    let mut choices: Vec<crate::models::BlockChoice> = Vec::new();
    for b in &blocks {
        match decide_block(b.ours, b.theirs, b.base) {
            Some((choice, reason)) => {
                result.resolved_blocks += 1;
                result.decisions.push(AutoResolveDecision {
                    start_line: b.start_line,
                    choice: choice.clone(),
                    reason,
                });
                choices.push(crate::models::BlockChoice {
                    start_line: b.start_line,
                    choice,
                });
            }
            None => {
                result.decisions.push(AutoResolveDecision {
                    start_line: b.start_line,
                    choice: "manual".into(),
                    reason: "双方均修改了此区域，需人工判断".into(),
                });
            }
        }
    }

    if result.resolved_blocks == 0 {
        result.skipped = true;
        result.skip_reason = if result.total_blocks > 0 {
            "存在需人工判断的冲突块".into()
        } else {
            "未检测到冲突标记".into()
        };
        return (result, None);
    }

    // 只解决了部分块：剩余块仍需人工，文件不能整体标记为已解决
    if result.resolved_blocks < result.total_blocks {
        result.skipped = true;
        result.skip_reason = format!(
            "仍有 {} 块需人工处理",
            result.total_blocks - result.resolved_blocks
        );
    }
    match crate::vcs::render_resolution(working_content, &choices, false) {
        Ok(out) => (result, Some(out)),
        Err(e) => {
            result.skipped = true;
            result.resolved_blocks = 0;
            result.decisions.clear();
            result.skip_reason = e;
            (result, None)
        }
    }
}
