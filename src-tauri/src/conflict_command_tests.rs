//! 用独立 Git 工作副本检查真正写入的文件和索引，而非仅检查返回值。
use super::*;
use std::{
    ffi::OsStr,
    fs,
    path::{Path, PathBuf},
    process::Command,
};

#[test]
fn commit_result_exposes_status_and_identity_at_top_level() {
    let result = crate::models::CommitResult {
        operation: crate::models::OpResult {
            ok: true,
            has_conflict: false,
            output: "committed".into(),
        },
        commit_oid: Some("a".repeat(40)),
    };
    assert_eq!(
        serde_json::to_value(result).unwrap(),
        serde_json::json!({
            "ok": true, "has_conflict": false, "output": "committed", "commit_oid": "a".repeat(40)
        })
    );
}

#[tokio::test]
async fn drop_detection_preserves_order_and_resolves_worktree_and_svn_roots() {
    let dir = TempRepo::new();
    let git_path = dir.0.join("git demo");
    let svn_path = dir.0.join("svn demo");
    std::fs::create_dir_all(git_path.join("src")).unwrap();
    std::fs::write(git_path.join(".git"), "gitdir: elsewhere").unwrap();
    std::fs::create_dir_all(svn_path.join(".svn")).unwrap();
    let ordinary = dir.0.join("plain");
    std::fs::create_dir(&ordinary).unwrap();
    let paths = [git_path.join("src"), ordinary, svn_path.clone(), git_path.clone()];
    let hits = detect_many_vcs(paths.iter().map(|p|p.to_string_lossy().into_owned()).collect()).await.unwrap();
    assert_eq!(hits.len(),4);
    assert!(hits[1].is_none());
    assert_eq!(hits[0].as_ref().unwrap().root,hits[3].as_ref().unwrap().root);
    assert_eq!(hits[0].as_ref().unwrap().vcs,"git");
    assert_eq!(hits[2].as_ref().unwrap().vcs,"svn");
}

struct TempRepo(PathBuf);
impl TempRepo {
    fn new() -> Self {
        let nonce = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let dir =
            std::env::temp_dir().join(format!("codemgr-conflicts-{}-{nonce}", std::process::id()));
        fs::create_dir(&dir).unwrap();
        Self(dir)
    }
}
impl Drop for TempRepo {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}
fn git(repo: &Path, args: &[&str], expected: i32) -> Vec<u8> {
    let o = Command::new("git")
        .current_dir(repo)
        .args([
            "-c",
            "user.name=Test",
            "-c",
            "user.email=test@example.invalid",
            "-c",
            "commit.gpgsign=false",
            "-c",
            "core.hooksPath=NUL",
            "-c",
            "rerere.enabled=false",
        ])
        .args(args)
        .output()
        .unwrap();
    assert_eq!(
        o.status.code(),
        Some(expected),
        "git {args:?}: {}",
        String::from_utf8_lossy(&o.stderr)
    );
    o.stdout
}
async fn assert_only_a_resolved(root: &Path, a: &str, b: &str) {
    let path = root.to_str().unwrap();
    let before_b = git(root, &["ls-files", "-u", "--", b], 0);
    let contents_b = fs::read(root.join(b)).unwrap();
    assert!(!before_b.is_empty());
    assert!(!git(root, &["ls-files", "-u", "--", a], 0).is_empty());
    let preview = vcs::read_conflict_file(path, a).unwrap();
    let choices = preview
        .blocks
        .iter()
        .map(|x| BlockChoice {
            start_line: x.start_line,
            choice: "theirs".into(),
        })
        .collect::<Vec<_>>();
    let after = vcs::render_resolution(&preview.snapshot, &choices, true).unwrap();
    // 读取预览后外部编辑：磁盘和索引都不能被旧选择覆盖。
    let external = format!("external edit\n{}", preview.snapshot);
    let index_before = git(root, &["ls-files", "-u", "--", a], 0);
    fs::write(root.join(a), &external).unwrap();
    assert!(
        apply_text_result(path, "git", a, "", preview.snapshot.clone(), after.clone(), true)
            .await
            .is_err()
    );
    assert_eq!(fs::read_to_string(root.join(a)).unwrap(), external);
    assert_eq!(git(root, &["ls-files", "-u", "--", a], 0), index_before);
    fs::write(root.join(a), &preview.snapshot).unwrap();
    apply_text_result(path, "git", a, "", preview.snapshot.clone(), after.clone(), true)
        .await
        .unwrap();
    assert!(git(root, &["ls-files", "-u", "--", a], 0).is_empty());
    assert_eq!(fs::read_to_string(root.join(a)).unwrap(), after);
    assert_eq!(git(root, &["ls-files", "-u", "--", b], 0), before_b);
    assert_eq!(fs::read(root.join(b)).unwrap(), contents_b);
}

