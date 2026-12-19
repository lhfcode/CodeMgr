//! Persistent pull timestamps and newest-first update history.
use crate::models::UpdateLogEntry;
use crate::store::{read_json, write_json};
use serde::{de::DeserializeOwned, Serialize};
use serde_json::Value;
use std::collections::BTreeMap;
use std::fs::{self, OpenOptions};
use std::path::Path;
use std::sync::RwLock;

const TIMES: &str = "last-update.json";
const LOG: &str = "auto-update-log.json";
const MAX_LOG: usize = 100;
static RECORDS: RwLock<()> = RwLock::new(());

type Times = BTreeMap<String, i64>;

fn log_shape(json: &Value) -> bool {
    json.as_array()
        .is_some_and(|v| v.iter().all(Value::is_object))
}

fn read<T: DeserializeOwned + Default>(
    file: &Path,
    shape: fn(&Value) -> bool,
) -> Result<T, String> {
    let _guard = RECORDS
        .read()
        .map_err(|_| format!("记录锁不可用：{}", file.display()))?;
    read_json(file, shape)
}

fn modify<T: DeserializeOwned + Default + Serialize>(
    dir: &Path,
    name: &str,
    shape: fn(&Value) -> bool,
    edit: impl FnOnce(&mut T),
) -> Result<(), String> {
    let file = dir.join(name);
    let _guard = RECORDS
        .write()
        .map_err(|_| format!("记录锁不可用：{}", file.display()))?;
    let save_error = |e| format!("无法保存记录 {}：{e}", file.display());
    fs::create_dir_all(dir).map_err(save_error)?;
    // Different app instances must lock a stable inode, not the replaced JSON file.
    // Keep the sidecar in place; closing the handle releases its OS lock, even on exit.
    let sidecar = dir.join("update-records.lock");
    let lock_error = |e: &dyn std::fmt::Display| {
        format!(
            "无法锁定 {} 以保存 {}：{e}",
            sidecar.display(),
            file.display()
        )
    };
    let lock = OpenOptions::new()
        .read(true)
        .write(true)
        .create(true)
        .truncate(false)
        .open(&sidecar)
        .map_err(|e| lock_error(&e))?;
    let start = std::time::Instant::now();
    loop {
        match lock.try_lock() {
            Ok(()) => break,
            Err(fs::TryLockError::WouldBlock)
                if start.elapsed() < std::time::Duration::from_millis(500) =>
            {
                std::thread::sleep(std::time::Duration::from_millis(10));
            }
            Err(e) => return Err(lock_error(&e)),
        }
    }
    let mut value = read_json::<T>(&file, shape)?;
    edit(&mut value);
    write_json(&file, &value, || {
        // On Unix, rename can replace a read-only file if its parent is writable.
        // Respect an explicitly read-only original instead of silently bypassing it.
        match fs::symlink_metadata(&file) {
            Ok(m) if m.permissions().readonly() => {
                return Err(format!("记录只读：{}", file.display()))
            }
            Err(e) if e.kind() != std::io::ErrorKind::NotFound => return Err(save_error(e)),
            _ => {}
        }
        read_json::<T>(&file, shape).map(drop)
    })
}

pub fn read_time(dir: &Path, path: &str) -> Result<Option<i64>, String> {
    Ok(read::<Times>(&dir.join(TIMES), Value::is_object)?
        .get(path)
        .copied())
}

pub fn record_time(dir: &Path, path: &str, ms: i64) -> Result<(), String> {
    modify(dir, TIMES, Value::is_object, |map: &mut Times| {
        map.insert(path.into(), ms);
    })
}

pub fn read_log(dir: &Path) -> Result<Vec<UpdateLogEntry>, String> {
    read(&dir.join(LOG), log_shape)
}

