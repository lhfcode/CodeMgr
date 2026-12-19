use super::*;
use std::{
    fs,
    path::{Path, PathBuf},
    process::Command,
};

#[test]
fn status_columns_prefer_non_text_and_preserve_paths() {
    for (columns, kind) in [
        ("CC    C", "tree"),
        (" C    C", "tree"),
        ("CC     ", "property"),
        (" C     ", "property"),
        ("C      ", "text"),
    ] {
        let c = status_entry(&format!("{columns}  leading & 中文")).unwrap();
        assert_eq!(
            (c.path.as_str(), c.conflict_kind.as_str()),
            (" leading & 中文", kind)
        );
        assert!(c.conflict);
    }
    assert!(status_entry("      >   local edit, incoming file delete").is_none());
    assert!(status_entry("Summary of conflicts:").is_none());
}

#[test]
fn info_branch_uses_the_entry_and_decodes_url_once() {
    let xml = r#"<info><entry kind="dir"
        path="." revision="23"><url>file:///r/中文%20&amp;%40&#x2B;&#43;&amp;apos;/</url>
        <relative-url>^/other</relative-url><commit revision="7"/></entry></info>"#;
    assert_eq!(info_branch(xml).as_deref(), Some("r23 · 中文%20&%40++&apos;"));
    assert_eq!(info_branch(r#"<entry revision="0"><url></url></entry>"#).as_deref(), Some("r0"));
    for invalid in ["", "<info/>", r#"<entry><commit revision="5"/></entry>"#,
        r#"<entry revision=""></entry>"#, r#"<entry revision="9">"#] {
        assert_eq!(info_branch(invalid), None);
    }
}

struct Temp(PathBuf);
impl Drop for Temp {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}
fn run(cwd: &Path, program: &str, args: &[&str]) {
    let out = Command::new(program)
        .args(args)
        .current_dir(cwd)
        .output()
        .unwrap();
    assert!(
        out.status.success(),
        "{program} {args:?}: {}",
        String::from_utf8_lossy(&out.stderr)
    );
}

#[tokio::test]
#[ignore = "requires svn and svnadmin on PATH"]
async fn info_matches_show_item_in_real_working_subdirectory() {
    let root = std::env::temp_dir().join(format!("codemgr-svn-info-{}", uuid::Uuid::new_v4()));
    fs::create_dir(&root).unwrap();
    let _guard = Temp(root.clone());
    run(&root, "svnadmin", &["create", "repo"]);
    let url = tauri::Url::from_directory_path(root.join("repo")).unwrap();
    run(&root, "svn", &["checkout", url.as_str(), "working copy"]);
    let wc = root.join("working copy");
    let dir = "子 目录 & @#%";
    fs::create_dir(wc.join(dir)).unwrap();
    run(&wc, "svn", &["add", "--force", "."]);
    run(&wc, "svn", &["commit", "-m", "subdirectory"]);
    run(&wc, "svn", &["mkdir", "other"]);
    run(&wc, "svn", &["commit", "-m", "advance revision elsewhere"]);
    run(&wc, "svn", &["update"]);
    let sub = wc.join(dir);
    let path = sub.to_str().unwrap();
    let plain_url = repo_url(path, "svn").await.unwrap();
    let old_segment = plain_url.trim_end_matches('/').rsplit('/').next().unwrap();
    let st = status(path, "svn").await;
    assert!(st.clean && st.error.is_none(), "{st:?}");
    assert_eq!(st.branch, format!("r2 · {old_segment}"));
    let outside = status(root.to_str().unwrap(), "svn").await;
    assert!(outside.error.is_some() && !outside.clean && outside.branch.is_empty());
}

#[tokio::test]
#[ignore = "requires svn and svnadmin on PATH"]
async fn property_tree_binary_and_mixed_conflicts_in_temporary_svn() {
    let root = std::env::temp_dir().join(format!(
        "codemgr-svn-status-{}-{}",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos()
    ));
    fs::create_dir(&root).unwrap();
    let _guard = Temp(root.clone());
    run(&root, "svnadmin", &["create", "server"]);
    let url = tauri::Url::from_directory_path(root.join("server")).unwrap();
    run(&root, "svn", &["checkout", url.as_str(), "local"]);
    let wc = root.join("local");
    let remote = root.join("remote");
    let p = wc.to_str().unwrap();
    for f in [
        "tree.txt",
        "text.txt",
        "binary",
        "prop only.txt",
        "mixed.txt",
    ] {
        fs::write(wc.join(f), "base\n").unwrap();
    }
    run(
        &wc,
        "svn",
        &[
            "add",
            "tree.txt",
            "text.txt",
            "binary",
            "prop only.txt",
            "mixed.txt",
        ],
    );
    run(
        &wc,
        "svn",
        &[
            "propset",
            "svn:mime-type",
            "application/octet-stream",
            "binary",
        ],
    );
    run(&wc, "svn", &["commit", "-m", "base"]);
    run(&root, "svn", &["checkout", url.as_str(), "remote"]);
    run(&wc, "svn", &["propset", "demo", "local", "prop only.txt"]);
    let before = status(p, "svn").await;
    assert!(!before.clean && before.error.is_none());
    assert_eq!(before.conflict_count, 0);
    assert_eq!(before.changes.len(), 1);
    assert_eq!(before.changes[0].status, "modified");
    for (dir, side) in [(&wc, "local"), (&remote, "remote")] {
        for f in ["text.txt", "binary", "mixed.txt"] {
            fs::write(dir.join(f), format!("{side}\n")).unwrap();
        }
        run(dir, "svn", &["propset", "demo", side, "mixed.txt"]);
    }
    run(
        &remote,
        "svn",
        &["propset", "demo", "remote", "prop only.txt"],
    );
    fs::write(wc.join("tree.txt"), "keep me\n").unwrap();
    run(&remote, "svn", &["rm", "tree.txt"]);
    run(&remote, "svn", &["commit", "-m", "incoming"]);
    let updated = update(p, "svn").await.unwrap();
    assert!(updated.has_conflict && !updated.ok);
    let result = status(p, "svn").await;
    assert_eq!(result.conflict_count, 5, "{:?}", result.changes);
    assert!(!result.clean);
    for (f, kind) in [
        ("tree.txt", "tree"),
        ("prop only.txt", "property"),
        ("mixed.txt", "property"),
        ("binary", "binary"),
        ("text.txt", "text"),
    ] {
        let c = result.changes.iter().find(|c| c.path == f).unwrap();
        assert_eq!(c.conflict_kind, kind);
        assert_eq!(
            c.conflict_blocks,
            if kind == "text" { Some(1) } else { None }
        );
        assert_eq!(
            require_text_conflict(p, f, "svn").await.is_ok(),
            kind == "text"
        );
    }
    fs::write(wc.join("text.txt"), "<<<<<<< orphan\n").unwrap();
    let incomplete = status(p, "svn").await;
    assert_eq!(incomplete.conflict_count, 5);
    let text = incomplete.changes.iter().find(|c| c.path == "text.txt").unwrap();
    assert_eq!(text.conflict_kind, "text");
    assert_eq!(text.conflict_blocks, Some(0));
}
