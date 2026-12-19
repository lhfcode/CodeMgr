use super::resolve_manual_side;
use std::{
    fs,
    path::PathBuf,
    process::{Command, Output},
};

struct Repo(PathBuf);
const TARGET: &str = "dir/-[x]";
const NEIGHBOR: &str = "dir/-x";

impl Repo {
    fn run(&self, args: &[&str]) -> Output {
        Command::new("git")
            .current_dir(&self.0)
            .arg("--literal-pathspecs")
            .args(args)
            .output()
            .unwrap()
    }
    fn git(&self, args: &[&str]) -> String {
        let out = self.run(args);
        assert!(
            out.status.success(),
            "{args:?}: {}",
            String::from_utf8_lossy(&out.stderr)
        );
        String::from_utf8(out.stdout).unwrap()
    }
    fn conflict(ours_deleted: bool) -> Self {
        static NEXT: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
        let path = std::env::temp_dir().join(format!(
            "codemgr-manual-{}-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos(),
            NEXT.fetch_add(1, std::sync::atomic::Ordering::Relaxed)
        ));
        fs::create_dir(&path).unwrap();
        let r = Self(path);
        r.git(&["init", "-q", "-b", "ours"]);
        for (key, value) in [
            ("user.name", "Test"),
            ("user.email", "test@example.invalid"),
            ("commit.gpgsign", "false"),
            ("core.hooksPath", "disabled-hooks"),
            ("rerere.enabled", "false"),
        ] {
            r.git(&["config", key, value]);
        }
        fs::create_dir(r.0.join("dir")).unwrap();
        for f in [TARGET, NEIGHBOR, "ordinary"] {
            fs::write(r.0.join(f), "base").unwrap();
        }
        r.git(&["add", "."]);
        r.git(&["commit", "-qm", "base"]);
        r.git(&["branch", "theirs"]);
        for (branch, delete) in [("ours", ours_deleted), ("theirs", !ours_deleted)] {
            r.git(&["checkout", "-q", branch]);
            if delete {
                r.git(&["rm", "--", TARGET]);
            } else {
                fs::write(r.0.join(TARGET), branch).unwrap();
            }
            fs::write(r.0.join(NEIGHBOR), branch).unwrap();
            r.git(&["commit", "-qam", branch]);
        }
        r.git(&["checkout", "-q", "ours"]);
        assert_eq!(
            r.run(&["merge", "--no-edit", "theirs"]).status.code(),
            Some(1)
        );
        r
    }
    async fn pick(&self, f: &str, side: &str, label: &str) -> Result<String, String> {
        resolve_manual_side(self.0.to_str().unwrap(), f, side, label).await
    }
}
impl Drop for Repo {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

#[tokio::test]
async fn resolve_modify_delete_both_directions_and_both_choices() {
    for ours_deleted in [false, true] {
        for side in ["ours", "theirs"] {
            let r = Repo::conflict(ours_deleted);
            let neighbor = r.git(&["ls-files", "-u", "-z", "--", NEIGHBOR]);
            let content = fs::read(r.0.join(NEIGHBOR)).unwrap();
            assert!(!neighbor.is_empty());
            let delete = (side == "ours") == ours_deleted;
            // 使用与真实选择相反的旧标签；判断依据必须来自索引。
            r.pick(TARGET, side, if delete { "UU" } else { "DD" })
                .await
                .unwrap();
            assert!(r.git(&["ls-files", "-u", "--", TARGET]).is_empty());
            if delete {
                assert!(r.git(&["ls-files", "--", TARGET]).is_empty());
                assert!(!r.0.join(TARGET).exists());
            } else {
                assert_eq!(r.git(&["show", &format!(":{TARGET}")]), side);
                assert_eq!(fs::read_to_string(r.0.join(TARGET)).unwrap(), side);
            }
            assert_eq!(r.git(&["ls-files", "-u", "-z", "--", NEIGHBOR]), neighbor);
            assert_eq!(fs::read(r.0.join(NEIGHBOR)).unwrap(), content);
        }
    }
}

#[tokio::test]
async fn undo_resolution_refuses_unrelated_or_dirty_files_and_uses_literal_path() {
    let r = Repo::conflict(false);
    let root = r.0.to_str().unwrap();
    fs::write(r.0.join("ordinary"), "preserve me").unwrap();
    assert!(super::unresolve(root, "ordinary").await.is_err());
    assert_eq!(fs::read_to_string(r.0.join("ordinary")).unwrap(), "preserve me");
    // Use a content/content conflict; a literal bracket must not expand to a sibling.
    let named = "dir/[f]";
    let setup = "side";
    r.git(&["merge", "--abort"]);
    r.git(&["checkout", "-qb", setup]);
    for f in [named, "dir/f"] { fs::write(r.0.join(f), "left").unwrap(); }
    r.git(&["add", "--", named,"dir/f"]); r.git(&["commit","-qm","left"]);
    r.git(&["checkout","-q","ours"]);
    for f in [named, "dir/f"] { fs::write(r.0.join(f), "right").unwrap(); }
    r.git(&["add", "--", named,"dir/f"]); r.git(&["commit","-qm","right"]);
    assert_eq!(r.run(&["merge",setup]).status.code(),Some(1));
    fs::write(r.0.join(named),"chosen").unwrap(); r.git(&["add","--",named]);
    let other = r.git(&["ls-files","-u","--","dir/f"]);
    fs::write(r.0.join(named),"later edits").unwrap();
    assert!(super::unresolve(root,named).await.is_err());
    assert_eq!(fs::read_to_string(r.0.join(named)).unwrap(),"later edits");
    fs::write(r.0.join(named),"chosen").unwrap();
    super::unresolve(root,named).await.unwrap();
    assert!(!r.git(&["ls-files","-u","--",named]).is_empty());
    assert_eq!(r.git(&["ls-files","-u","--","dir/f"]),other);
}

#[tokio::test]
async fn prediction_only_lists_literal_paths_from_local_upstream() {
    let r = Repo::conflict(false);
    r.git(&["merge", "--abort"]);
    r.git(&["branch", "--set-upstream-to=theirs"]);
    let mut paths = super::predict_pull_conflicts(r.0.to_str().unwrap())
        .await
        .unwrap()
        .unwrap();
    paths.sort();
    assert_eq!(paths, [TARGET, NEIGHBOR]);
    let oid = "a".repeat(40);
    assert!(super::predicted_conflict_paths(&format!("{oid}\0")).is_none());
    assert!(super::predicted_conflict_paths(&format!("{oid}\0partial")).is_none());
    assert_eq!(
        super::predicted_conflict_paths(&format!("{oid}\0a\nb\0")).unwrap(),
        ["a\nb"]
    );
}

#[tokio::test]
async fn reject_stale_file_directory_and_invalid_side_without_changes() {
    let r = Repo::conflict(false);
    fs::write(r.0.join("ordinary"), "unstaged").unwrap();
    let index = r.git(&["ls-files", "--stage", "-z"]);
    for (f, side) in [("ordinary", "ours"), ("dir", "ours"), (TARGET, "other")] {
        assert!(r.pick(f, side, "DD").await.is_err());
        assert_eq!(r.git(&["ls-files", "--stage", "-z"]), index);
    }
    assert_eq!(
        fs::read_to_string(r.0.join("ordinary")).unwrap(),
        "unstaged"
    );
    r.pick(TARGET, "ours", "DD").await.unwrap();
    let resolved = r.git(&["ls-files", "--stage", "-z"]);
    assert!(r.pick(TARGET, "theirs", "DD").await.is_err());
    assert_eq!(r.git(&["ls-files", "--stage", "-z"]), resolved);
    assert_eq!(fs::read_to_string(r.0.join(TARGET)).unwrap(), "ours");
}