#[test]
fn writes_require_registered_project_and_matching_vcs() {
    let dir = TempRepo::new();
    let listed = dir.0.join("listed");
    let other = dir.0.join("other");
    fs::create_dir(&listed).unwrap();
    fs::create_dir(&other).unwrap();
    let p = listed.to_str().unwrap();
    let store = Store::new(dir.0.join("config"));
    store
        .save_projects(&[Project {
            name: "test".into(),
            path: p.into(),
            vcs: "git".into(),
            group: String::new(),
            alias: String::new(),
            color: String::new(),
            auto_update: false,
        }])
        .unwrap();
    assert!(ensure_write_project(&store, p, "git").is_ok());
    assert!(ensure_write_project(&store, p, "svn").is_err());
    assert!(ensure_write_project(&store, p, "other").is_err());
    assert!(ensure_write_project(&store, other.to_str().unwrap(), "git").is_err());
}

#[test]
fn known_project_requires_the_registered_directory() {
    let dir = TempRepo::new();
    let listed = dir.0.join("MixedCaseRepo");
    let nested = listed.join("child");
    let sibling = dir.0.join("MixedCaseRepo-copy");
    fs::create_dir_all(&nested).unwrap();
    fs::create_dir(&sibling).unwrap();
    let store = Store::new(dir.0.join("config"));
    let path = listed.to_str().unwrap();
    store
        .save_projects(&[Project {
            name: "listed".into(),
            path: path.into(),
            vcs: "git".into(),
            group: String::new(),
            alias: String::new(),
            color: String::new(),
            auto_update: false,
        }])
        .unwrap();
    ensure_known_project(&store, path).unwrap();
    #[cfg(windows)]
    {
        let lower = dir.0.join("mixedcaserepo");
        ensure_known_project(&store, lower.to_str().unwrap()).unwrap();
        ensure_known_project(&store, &path.replace('\\', "/")).unwrap();
    }
    for unlisted in [&nested, &sibling] {
        assert!(ensure_known_project(&store, unlisted.to_str().unwrap()).is_err());
    }
}

#[tokio::test]
async fn text_resolution_is_bound_to_file_and_snapshot() {
    let dir = conflicting_git_repo();
    let root = &dir.0;
    assert_only_a_resolved(root, "A.txt", "B.txt").await;
    check_auto_resolution(root).await;
}

fn conflicting_git_repo() -> TempRepo {
    let dir = TempRepo::new();
    let root = &dir.0;
    git(root, &["init", "-q", "-b", "main"], 0);
    for (branch, content) in [("main", "base"), ("side", "remote"), ("main", "local")] {
        if content == "remote" {
            git(root, &["switch", "-c", branch], 0);
        } else if content == "local" {
            git(root, &["switch", branch], 0);
        }
        for f in ["A.txt", "B.txt"] {
            fs::write(root.join(f), format!("{content}\n")).unwrap();
        }
        git(root, &["add", "--", "A.txt", "B.txt"], 0);
        git(root, &["commit", "-qm", content], 0);
    }
    git(root, &["merge", "side"], 1);
    dir
}

