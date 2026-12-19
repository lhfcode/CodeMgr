use super::diagnose_git;
use std::{
    fs,
    io::Write,
    path::PathBuf,
    process::{Command, Stdio},
};

struct Repo(PathBuf);
impl Repo {
    fn new() -> Self {
        let r = Self(std::env::temp_dir().join(format!("codemgr-diag-{}", uuid::Uuid::new_v4())));
        fs::create_dir(&r.0).unwrap();
        r.git(&["init", "-q", "-b", "main"], "");
        r
    }
    fn path(&self) -> &str {
        self.0.to_str().unwrap()
    }
    fn git(&self, args: &[&str], input: &str) -> String {
        let mut p = Command::new("git")
            .args(args)
            .current_dir(&self.0)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .unwrap();
        p.stdin.take().unwrap().write_all(input.as_bytes()).unwrap();
        let o = p.wait_with_output().unwrap();
        assert!(
            o.status.success(),
            "{args:?}: {}",
            String::from_utf8_lossy(&o.stderr)
        );
        String::from_utf8(o.stdout).unwrap().trim().to_owned()
    }
    fn branch(&self, name: &str, stamp: &str) -> String {
        let tree = self.git(&["mktree"], "");
        let content =
            format!("tree {tree}\nauthor A <a@b> {stamp}\ncommitter A <a@b> {stamp}\n\nfixture\n");
        let oid = self.git(
            &[
                "hash-object",
                "--literally",
                "-w",
                "-t",
                "commit",
                "--stdin",
            ],
            &content,
        );
        self.git(&["update-ref", &format!("refs/heads/{name}"), &oid], "");
        oid
    }
}
impl Drop for Repo {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

#[tokio::test]
async fn unborn_including_orphan_with_other_refs() {
    let r = Repo::new();
    let empty = diagnose_git(r.path()).await.unwrap();
    assert!(empty.last_commit_date.is_none() && empty.inactive_branches.is_empty());
    r.branch("other", "0 +0000");
    let orphan = diagnose_git(r.path()).await.unwrap();
    assert!(orphan.last_commit_date.is_none());
    assert_eq!(orphan.inactive_branches[0].name, "other");
}

#[tokio::test]
async fn malformed_dates_do_not_impersonate_epoch_or_hide_other_results() {
    let r = Repo::new();
    r.branch("main", "0 +0000");
    let bad = r.branch("malformed", "bad +0000");
    r.branch("missing", "");
    r.branch("overflow", "18446744073709551616 +0000");
    r.git(&["update-ref", "refs/remotes/origin/malformed", &bad], "");
    let d = diagnose_git(r.path()).await.unwrap();
    assert_eq!(d.last_commit_date.as_deref(), Some("1970-01-01 00:00"));
    let old: Vec<_> = d
        .inactive_branches
        .iter()
        .map(|b| (b.name.as_str(), b.last_commit.as_str()))
        .collect();
    assert_eq!(old, [("main", "1970-01-01")]);
    assert_eq!(d.duplicate_branches, ["malformed"]);
    r.git(&["symbolic-ref", "HEAD", "refs/heads/malformed"], "");
    assert!(diagnose_git(r.path())
        .await
        .unwrap()
        .last_commit_date
        .is_none());
}

#[tokio::test]
async fn missing_head_object_is_not_unborn() {
    let r = Repo::new();
    let oid = r.branch("main", "0 +0000");
    fs::remove_file(r.0.join(".git/objects").join(&oid[..2]).join(&oid[2..])).unwrap();
    let err = diagnose_git(r.path()).await.unwrap_err();
    assert!(err.contains("log HEAD"), "{err}");
}

#[tokio::test]
async fn missing_non_head_branch_object_reports_failed_local_enumeration() {
    let r = Repo::new();
    r.branch("main", "0 +0000");
    let oid = r.branch("other", "1000000000 +0000");
    fs::remove_file(r.0.join(".git/objects").join(&oid[..2]).join(&oid[2..])).unwrap();
    let err = diagnose_git(r.path()).await.unwrap_err();
    assert!(
        err.contains("for-each-ref refs/heads") && !err.contains("(0)"),
        "{err}"
    );
}

#[tokio::test]
async fn failed_local_or_remote_inventory_cannot_report_clean() {
    for namespace in ["heads", "remotes/origin"] {
        let r = Repo::new();
        r.branch("main", "0 +0000");
        let refs = r.0.join(".git/refs").join(namespace);
        fs::create_dir_all(&refs).unwrap();
        fs::write(refs.join("broken"), "not-an-oid\n").unwrap();
        let err = diagnose_git(r.path()).await.unwrap_err();
        assert!(
            err.contains(&format!("for-each-ref refs/{namespace}")) && err.contains("broken"),
            "{err}"
        );
    }
}
