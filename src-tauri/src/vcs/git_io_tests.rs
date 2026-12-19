use super::{conflict_changes, inspect_conflict};
use std::{fs, path::PathBuf};

struct Fixture(PathBuf);
impl Fixture {
    fn new() -> Self {
        let path = std::env::temp_dir().join(format!("codemgr-git-io-{}", uuid::Uuid::new_v4()));
        fs::create_dir(&path).unwrap();
        Self(path)
    }
}
impl Drop for Fixture {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

#[test]
fn classify_snapshot_without_confusing_unknown_and_zero() {
    let tmp = Fixture::new();
    let path = tmp.0.join("work");
    assert_eq!(inspect_conflict(&path), ("text", None)); // no readable snapshot
    assert_eq!(inspect_conflict(&tmp.0), ("text", None)); // not a regular file
    fs::write(&path, "plain text").unwrap();
    assert_eq!(inspect_conflict(&path), ("text", Some(0)));
    let complete = "\u{feff}<<<<<<<< ours\r\n一\r\n|||||||| base\r\n二\r\n========\r\n三\r\n>>>>>>>> theirs\r\n";
    fs::write(&path, complete).unwrap();
    assert_eq!(inspect_conflict(&path), ("text", Some(1)));
    fs::write(&path, format!("{complete}<<<<<<< left open\n")).unwrap();
    assert_eq!(inspect_conflict(&path), ("text", None));
}

// Permission bits are unreliable under elevated CI accounts. A Windows share
// denial gives a deterministic, existing regular file that cannot be opened.
#[cfg(windows)]
#[test]
fn unreadable_regular_file_does_not_claim_zero_or_binary() {
    use std::os::windows::fs::OpenOptionsExt;
    let tmp = Fixture::new();
    let p = tmp.0.join("exclusive");
    fs::write(&p, b"ordinary").unwrap();
    let exclusive = fs::OpenOptions::new()
        .read(true)
        .share_mode(0)
        .open(&p)
        .unwrap();
    assert!(fs::File::open(&p).is_err());
    assert_eq!(inspect_conflict(&p), ("text", None));
    drop(exclusive);
    assert_eq!(inspect_conflict(&p), ("text", Some(0)));
}

#[test]
fn classify_binary_prefix_and_late_invalid_utf8() {
    let tmp = Fixture::new();
    let p = tmp.0.join("large");
    let mut bytes = vec![b'a'; 2 * 1024 * 1024];
    bytes[8000] = 0; // outside the prefix: valid UTF-8, like the previous heuristic
    fs::write(&p, &bytes).unwrap();
    assert_eq!(inspect_conflict(&p), ("text", Some(0)));
    bytes[7999] = 0;
    fs::write(&p, &bytes).unwrap();
    assert_eq!(inspect_conflict(&p), ("binary", None));
    bytes[7999] = b'a';
    *bytes.last_mut().unwrap() = 0xff;
    fs::write(&p, bytes).unwrap();
    assert_eq!(inspect_conflict(&p), ("binary", None));
}

#[test]
fn conflict_work_waits_for_blocking_worker_not_runtime() {
    let tmp = Fixture::new();
    fs::write(tmp.0.join("f"), "<<<<<<< a\nx\n=======\ny\n>>>>>>> b").unwrap();
    let rt = tokio::runtime::Builder::new_current_thread()
        .max_blocking_threads(1)
        .build()
        .unwrap();
    rt.block_on(async {
        // Occupy the only blocking worker; the runtime must still make progress.
        let (release, hold) = std::sync::mpsc::channel::<()>();
        let (entered, ready) = tokio::sync::oneshot::channel();
        let worker = tokio::task::spawn_blocking(move || {
            entered.send(()).unwrap();
            let _ = hold.recv();
        });
        ready.await.unwrap();
        let files = [("gone", "DD"), ("modify", "DU"), ("f", "UU")]
            .map(|(p, xy)| (p.to_owned(), xy.to_owned()))
            .to_vec();
        let scan = conflict_changes(tmp.0.clone(), files);
        tokio::pin!(scan);
        tokio::select! {
            biased;
            _ = &mut scan => panic!("scan ran inline on the runtime"),
            _ = std::future::ready(()) => (),
        }
        drop(release);
        worker.await.unwrap();
        let changes = scan.await.unwrap();
        let result: Vec<_> = changes
            .iter()
            .map(|c| (c.conflict_kind.as_str(), c.conflict_blocks))
            .collect();
        assert_eq!(
            result,
            [
                ("deleted", None),
                ("delete_modify", None),
                ("text", Some(1))
            ]
        );
    });
}