async fn check_auto_resolution(root: &Path) {
    let partial="<<<<<<< ours\ncommon\n=======\ncommon\n>>>>>>> theirs\nsection\n<<<<<<< ours\nlocal\n=======\nremote\n>>>>>>> theirs\n";
    fs::write(root.join("B.txt"), partial).unwrap();
    let path = root.to_str().unwrap();
    let report = auto_text_file(path, "git", "B.txt", "").await.unwrap();
    assert_eq!((report.resolved_blocks, report.total_blocks), (1, 2));
    assert!(!git(root, &["ls-files", "-u", "--", "B.txt"], 0).is_empty());
    assert!(fs::read_to_string(root.join("B.txt"))
        .unwrap()
        .starts_with("common\nsection\n<<<<<<<"));
    fs::write(
        root.join("B.txt"),
        "<<<<<<< ours\ncommon\n=======\ncommon\n>>>>>>> theirs\n",
    )
    .unwrap();
    auto_text_file(path, "git", "B.txt", "").await.unwrap();
    assert_eq!(git(root, &["show", ":B.txt"], 0), b"common\n");
}

// Force an actual git add failure, without sabotaging ls-files or mocking the mark command.
async fn pending_git_write(root: &Path, file: &str, after: &str) -> String {
    let path = root.to_str().unwrap();
    let lock = root.join(".git/index.lock");
    fs::write(&lock, b"owned by test").unwrap();
    let before = fs::read_to_string(root.join(file)).unwrap();
    let result = apply_text_result(path, "git", file, "", before, after.to_owned(), true)
        .await
        .unwrap();
    fs::remove_file(&lock).unwrap();
    assert_eq!(fs::read(root.join(file)).unwrap(), after.as_bytes());
    assert!(!git(root, &["ls-files", "-u", "--", file], 0).is_empty());
    match result {
        MarkResult::MarkPending { token, message } => {
            assert!(message.contains("index.lock"), "{message}");
            token
        }
        other => panic!("expected real mark failure: {other:?}"),
    }
}

#[tokio::test]
async fn retry_git_add_is_mark_only_and_target_bound() {
    let repo = conflicting_git_repo();
    let path = repo.0.to_str().unwrap();
    let token = pending_git_write(&repo.0, "A.txt", "final\n").await;
    let other_repo = TempRepo::new();
    assert!(
        retry_mark(other_repo.0.to_str().unwrap(), "git", "A.txt", "", &token)
            .await
            .is_err()
    );
    assert!(retry_mark(path, "svn", "A.txt", "", &token).await.is_err());
    assert!(retry_mark(path, "git", "B.txt", "", &token).await.is_err());
    assert!(retry_mark(path, "git", "A.txt", "", "forged")
        .await
        .is_err());
    assert_eq!(
        pending_verified(path, "git", "A.txt", "", None)
            .await
            .unwrap()
            .unwrap()
            .0
            .token,
        token
    );
    #[cfg(windows)]
    {
        // A transient sharing violation must not destroy a still-valid receipt on lookup.
        use std::os::windows::fs::OpenOptionsExt;
        let held = fs::File::options()
            .read(true)
            .share_mode(0)
            .open(repo.0.join("A.txt"))
            .unwrap();
        assert!(pending_verified(path, "git", "A.txt", "", None)
            .await
            .is_err());
        drop(held);
        assert_eq!(
            pending_verified(path, "git", "A.txt", "", None)
                .await
                .unwrap()
                .unwrap()
                .0
                .token,
            token
        );
    }
    // Deterministic mtime would change even if retry wrote identical bytes.
    let target = repo.0.join("A.txt");
    fs::File::options()
        .write(true)
        .open(&target)
        .unwrap()
        .set_modified(
            std::time::SystemTime::UNIX_EPOCH + std::time::Duration::from_secs(1_000_000_000),
        )
        .unwrap();
    let modified = fs::metadata(&target).unwrap().modified().unwrap();
    assert!(matches!(
        retry_mark(path, "git", "A.txt", "", &token).await.unwrap(),
        MarkResult::Resolved
    ));
    assert_eq!(fs::metadata(target).unwrap().modified().unwrap(), modified);
    assert_eq!(git(&repo.0, &["show", ":A.txt"], 0), b"final\n");
    assert!(!git(&repo.0, &["ls-files", "-u", "--", "B.txt"], 0).is_empty());
    assert!(retry_mark(path, "git", "A.txt", "", &token).await.is_err());
}

