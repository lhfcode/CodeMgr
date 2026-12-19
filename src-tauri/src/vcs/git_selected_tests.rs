use super::{
    commit_selected, commit_selected_with_branch, status, undo_expected_commit, undo_on_branch,
};
use std::{
    fs,
    path::PathBuf,
    process::{Command, Output},
    sync::atomic::{AtomicU64, Ordering},
};

struct Repo(PathBuf);
impl Repo {
    fn new() -> Self {
        static NEXT: AtomicU64 = AtomicU64::new(0);
        let r = Self(std::env::temp_dir().join(format!(
                "codemgr-selected-{}-{}-{}",
                std::process::id(),
                std::time::SystemTime::now()
                    .duration_since(std::time::UNIX_EPOCH)
                    .unwrap()
                    .as_nanos(),
                NEXT.fetch_add(1, Ordering::Relaxed)
            )));
        fs::create_dir(&r.0).unwrap();
        r.git(&["init", "-q", "-b", "main"]);
        for (k, v) in [
            ("user.name", "Test"),
            ("user.email", "test@example.invalid"),
            ("commit.gpgsign", "false"),
            ("core.hooksPath", "test-hooks"),
        ] {
            r.git(&["config", k, v]);
        }
        r
    }
    fn run(&self, a: &[&str]) -> Output {
        Command::new("git")
            .args(a)
            .current_dir(&self.0)
            .output()
            .unwrap()
    }
    fn git(&self, a: &[&str]) -> String {
        let o = self.run(a);
        assert!(
            o.status.success(),
            "{a:?}: {}",
            String::from_utf8_lossy(&o.stderr)
        );
        String::from_utf8(o.stdout).unwrap().trim().to_string()
    }
    fn write(&self, f: &str, s: &str) {
        let file = self.0.join(f);
        fs::create_dir_all(file.parent().unwrap()).unwrap();
        fs::write(file, s).unwrap();
    }
    fn path(&self) -> &str {
        self.0.to_str().unwrap()
    }
    fn index(&self) -> Vec<u8> {
        fs::read(self.0.join(".git/index")).unwrap()
    }
    fn base(&self) {
        self.write("base", "original");
        self.git(&["add", "--", "base"]);
        self.git(&["commit", "-qm", "initial"]);
    }
    async fn commit(&self, files: &[&str]) -> Result<(String, String), String> {
        commit_selected(
            self.path(),
            &files.iter().map(|s| s.to_string()).collect::<Vec<_>>(),
            "test selection",
        )
        .await
    }
}
impl Drop for Repo {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

#[tokio::test]
async fn initial_literal_paths_and_directory_boundaries() {
    let r = Repo::new();
    r.write("nest/[x]", "one");
    r.write("nest/x", "two");
    r.write("-option", "three");
    assert!(status(r.path())
        .await
        .changes
        .iter()
        .any(|c| c.path == "nest/[x]"));
    assert!(r.commit(&["nest"]).await.is_err());
    let (_, id) = r.commit(&["nest/[x]", "-option"]).await.unwrap();
    assert_eq!(r.git(&["rev-parse", "HEAD"]), id);
    assert_eq!(
        r.git(&["ls-tree", "-r", "--name-only", "HEAD"]),
        "-option\nnest/[x]"
    );
    assert!(undo_expected_commit(r.path(), &id).await.is_err());
}

#[tokio::test]
async fn unrelated_staging_and_partial_rename_leave_index_byte_identical() {
    let r = Repo::new();
    r.base();
    r.write("mine", "mine");
    r.write("other", "other");
    r.git(&["add", "--", "other"]);
    let before = r.index();
    assert!(r.commit(&["mine"]).await.unwrap_err().contains("other"));
    assert_eq!(r.index(), before);
    r.git(&["reset", "-q", "HEAD", "--", "other"]);
    r.git(&["mv", "base", "renamed"]);
    let before = r.index();
    assert!(r.commit(&["renamed"]).await.is_err());
    assert_eq!(r.index(), before);
    r.commit(&["base", "renamed"]).await.unwrap();
    assert_eq!(r.git(&["ls-tree", "-r", "--name-only", "HEAD"]), "renamed");
}

#[tokio::test]
async fn merge_requires_explicit_resolution_and_every_staged_path() {
    let r = Repo::new();
    r.base();
    r.git(&["checkout", "-qb", "side"]);
    r.write("base", "theirs");
    r.write("from-side", "other");
    r.git(&["add", "-A"]);
    r.git(&["commit", "-qm", "side"]);
    r.git(&["checkout", "-q", "main"]);
    r.write("base", "ours");
    r.git(&["commit", "-qam", "main"]);
    assert!(!r.run(&["merge", "side"]).status.success());
    let before = r.index();
    assert!(r
        .commit(&["base", "from-side"])
        .await
        .unwrap_err()
        .contains("冲突"));
    assert_eq!(r.index(), before);
    r.write("base", "resolved");
    r.git(&["add", "base"]);
    let before = r.index();
    assert!(r.commit(&["base"]).await.is_err());
    assert_eq!(r.index(), before);
    let (_, id) = r.commit(&["base", "from-side"]).await.unwrap();
    assert_eq!(
        r.git(&["show", "-s", "--format=%P", "HEAD"])
            .split_whitespace()
            .count(),
        2
    );
    assert!(undo_expected_commit(r.path(), &id).await.is_err());
}

#[tokio::test]
async fn split_index_preserves_unselected_worktree_changes() {
    let r = Repo::new();
    r.base();
    r.git(&["update-index", "--split-index"]);
    r.write("base", "outside");
    r.write("selected", "inside");
    r.commit(&["selected"]).await.unwrap();
    assert_eq!(r.git(&["show", "HEAD:base"]), "original");
    assert_eq!(r.git(&["diff", "--name-only"]), "base");
    assert!(!r.git(&["rev-parse", "--shared-index-path"]).is_empty());
}

#[tokio::test]
async fn refuses_hooks_or_existing_lock_without_mutation() {
    let r = Repo::new();
    r.base();
    r.write("base", "edit");
    let h = r.git(&["rev-parse", "HEAD"]);
    let before = r.index();
    r.write("test-hooks/pre-commit", "#!/bin/sh\nexit 1\n");
    assert!(r.commit(&["base"]).await.unwrap_err().contains("钩子"));
    assert_eq!(r.index(), before);
    fs::remove_file(r.0.join("test-hooks/pre-commit")).unwrap();
    r.write(".git/index.lock", "someone else");
    assert!(r.commit(&["base"]).await.is_err());
    assert_eq!(
        fs::read_to_string(r.0.join(".git/index.lock")).unwrap(),
        "someone else"
    );
    assert_eq!(r.git(&["rev-parse", "HEAD"]), h);
    assert_eq!(r.index(), before);
}

#[tokio::test]
async fn undo_requires_exact_unpublished_attached_tip_and_preserves_changes() {
    let r = Repo::new();
    r.base();
    let base = r.git(&["rev-parse", "HEAD"]);
    r.write("base", "committed");
    let (_, id, receipt) = commit_selected_with_branch(r.path(), &["base".to_owned()], "tip")
        .await
        .unwrap();
    assert_eq!(receipt.as_deref(), Some("refs/heads/main"));
    r.git(&["checkout", "-qb", "same-oid"]);
    assert!(undo_on_branch(r.path(), &id, receipt.as_deref().unwrap())
        .await
        .is_err());
    assert!(undo_expected_commit(r.path(), &id).await.is_err());
    r.git(&["checkout", "-q", "main"]);
    r.git(&["branch", "-d", "same-oid"]);
    for bad in ["", "HEAD", "--all", &id[..7], &base, &format!("{id}\n")] {
        assert!(undo_expected_commit(r.path(), bad).await.is_err());
    }
    r.git(&["checkout", "-q", "--detach"]);
    assert!(undo_expected_commit(r.path(), &id).await.is_err());
    r.git(&["checkout", "-q", "main"]);
    r.git(&["update-ref", "refs/remotes/test/main", &id]);
    assert!(undo_expected_commit(r.path(), &id).await.is_err());
    r.git(&["update-ref", "-d", "refs/remotes/test/main"]);
    r.write(".git/MERGE_HEAD", &base);
    assert!(undo_expected_commit(r.path(), &id).await.is_err());
    fs::remove_file(r.0.join(".git/MERGE_HEAD")).unwrap();
    r.write("keep", "staged");
    r.git(&["add", "keep"]);
    r.write("base", "unstaged");
    let before = r.index();
    undo_expected_commit(r.path(), &id).await.unwrap();
    assert_eq!(r.index(), before);
    assert_eq!(r.git(&["rev-parse", "HEAD"]), base);
    assert_eq!(r.git(&["show", ":base"]), "committed");
    assert_eq!(fs::read_to_string(r.0.join("base")).unwrap(), "unstaged");
    assert!(undo_expected_commit(r.path(), &id).await.is_err());
}
