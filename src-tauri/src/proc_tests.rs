use super::*;
use std::{env, fs, io::Write, path::PathBuf, process::Stdio, time::Instant};

const ROLE: &str = "CODEMGR_PROC_FIXTURE_ROLE";
const FIXTURE: &str = "proc::tests::process_fixture";

// Only the fresh test directory contains this marker. Never run Git, SVN or user scripts.
struct Temp(PathBuf);
impl Temp {
    fn new() -> Self {
        use std::sync::atomic::{AtomicU64, Ordering};
        static NEXT: AtomicU64 = AtomicU64::new(0);
        let path = loop {
            let id = NEXT.fetch_add(1, Ordering::Relaxed);
            let path = env::temp_dir().join(format!("codemgr-proc-{}-{id}", std::process::id()));
            match fs::create_dir(&path) {
                Ok(()) => break path,
                Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => continue,
                Err(e) => panic!("cannot create fixture: {e}"),
            }
        };
        fs::write(path.join("proc-fixture"), b"fixture").unwrap();
        Self(path)
    }
}
impl Drop for Temp {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

fn fixture(role: &str) -> std::process::Command {
    let mut cmd = std::process::Command::new(env::current_exe().unwrap());
    cmd.args(["--exact", FIXTURE, "--ignored", "--nocapture"])
        .env(ROLE, role);
    cmd
}

#[test]
#[ignore = "controlled subprocess for runner tests"]
fn process_fixture() {
    assert_eq!(fs::read("proc-fixture").unwrap(), b"fixture");
    let role = env::var(ROLE).unwrap();
    match role.as_str() {
        "success" | "failure" => {
            println!("fixture stdout");
            eprintln!("fixture stderr");
            std::process::exit(if role == "success" { 0 } else { 7 });
        }
        "large-output" => {
            let block = [b'x'; 8192];
            for _ in 0..128 {
                std::io::stdout().write_all(&block).unwrap();
                std::io::stderr().write_all(&block).unwrap();
            }
            std::process::exit(7);
        }
        "parent" | "exits" => {
            let mut cmd = fixture("descendant");
            // Windows must also track a descendant with no inherited pipes, after the root exits.
            if role == "exits" {
                cmd.stdout(Stdio::null()).stderr(Stdio::null());
            }
            let _child = cmd.spawn().unwrap();
            if role == "exits" {
                return;
            }
        }
        "descendant" => (),
        _ => panic!("unknown role"),
    }
    let mut file = fs::File::create(role).unwrap();
    // Self-limit even if the implementation under test is broken.
    for _ in 0..300 {
        file.write_all(b".").unwrap();
        std::thread::sleep(Duration::from_millis(40));
    }
}

#[test]
fn decode_prefers_utf8_and_falls_back_to_gbk() {
    assert_eq!(decode("状态: 中文\r\n".as_bytes()), "状态: 中文\r\n");
    // Explicit GBK bytes for 中文: neither ASCII nor a valid UTF-8 sequence.
    assert_eq!(decode(b"status: \xd6\xd0\xce\xc4\r\n"), "status: 中文\r\n");
}

#[tokio::test]
async fn captures_success_and_failure() {
    let dir = Temp::new();
    for (role, code) in [("success", 0), ("failure", 7)] {
        let mut cmd = fixture(role);
        cmd.current_dir(&dir.0);
        let out = run_output(cmd.into(), 10).await.unwrap();
        assert_eq!(out.status.code(), Some(code));
        assert!(decode(&out.stdout).contains("fixture stdout"));
        assert!(decode(&out.stderr).contains("fixture stderr"));
    }
}

#[tokio::test]
async fn bounded_preview_drains_both_streams_and_keeps_exit_code() {
    let dir = Temp::new();
    let mut cmd = fixture("large-output");
    cmd.current_dir(&dir.0);
    let (out, stdout_cut, stderr_cut) = capture(cmd.into(), 10, Some(2048)).await.unwrap();
    assert_eq!(out.status.code(), Some(7));
    assert!(stdout_cut && stderr_cut);
    assert_eq!((out.stdout.len(), out.stderr.len()), (2048, 2048));
    assert_eq!(decode_preview(&"前缀".as_bytes()[..4], true), "前");
}

async fn assert_timeout(role: &str, writers: &[&str]) {
    let dir = Temp::new();
    let mut cmd = fixture(role);
    cmd.current_dir(&dir.0);
    let start = Instant::now();
    let err = run_output(cmd.into(), 3).await.unwrap_err();
    assert!(
        err.starts_with("命令执行超时") && !err.contains("终止进程树失败"),
        "{err}"
    );
    assert!(start.elapsed() < Duration::from_secs(10));
    let snapshot = || {
        writers
            .iter()
            .map(|w| fs::metadata(dir.0.join(w)).unwrap().len())
            .collect::<Vec<_>>()
    };
    let lengths = snapshot();
    assert!(
        lengths.iter().all(|&n| n > 0),
        "writers must actually start"
    );
    tokio::time::sleep(Duration::from_millis(350)).await;
    assert_eq!(lengths, snapshot(), "writers survived timeout");
}

#[tokio::test]
async fn timeout_stops_parent_and_descendant() {
    assert_timeout("parent", &["parent", "descendant"]).await;
}

#[tokio::test]
async fn dropping_runner_stops_tree() {
    let dir = Temp::new();
    let mut cmd = fixture("parent");
    cmd.current_dir(&dir.0);
    let task = tokio::spawn(run_output(cmd.into(), 30));
    let lengths = || {
        ["parent", "descendant"]
            .map(|name| fs::metadata(dir.0.join(name)).map(|m| m.len()).unwrap_or(0))
    };
    timeout(Duration::from_secs(5), async {
        while lengths().contains(&0) {
            tokio::time::sleep(Duration::from_millis(25)).await;
        }
    })
    .await
    .unwrap();
    task.abort();
    assert!(task.await.unwrap_err().is_cancelled());
    tokio::time::sleep(Duration::from_millis(150)).await;
    let stopped = lengths();
    tokio::time::sleep(Duration::from_millis(350)).await;
    assert_eq!(stopped, lengths());
}

#[cfg(windows)]
#[tokio::test]
async fn timeout_tracks_descendant_after_root_exit() {
    assert_timeout("exits", &["descendant"]).await;
}