#[tokio::test]
async fn retry_refuses_changed_bytes_or_replaced_index_stages() {
    let repo = conflicting_git_repo();
    let path = repo.0.to_str().unwrap();
    let a = pending_git_write(&repo.0, "A.txt", "final\n").await;
    let b = pending_git_write(&repo.0, "B.txt", "final\n").await;
    fs::write(repo.0.join("A.txt"), b"final\r\n").unwrap();
    let index = git(&repo.0, &["ls-files", "-u"], 0);
    assert!(retry_mark(path, "git", "A.txt", "", &a).await.is_err());
    assert_eq!(fs::read(repo.0.join("A.txt")).unwrap(), b"final\r\n");
    assert_eq!(git(&repo.0, &["ls-files", "-u"], 0), index);
    fs::write(repo.0.join("A.txt"), b"final\n").unwrap();
    assert!(pending_verified(path, "git", "A.txt", "", None)
        .await
        .unwrap()
        .is_none());
    // Recreate the same path with DIFFERENT conflicting stages and identical result bytes.
    git(&repo.0, &["merge", "--abort"], 0);
    fs::write(repo.0.join("B.txt"), b"new local revision\n").unwrap();
    git(&repo.0, &["commit", "-qam", "another local version"], 0);
    git(&repo.0, &["merge", "side"], 1);
    fs::write(repo.0.join("B.txt"), b"final\n").unwrap();
    let index = git(&repo.0, &["ls-files", "-u"], 0);
    assert!(retry_mark(path, "git", "B.txt", "", &b).await.is_err());
    assert_eq!(git(&repo.0, &["ls-files", "-u"], 0), index);
}

#[tokio::test]
async fn auto_mark_failure_is_recoverable_until_external_resolution() {
    let repo = conflicting_git_repo();
    let path = repo.0.to_str().unwrap();
    fs::write(
        repo.0.join("A.txt"),
        b"<<<<<<< ours\ncommon\n=======\ncommon\n>>>>>>> theirs\n",
    )
    .unwrap();
    let lock = repo.0.join(".git/index.lock");
    fs::write(&lock, b"test").unwrap();
    let report = auto_text_file(path, "git", "A.txt", "").await.unwrap();
    fs::remove_file(lock).unwrap();
    assert!(report.skipped && report.resolved_blocks == 1 && report.total_blocks == 1);
    assert_eq!(fs::read(repo.0.join("A.txt")).unwrap(), b"common\n");
    let (r, guard) = pending_verified(path, "git", "A.txt", "", None)
        .await
        .unwrap()
        .unwrap();
    drop(guard);
    git(&repo.0, &["add", "--", "A.txt"], 0);
    assert!(pending_verified(path, "git", "A.txt", "", None)
        .await
        .unwrap()
        .is_none());
    assert!(mark_receipts::lookup(&r.root, "git", "A.txt").is_none());
    assert!(retry_mark(path, "git", "A.txt", "", &r.token)
        .await
        .is_err());
}

