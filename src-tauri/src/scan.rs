use crate::models::ScanHit;
use std::path::{Path, PathBuf};

const SKIP_DIRS: &[&str] = &[
    "node_modules",
    "target",
    "dist",
    "build",
    "vendor",
    "__pycache__",
    ".venv",
    "venv",
    "$RECYCLE.BIN",
    "System Volume Information",
];

/// 递归扫描 root 下的 git / svn 仓库，最多 depth 层
pub fn scan_repositories(root: &str, depth: u32) -> Vec<ScanHit> {
    let mut hits = Vec::new();
    let base = PathBuf::from(root);
    if !base.is_dir() {
        return hits;
    }
    walk(&base, depth, &mut hits);
    hits
}

fn walk(dir: &Path, depth: u32, hits: &mut Vec<ScanHit>) {
    if depth == 0 {
        return;
    }
    let Ok(read_dir) = std::fs::read_dir(dir) else {
        return;
    };
    let entries: Vec<_> = read_dir.flatten().collect();

    let mut has_git = false;
    let mut has_svn = false;
    for entry in &entries {
        let name = entry.file_name().to_string_lossy().into_owned();
        if name == ".git" {
            has_git = true;
        } else if name == ".svn" {
            has_svn = true;
        }
    }
    if has_git || has_svn {
        let vcs = if has_git { "git" } else { "svn" };
        let path_str = dir.to_string_lossy().replace('/', "\\");
        let name = dir
            .file_name()
            .map(|n| n.to_string_lossy().into_owned())
            .unwrap_or_else(|| path_str.clone());
        hits.push(ScanHit {
            name,
            path: path_str,
            vcs: vcs.to_string(),
        });
        // 仓库目录下不再深入
        return;
    }

    for entry in &entries {
        let p = entry.path();
        if !p.is_dir() {
            continue;
        }
        let fname = entry.file_name().to_string_lossy().into_owned();
        if fname.starts_with('.') || SKIP_DIRS.contains(&fname.as_str()) {
            continue;
        }
        walk(&p, depth - 1, hits);
    }
}
