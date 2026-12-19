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

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    struct Tree(PathBuf);

    impl Tree {
        fn new() -> Self {
            let root = std::env::temp_dir().join(format!("codemgr-scan-{}", uuid::Uuid::new_v4()));
            fs::create_dir(&root).unwrap();
            Self(root)
        }

        fn dirs(&self, paths: &[&str]) {
            for path in paths {
                fs::create_dir_all(self.0.join(path)).unwrap();
            }
        }
    }

    impl Drop for Tree {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    fn hits(root: &Path, depth: u32) -> Vec<(String, String)> {
        let mut results = scan_repositories(root.to_str().unwrap(), depth)
            .into_iter()
            .map(|hit| (hit.name, hit.vcs))
            .collect::<Vec<_>>();
        results.sort();
        results
    }

    #[test]
    fn depth_counts_root_as_the_first_level() {
        let tree = Tree::new();
        tree.dirs(&["direct/.git", "group/deep/.svn"]);
        let direct = tree.0.join("direct");
        assert!(hits(&direct, 0).is_empty());
        let git = ("direct".to_owned(), "git".to_owned());
        let svn = ("deep".to_owned(), "svn".to_owned());
        assert_eq!(hits(&direct, 1), [git.clone()]);
        assert!(hits(&tree.0, 1).is_empty());
        assert_eq!(hits(&tree.0, 2), [git.clone()]);
        assert_eq!(hits(&tree.0, 3), [svn, git]);
    }

    #[test]
    fn prunes_hidden_and_generated_dirs_but_keeps_similar_names() {
        let tree = Tree::new();
        tree.dirs(&[
            "group/node_modules/dependency/.git",
            "target/compiled/.svn",
            ".cache/hidden/.git",
            "targeted/visible/.svn",
        ]);
        assert_eq!(hits(&tree.0, 5), [("visible".into(), "svn".into())]);
    }

    #[test]
    fn stops_at_git_and_svn_roots_without_skipping_siblings() {
        let tree = Tree::new();
        tree.dirs(&[
            "alpha/.git",
            "alpha/nested/.svn",
            "beta/.svn",
            "beta/nested/.git",
        ]);
        assert_eq!(
            hits(&tree.0, 4),
            [
                ("alpha".into(), "git".into()),
                ("beta".into(), "svn".into())
            ]
        );
    }
}