#[tokio::test]
#[ignore = "设置 CODEMGR_CONFLICT_FIXTURE，从测试仓库生成隔离副本；不修改原现场"]
async fn test_repo_c_copy() {
    let src = std::env::var_os("CODEMGR_CONFLICT_FIXTURE").expect("missing fixture");
    let src = Path::new(OsStr::new(&src));
    let dir = TempRepo::new();
    git(
        &dir.0,
        &[
            "clone",
            "--quiet",
            "--no-local",
            "--no-checkout",
            src.to_str().unwrap(),
            ".",
        ],
        0,
    );
    git(&dir.0, &["checkout", "--quiet", "test-env-premerge"], 0);
    git(
        &dir.0,
        &["merge", "--no-edit", "origin/feature/complex-conflicts"],
        1,
    );
    // 即使勾选冲突文件，也不能通过普通提交流程隐式解决它。
    let before = git(&dir.0, &["ls-files", "--stage", "-z"], 0);
    let head = git(&dir.0, &["rev-parse", "HEAD"], 0);
    assert!(git::commit_selected(
        dir.0.to_str().unwrap(),
        &["conflict.txt".into()],
        "must reject"
    )
    .await
    .is_err());
    assert_eq!(git(&dir.0, &["ls-files", "--stage", "-z"], 0), before);
    assert_eq!(git(&dir.0, &["rev-parse", "HEAD"], 0), head);
    assert_only_a_resolved(&dir.0, "conflict.txt", "multi-conflict.txt").await;
}

#[tokio::test]
#[ignore = "需要本机 svn 和 svnadmin"]
async fn svn_text_resolution_marks_only_selected_path() {
    let dir = TempRepo::new();
    let root = &dir.0;
    fn run(cwd: &Path, exe: &str, args: &[&str]) -> String {
        let o = Command::new(exe)
            .current_dir(cwd)
            .args(args)
            .output()
            .unwrap();
        assert!(
            o.status.success(),
            "{exe} {args:?}: {}",
            String::from_utf8_lossy(&o.stderr)
        );
        String::from_utf8(o.stdout).unwrap()
    }
    run(root, "svnadmin", &["create", "server"]);
    let url = tauri::Url::from_directory_path(root.join("server")).unwrap();
    run(root, "svn", &["checkout", url.as_str(), "local"]);
    let local = root.join("local");
    let remote = root.join("remote");
    for f in ["a.txt", "b.txt"] {
        fs::write(local.join(f), "base\n").unwrap();
    }
    fs::write(local.join("-notes@v1.txt"), "literal").unwrap();
    let selected = ["a.txt".into(), "b.txt".into(), "-notes@v1.txt".into()];
    crate::repo_path::validate_write_files(local.to_str().unwrap(), &selected).unwrap();
    svn::add(local.to_str().unwrap(), &selected, "svn")
        .await
        .unwrap();
    let r = svn::commit(local.to_str().unwrap(), "base", &selected, "svn")
        .await
        .unwrap();
    assert!(r.ok && !r.has_conflict, "{}", r.output);
    run(root, "svn", &["checkout", url.as_str(), "remote"]);
    assert_eq!(fs::read(remote.join("-notes@v1.txt")).unwrap(), b"literal");
    for f in ["a.txt", "b.txt"] {
        fs::write(local.join(f), "local\n").unwrap();
        fs::write(remote.join(f), "remote\n").unwrap();
    }
    run(&remote, "svn", &["commit", "-m", "theirs"]);
    run(&local, "svn", &["update", "--accept", "postpone"]);
    let r = svn::commit(
        local.to_str().unwrap(),
        "must not commit unresolved text",
        &["a.txt".into()],
        "svn",
    )
    .await
    .unwrap();
    assert!(
        !r.ok,
        "unresolved SVN commit must not be reported as successful"
    );
    let preview = vcs::read_conflict_file(local.to_str().unwrap(), "a.txt").unwrap();
    let choices = preview
        .blocks
        .iter()
        .map(|b| BlockChoice {
            start_line: b.start_line,
            choice: "theirs".into(),
        })
        .collect::<Vec<_>>();
    let out = vcs::render_resolution(&preview.snapshot, &choices, true).unwrap();
    apply_text_result(
        local.to_str().unwrap(),
        "svn",
        "a.txt",
        "svn",
        preview.snapshot,
        out,
        true,
    )
    .await
    .unwrap();
    assert_eq!(fs::read(local.join("a.txt")).unwrap(), b"remote\n");
    assert!(!run(&local, "svn", &["status", "a.txt"]).starts_with('C'));
    assert!(run(&local, "svn", &["status", "b.txt"]).starts_with('C'));
}
