use super::*;
use std::sync::Barrier;
use std::thread;

struct TempDir(PathBuf);

impl TempDir {
    fn new() -> Self {
        static NEXT: AtomicU64 = AtomicU64::new(0);
        loop {
            let id = NEXT.fetch_add(1, Ordering::Relaxed);
            let dir = std::env::temp_dir()
                .join(format!("codemgr-store-test-{}-{id}", std::process::id()));
            match fs::create_dir(&dir) {
                Ok(()) => return Self(dir),
                Err(e) if e.kind() == io::ErrorKind::AlreadyExists => continue,
                Err(e) => panic!("create test directory: {e}"),
            }
        }
    }
}

impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

#[test]
fn project_index_updates_only_on_success_and_fails_closed_on_failed_reload() {
    let dir = TempDir::new();
    let store = Store::new(dir.0.clone());
    let project = |name: &str| Project { path: name.into(), name: name.into(), vcs:"git".into(), alias:String::new(), group:String::new(), color:String::new(), auto_update:false };
    store.save_projects(&[project("A")]).unwrap();
    // Disk edits take effect on reload. The hot path must not reread even a broken file.
    fs::write(store.projects_file(), b"broken").unwrap();
    for _ in 0..50 { assert_eq!(store.registered_vcs("A").unwrap(), "git"); }
    assert!(store.save_projects(&[project("B")]).is_err());
    assert!(store.registered_vcs("B").is_err());
    assert!(store.load_projects().is_err());
    assert!(store.registered_vcs("A").is_err());
    fs::write(store.projects_file(),serde_json::to_vec(&[project("B")]).unwrap()).unwrap();
    store.load_projects().unwrap();
    assert_eq!(store.registered_vcs("B").unwrap(),"git");
    store.save_projects(&[]).unwrap();
    assert!(store.registered_vcs("B").is_err());
}

#[test]
fn startup_detects_unusable_directory_and_leaves_no_probe() {
    let dir = TempDir::new();
    let location = dir.0.join("data");
    fs::write(&location, b"not a directory").unwrap();
    let store = Store::new(location.clone());
    let error = store.check_data_dir().unwrap_err();
    assert!(error.contains(location.to_str().unwrap()));
    assert_eq!(fs::read(&location).unwrap(), b"not a directory");
    fs::remove_file(&location).unwrap();
    store.check_data_dir().unwrap();
    assert_eq!(fs::read_dir(&location).unwrap().count(), 0);
}

#[test]
fn missing_returns_defaults_without_creating_files() {
    let dir = TempDir::new();
    let store = Store::new(dir.0.join("new"));
    assert!(store.load_projects().unwrap().is_empty());
    assert_eq!(
        serde_json::to_value(store.load_settings().unwrap()).unwrap(),
        serde_json::to_value(Settings::default()).unwrap()
    );
    assert!(!store.dir.exists());
    store.save_settings(&Settings::default()).unwrap();
    store.save_projects(&[]).unwrap();
    assert!(store.settings_file().is_file() && store.projects_file().is_file());
}

#[test]
fn valid_legacy_files_load_and_can_be_replaced() {
    let dir = TempDir::new();
    let store = Store::new(dir.0.clone());
    fs::write(
        store.projects_file(),
        br#"[{"name":"original","path":"example","vcs":"git"}]"#,
    )
    .unwrap();
    fs::write(
        store.settings_file(),
        br#"{"scan_depth":7,"auto_refresh_secs":13}"#,
    )
    .unwrap();
    let mut projects = store.load_projects().unwrap();
    let mut settings = store.load_settings().unwrap();
    assert_eq!(projects[0].name, "original");
    assert!(projects[0].group.is_empty());
    assert_eq!(settings.scan_depth, 7);
    assert!(settings.auto_check_update);
    projects[0].name = "changed".into();
    settings.scan_depth = 9;
    store.save_projects(&projects).unwrap();
    store.save_settings(&settings).unwrap();
    assert_eq!(store.load_projects().unwrap()[0].name, "changed");
    assert_eq!(store.load_settings().unwrap().scan_depth, 9);
}

#[test]
fn damaged_bytes_and_wrong_json_shapes_survive_rejected_saves() {
    let dir = TempDir::new();
    let store = Store::new(dir.0.clone());
    store.save_projects(&[]).unwrap();
    store.save_settings(&Settings::default()).unwrap();
    let projects = store.load_projects().unwrap();
    let settings = store.load_settings().unwrap();
    for (filename, invalid) in [
        ("projects.json", &b" [ { "[..]),
        ("projects.json", br#"[{"name":"missing fields"}]"#),
        ("projects.json", br#"[["n","p","git","","","",false]]"#),
        ("projects.json", b"{}"),
        ("settings.json", &b"\xff\xfe"[..]),
        (
            "settings.json",
            br#"{"scan_depth":"wrong","auto_refresh_secs":1}"#,
        ),
        ("settings.json", b"[null,null,1,2,true,3]"),
        ("settings.json", b"{}"),
    ] {
        let path = dir.0.join(filename);
        fs::write(&path, invalid).unwrap();
        let (read, save) = if filename == "projects.json" {
            (
                store.load_projects().unwrap_err(),
                store.save_projects(&projects).unwrap_err(),
            )
        } else {
            (
                store.load_settings().unwrap_err(),
                store.save_settings(&settings).unwrap_err(),
            )
        };
        assert!(read.contains("损坏") && read.contains(filename), "{read}");
        assert!(save.contains("拒绝覆盖") && save.contains(&read), "{save}");
        assert_eq!(fs::read(&path).unwrap(), invalid);
        assert_eq!(fs::read_dir(&dir.0).unwrap().count(), 2);
    }
}

#[test]
fn directory_in_place_of_file_is_unreadable_not_missing_or_corrupt() {
    let dir = TempDir::new();
    let store = Store::new(dir.0.clone());
    for path in [store.settings_file(), store.projects_file()] {
        fs::create_dir(path).unwrap();
    }
    for err in [
        store.load_settings().unwrap_err(),
        store.load_projects().unwrap_err(),
        store.save_settings(&Settings::default()).unwrap_err(),
        store.save_projects(&[]).unwrap_err(),
    ] {
        assert!(err.contains("无法读取") && !err.contains("损坏"), "{err}");
    }
    assert!(store.settings_file().is_dir() && store.projects_file().is_dir());
    assert_eq!(fs::read_dir(&dir.0).unwrap().count(), 2);
}

#[test]
fn concurrent_store_instances_publish_only_complete_documents() {
    let dir = TempDir::new();
    let store = Store::new(dir.0.clone());
    let settings = |id| Settings {
        scan_depth: id,
        vscode_path: Some(format!("{id}:{}", "a".repeat(8192))),
        ..Settings::default()
    };
    store.save_settings(&settings(0)).unwrap();
    let start = Barrier::new(5);
    thread::scope(|scope| {
        for id in 1..=4 {
            let store = Store::new(dir.0.clone());
            let start = &start;
            scope.spawn(move || {
                start.wait();
                for _ in 0..8 {
                    store.save_settings(&settings(id)).unwrap();
                }
            });
        }
        start.wait();
        for _ in 0..100 {
            let observed = store.load_settings().unwrap();
            assert_eq!(
                observed.vscode_path,
                settings(observed.scan_depth).vscode_path
            );
        }
    });
    assert!((1..=4).contains(&store.load_settings().unwrap().scan_depth));
    assert_eq!(fs::read_dir(&dir.0).unwrap().count(), 1);
}
