/// 确定性冲突自动求解引擎（借鉴 UGit conflict-engine 的模式规则思路）
///
/// 块级规则（按序判定，全部为安全规则）：
/// 1. equal-whitespace：ours 段与 theirs 段忽略空白后相同 → 取本地
/// 2. one-side-change(ours)：ours 段作为连续行序列出现在 base 中 → 本地未改此区域，取传入
/// 3. one-side-change(theirs)：theirs 段连续出现于 base → 传入未改此区域，取本地
///
/// 其余块跳过，交人工处理。
///
/// 工程文件保护：.csproj/.pbxproj/.sln 等只允许人工解决。
use crate::models::{AutoResolveDecision, AutoResolveFileResult};

/// 工程文件保护清单：这些文件禁止自动解决
const PROTECTED_EXTENSIONS: &[&str] = &[
    ".csproj", ".pbxproj", ".sln", ".vcxproj", ".targets", ".user",
];

fn is_protected(file: &str) -> bool {
    let lower = file.to_lowercase();
    PROTECTED_EXTENSIONS
        .iter()
        .any(|ext| lower.ends_with(ext))
}

/// 忽略行尾空白与全空白的行比较
fn lines_equal_ignoring_ws(a: &str, b: &str) -> bool {
    a.trim() == b.trim()
}

/// 检查 needle 行序列是否作为连续行出现在 haystack 行列表中
/// 全空白或过短的单行内容不算命中（空行/短词在 base 中几乎必然出现，误判率高）
fn contains_subsequence(haystack: &[&str], needle: &[&str]) -> bool {
    if needle.is_empty() {
        return true;
    }
    if needle.iter().all(|l| l.trim().is_empty()) {
        return false;
    }
    if needle.len() == 1 && needle[0].trim().chars().count() < 5 {
        return false;
    }
    if needle.len() > haystack.len() {
        return false;
    }
    'outer: for start in 0..=(haystack.len() - needle.len()) {
        for (i, n) in needle.iter().enumerate() {
            if !lines_equal_ignoring_ws(haystack[start + i], n) {
                continue 'outer;
            }
        }
        return true;
    }
    false
}

/// 判定单个冲突块；返回 Some((choice, reason)) 表示可自动解决
fn decide_block(
    ours: &[String],
    theirs: &[String],
    base_lines: &[&str],
) -> Option<(String, String)> {
    // 规则 1：两侧忽略空白后相同
    if ours.len() == theirs.len()
        && ours
            .iter()
            .zip(theirs.iter())
            .all(|(a, b)| lines_equal_ignoring_ws(a, b))
    {
        return Some(("ours".into(), "两侧仅空白差异，取本地".into()));
    }

    let ours_refs: Vec<&str> = ours.iter().map(|s| s.as_str()).collect();
    let theirs_refs: Vec<&str> = theirs.iter().map(|s| s.as_str()).collect();

    // 规则 2：本地段未修改（在 base 中原样存在）→ 取传入
    if contains_subsequence(base_lines, &ours_refs) {
        return Some(("theirs".into(), "本地该区域未修改，取传入".into()));
    }
    // 规则 3：传入段未修改 → 取本地
    if contains_subsequence(base_lines, &theirs_refs) {
        return Some(("ours".into(), "传入该区域未修改，取本地".into()));
    }
    None
}

/// 对一个文件执行自动求解
/// - working_content：工作区文件内容（含冲突标记）
/// - base_content：base blob 内容（git stage:1 / svn .rOld），无 base 时传 None（全部跳过）
pub fn auto_resolve_file(
    file: &str,
    working_content: &str,
    base_content: Option<&str>,
) -> AutoResolveFileResult {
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
        return result;
    }
    let Some(base) = base_content else {
        result.skipped = true;
        result.skip_reason = "无 base 版本信息".into();
        return result;
    };
    let base_lines: Vec<&str> = base.lines().collect();

    let blocks = crate::vcs::parse_conflict_blocks(working_content);
    result.total_blocks = blocks.len() as u32;

    let mut choices: Vec<crate::models::BlockChoice> = Vec::new();
    for b in &blocks {
        match decide_block(&b.ours, &b.theirs, &base_lines) {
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
        return result;
    }

    // 写回（未决策的块原样保留）
    if let Err(e) = crate::vcs::resolve_blocks_in_file_with_path(file, &choices, working_content) {
        result.skipped = true;
        result.skip_reason = format!("写入失败: {}", e);
        result.resolved_blocks = 0;
        result.decisions.clear();
        return result;
    }

    // 只解决了部分块：剩余块仍需人工，文件不能整体标记为已解决
    if result.resolved_blocks < result.total_blocks {
        result.skipped = true;
        result.skip_reason = format!(
            "仍有 {} 块需人工处理",
            result.total_blocks - result.resolved_blocks
        );
    }
    result
}