pub fn append_log(dir: &Path, entry: UpdateLogEntry) -> Result<(), String> {
    modify(dir, LOG, log_shape, |log: &mut Vec<_>| {
        log.insert(0, entry);
        log.truncate(MAX_LOG);
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::PathBuf;
    struct Temp(PathBuf);
    impl Temp {
        fn new() -> Self {
            let dir = std::env::temp_dir()
                .join(format!("codemgr-update-records-{}", uuid::Uuid::new_v4()));
            fs::create_dir(&dir).unwrap();
            Self(dir)
        }
    }
    impl Drop for Temp {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }
    fn entry(id: &str) -> UpdateLogEntry {
        UpdateLogEntry {
            time: id.into(),
            kind: "auto".into(),
            project: "p".into(),
            path: "repo".into(),
            ok: true,
            has_conflict: false,
            summary: id.into(),
        }
    }

    #[test]
    fn missing_defaults_and_legacy_order_survive_updates() {
        let temp = Temp::new();
        let dir = temp.0.join("new");
        assert_eq!(read_time(&dir, "a").unwrap(), None);
        assert!(read_log(&dir).unwrap().is_empty());
        assert!(!dir.exists());
        record_time(&dir, "a", 1).unwrap();
        fs::write(dir.join(TIMES), br#"{"a":1,"old":-2}"#).unwrap();
        record_time(&dir, "a", 9).unwrap();
        assert_eq!(read_time(&dir, "old").unwrap(), Some(-2));
        assert_eq!(read_time(&dir, "a").unwrap(), Some(9));
        let existing: Vec<_> = (0..100).map(|i| entry(&i.to_string())).collect();
        fs::write(dir.join(LOG), serde_json::to_vec(&existing).unwrap()).unwrap();
        append_log(&dir, entry("new")).unwrap();
        let summaries: Vec<_> = read_log(&dir)
            .unwrap()
            .into_iter()
            .map(|e| e.summary)
            .collect();
        let expected: Vec<_> = std::iter::once("new".to_owned())
            .chain((0..99).map(|i| i.to_string()))
            .collect();
        assert_eq!(summaries, expected);
    }

    #[test]
    fn invalid_data_is_reported_without_replacing_original() {
        let temp = Temp::new();
        for (name, data) in [
            (TIMES, "{broken"),
            (TIMES, r#"{"p":"bad"}"#),
            (LOG, "[broken"),
            (LOG, "{}"),
            (LOG, r#"[["1","auto","p","p",true,false,"s"]]"#),
        ] {
            let file = temp.0.join(name);
            fs::write(&file, data).unwrap();
            let (read, save) = if name == TIMES {
                (
                    read_time(&temp.0, "repo").unwrap_err(),
                    record_time(&temp.0, "repo", 9).unwrap_err(),
                )
            } else {
                (
                    read_log(&temp.0).unwrap_err(),
                    append_log(&temp.0, entry("n")).unwrap_err(),
                )
            };
            for e in [read, save] {
                assert!(e.contains(&*file.to_string_lossy()), "{e}");
            }
            assert_eq!(fs::read(&file).unwrap(), data.as_bytes());
        }
    }

    #[test]
    fn non_file_is_not_missing_and_readonly_original_survives() {
        let temp = Temp::new();
        let file = temp.0.join(LOG);
        fs::create_dir(&file).unwrap();
        assert!(read_log(&temp.0)
            .unwrap_err()
            .contains(&*file.to_string_lossy()));
        assert!(append_log(&temp.0, entry("x")).is_err());
        assert!(file.is_dir());
        fs::remove_dir(&file).unwrap();
        fs::write(&file, b"[ ]").unwrap();
        let permissions = fs::metadata(&file).unwrap().permissions();
        let mut ro = permissions.clone();
        ro.set_readonly(true);
        fs::set_permissions(&file, ro).unwrap();
        let result = append_log(&temp.0, entry("x"));
        fs::set_permissions(&file, permissions).unwrap();
        assert!(result.unwrap_err().contains(&*file.to_string_lossy()));
        assert_eq!(fs::read(file).unwrap(), b"[ ]");
        assert_eq!(fs::read_dir(&temp.0).unwrap().count(), 2); // original and sidecar only
    }

    #[test]
    fn busy_sidecar_rejects_write_but_not_read() {
        let temp = Temp::new();
        record_time(&temp.0, "repo", 1).unwrap();
        let sidecar = temp.0.join("update-records.lock");
        let lock = OpenOptions::new()
            .read(true)
            .write(true)
            .open(&sidecar)
            .unwrap();
        lock.try_lock().unwrap();
        let err = record_time(&temp.0, "repo", 2).unwrap_err();
        assert!(
            err.contains(&*sidecar.to_string_lossy()) && err.contains(TIMES),
            "{err}"
        );
        assert_eq!(read_time(&temp.0, "repo").unwrap(), Some(1));
        drop(lock);
        record_time(&temp.0, "repo", 2).unwrap();
    }

    #[test]
    fn concurrent_writers_do_not_drop_entries() {
        let temp = Temp::new();
        let start = std::sync::Barrier::new(8);
        std::thread::scope(|scope| {
            for i in 0..8 {
                let (dir, start) = (&temp.0, &start);
                scope.spawn(move || {
                    start.wait();
                    let key = i.to_string();
                    record_time(dir, &key, i).unwrap();
                    append_log(dir, entry(&key)).unwrap();
                });
            }
        });
        let mut keys: Vec<_> = read_log(&temp.0)
            .unwrap()
            .into_iter()
            .map(|e| e.summary)
            .collect();
        keys.sort();
        assert_eq!(keys, (0..8).map(|i| i.to_string()).collect::<Vec<_>>());
        for i in 0..8 {
            assert_eq!(read_time(&temp.0, &i.to_string()).unwrap(), Some(i));
        }
    }
}
