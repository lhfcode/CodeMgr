use super::*;
use std::{fs, io, path::PathBuf, process::Command};

#[test]
fn prefix_is_bounded_even_without_an_eof() {
    let mut input = io::repeat(b'x').take(10 * PREVIEW_BYTES as u64);
    let (text, truncated) = read_preview(&mut input).unwrap();
    assert!(truncated);
    assert_eq!(text.len(), PREVIEW_BYTES);
    assert_eq!(input.limit(), 9 * PREVIEW_BYTES as u64 - 1);
    let exact = vec![b'x'; PREVIEW_BYTES];
    assert!(!read_preview(exact.as_slice()).unwrap().1);
}

#[test]
fn strict_encoding_allows_only_an_incomplete_tail_at_the_limit() {
    let mut input = vec![b'x'; PREVIEW_BYTES - 1];
    input.extend("你".as_bytes());
    let (text, truncated) = read_preview(input.as_slice()).unwrap();
    assert!(truncated);
    assert_eq!(text.len(), PREVIEW_BYTES - 1);
    for bad in [&[0xff][..], &[0, b'a'], &[0xe4]] {
        assert!(read_preview(bad).is_err());
    }
    assert_eq!(read_preview(&[][..]).unwrap(), (String::new(), false));
}

struct Temp(PathBuf);
impl Temp {
    fn new() -> Self {
        let path = std::env::temp_dir().join(format!(
            "codemgr-diff-{}-{}-{:?}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos(),
            std::thread::current().id()
        ));
        fs::create_dir(&path).unwrap();
        Self(path)
    }
    fn cmd(&self, exe: &str, args: &[&str]) {
        let o = Command::new(exe)
            .current_dir(&self.0)
            .args(args)
            .output()
            .unwrap();
        assert!(
            o.status.success(),
            "{args:?}: {}",
            String::from_utf8_lossy(&o.stderr)
        );
    }
}
impl Drop for Temp {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

#[tokio::test]
async fn untracked_io_failures_and_binary_are_not_empty_previews() {
    let tmp = Temp::new();
    let root = tmp.0.to_str().unwrap();
    for file in ["missing", "../outside", "binary"] {
        fs::write(tmp.0.join("binary"), b"abc\0").unwrap();
        assert!(git::diff(root, file, true).await.is_err());
        assert!(svn::diff(root, file, true, "unused").await.is_err());
    }
    fs::write(tmp.0.join("empty"), b"").unwrap();
    assert_eq!(
        git::diff(root, "empty", true)
            .await
            .unwrap()
            .full_content
            .as_deref(),
        Some("")
    );
}

#[tokio::test]
#[ignore = "requires git, svn and svnadmin on PATH"]
async fn tracked_git_and_svn_large_diffs_keep_the_notice() {
    let tmp = Temp::new();
    let root = tmp.0.to_str().unwrap();
    tmp.cmd("git", &["init", "-q"]);
    fs::write(tmp.0.join("first"), "staged text\n").unwrap();
    tmp.cmd("git", &["add", "--", "first"]);
    assert!(git::diff(root, "first", false)
        .await
        .unwrap()
        .text
        .contains("+staged text"));
    fs::write(tmp.0.join("first"), "working text\n").unwrap();
    assert!(git::diff(root, "first", false)
        .await
        .unwrap()
        .text
        .contains("+working text"));
    tmp.cmd(
        "git",
        &[
            "-c",
            "user.name=T",
            "-c",
            "user.email=t@example.invalid",
            "-c",
            "commit.gpgsign=false",
            "commit",
            "-qm",
            "base",
        ],
    );
    fs::write(tmp.0.join("f@x"), "a\n".repeat(PREVIEW_BYTES)).unwrap();
    tmp.cmd("git", &["add", "--", "f@x"]);
    let g = git::diff(root, "f@x", false).await.unwrap();
    assert!(g.truncated && g.text.len() <= PREVIEW_BYTES && g.text.contains("+a\n"));

    tmp.cmd("svnadmin", &["create", "repo"]);
    let url = tauri::Url::from_directory_path(tmp.0.join("repo")).unwrap();
    tmp.cmd("svn", &["checkout", url.as_str(), "wc"]);
    fs::copy(tmp.0.join("f@x"), tmp.0.join("wc/f@x")).unwrap();
    tmp.cmd("svn", &["add", "wc/f@x@"]);
    let s = svn::diff(tmp.0.join("wc").to_str().unwrap(), "f@x", false, "svn")
        .await
        .unwrap();
    assert!(s.truncated && s.text.len() <= PREVIEW_BYTES && s.text.contains("+a"));
}
