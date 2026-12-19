use crate::models::{Project, Settings};
use serde::{de::DeserializeOwned, Serialize};
use serde_json::Value;
use std::collections::HashMap;
use std::fs::{self, File, OpenOptions};
use std::io::{self, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Mutex, RwLock};

// 同步所有 Store 实例，避免 Windows 文件替换期间读到瞬态错误。
static CONFIG_IO: std::sync::RwLock<()> = std::sync::RwLock::new(());

/// JSON 文件存储（项目清单与设置）
pub struct Store {
    dir: PathBuf,
    // 只序列化同一实例的重新加载/保存；热路径的资格检查不等待磁盘 I/O。
    publish_projects: Mutex<()>,
    registered: RwLock<ProjectIndex>,
}

#[derive(Default)]
struct ProjectIndex {
    exact: HashMap<String, String>,
    #[cfg(windows)]
    aliases: HashMap<String, Vec<String>>,
}

impl ProjectIndex {
    fn new(projects: &[Project]) -> Self {
        let mut index = Self::default();
        for p in projects {
            index
                .exact
                .entry(p.path.clone())
                .or_insert_with(|| p.vcs.clone());
            #[cfg(windows)]
            index
                .aliases
                .entry(windows_key(&p.path))
                .or_default()
                .push(p.path.clone());
        }
        index
    }
}

#[cfg(windows)]
fn windows_key(path: &str) -> String {
    path.replace('/', "\\").to_ascii_lowercase()
}

impl Store {
    pub fn new(dir: PathBuf) -> Self {
        Store {
            dir,
            publish_projects: Mutex::default(),
            registered: RwLock::default(),
        }
    }

    /// 启动时实际验证目录可写；仅操作本次创建的独占探针，不触碰已有配置。
    pub fn check_data_dir(&self) -> Result<(), String> {
        let failure = |e: io::Error| format!("数据目录无法写入 {}：{e}", self.dir.display());
        fs::create_dir_all(&self.dir).map_err(failure)?;
        let (probe, mut file) = new_temp(&self.dir.join(".codemgr-probe")).map_err(failure)?;
        let result = file.write_all(b"ok").and_then(|_| file.sync_all());
        drop(file);
        let cleanup = fs::remove_file(&probe);
        result.and(cleanup).map_err(failure)
    }

    fn projects_file(&self) -> PathBuf {
        self.dir.join("projects.json")
    }

    fn settings_file(&self) -> PathBuf {
        self.dir.join("settings.json")
    }

    pub fn load_projects(&self) -> Result<Vec<Project>, String> {
        let _publish = self
            .publish_projects
            .lock()
            .map_err(|_| "项目索引锁不可用")?;
        let _read = CONFIG_IO.read().map_err(|_| "配置锁不可用")?;
        let result = read_projects(&self.projects_file());
        let index = match &result {
            Ok(projects) => ProjectIndex::new(projects),
            Err(_) => ProjectIndex::default(), // 显式重载失败时停止授权，不使用旧清单。
        };
        *self.registered.write().map_err(|_| "项目索引不可用")? = index;
        result
    }

    pub fn save_projects(&self, projects: &[Project]) -> Result<(), String> {
        let _publish = self
            .publish_projects
            .lock()
            .map_err(|_| "项目索引锁不可用")?;
        write_json(&self.projects_file(), projects, || {
            read_projects(&self.projects_file()).map(drop)
        })?;
        *self.registered.write().map_err(|_| "项目索引不可用")? = ProjectIndex::new(projects);
        Ok(())
    }

    pub fn registered_vcs(&self, path: &str) -> Result<String, String> {
        let index = self.registered.read().map_err(|_| "项目索引不可用")?;
        if let Some(vcs) = index.exact.get(path) {
            return Ok(vcs.clone());
        }
        #[cfg(windows)]
        if let Some(paths) = index.aliases.get(&windows_key(path)) {
            // 仅非精确拼写需要实际目录比对，避免大小写敏感目录被误授权。
            let candidates: Vec<_> = paths
                .iter()
                .map(|p| (p.clone(), index.exact[p].clone()))
                .collect();
            drop(index);
            if let Ok(actual) = Path::new(path).canonicalize() {
                for (p, vcs) in candidates {
                    if Path::new(&p)
                        .canonicalize()
                        .is_ok_and(|target| target == actual)
                    {
                        return Ok(vcs);
                    }
                }
            }
        }
        Err(format!("路径不在项目列表中: {path}"))
    }

    pub fn load_settings(&self) -> Result<Settings, String> {
        let _read = CONFIG_IO.read().map_err(|_| "配置锁不可用")?;
        read_json(&self.settings_file(), Value::is_object)
    }

    pub fn save_settings(&self, settings: &Settings) -> Result<(), String> {
        write_json(&self.settings_file(), settings, || {
            read_json::<Settings>(&self.settings_file(), Value::is_object).map(drop)
        })
    }
}

fn read_projects(path: &Path) -> Result<Vec<Project>, String> {
    read_json(path, |v| {
        v.as_array()
            .is_some_and(|items| items.iter().all(Value::is_object))
    })
}

pub(crate) fn read_json<T: DeserializeOwned + Default>(
    path: &Path,
    shape: impl FnOnce(&Value) -> bool,
) -> Result<T, String> {
    let unreadable = |e: io::Error| format!("无法读取配置 {}：{e}", path.display());
    match fs::symlink_metadata(path) {
        Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(T::default()),
        Err(e) => return Err(unreadable(e)),
        // 不跟随符号链接：尤其不能把悬空链接误认为首次启动的缺失配置。
        Ok(m) if !m.is_file() => {
            return Err(format!("无法读取配置 {}：不是普通文件", path.display()))
        }
        Ok(_) => {}
    }
    let bytes = fs::read(path).map_err(unreadable)?;
    let invalid = |e: serde_json::Error| format!("配置损坏 {}：{e}", path.display());
    let json: Value = serde_json::from_slice(&bytes).map_err(invalid)?;
    // serde 的结构体也接受位置数组；磁盘上的设置/项目条目必须是命名字段对象。
    if !shape(&json) {
        return Err(format!("配置损坏 {}：JSON 结构不正确", path.display()));
    }
    serde_json::from_value(json).map_err(invalid)
}

fn new_temp(path: &Path) -> io::Result<(PathBuf, File)> {
    static NEXT: AtomicU64 = AtomicU64::new(0);
    loop {
        let id = NEXT.fetch_add(1, Ordering::Relaxed);
        let tmp = path.with_extension(format!("json.tmp.{}.{id}", std::process::id()));
        match OpenOptions::new().write(true).create_new(true).open(&tmp) {
            Ok(file) => return Ok((tmp, file)),
            Err(e) if e.kind() == io::ErrorKind::AlreadyExists => continue,
            Err(e) => return Err(e),
        }
    }
}

pub(crate) fn write_json<T: Serialize + ?Sized>(
    path: &Path,
    value: &T,
    validate_current: impl FnOnce() -> Result<(), String>,
) -> Result<(), String> {
    let _write = CONFIG_IO.write().map_err(|_| "配置锁不可用")?;
    let write_error = |e: io::Error| format!("无法保存配置 {}：{e}", path.display());
    fs::create_dir_all(path.parent().expect("configuration path has a parent"))
        .map_err(write_error)?;
    let bytes = serde_json::to_vec_pretty(value)
        .map_err(|e| format!("无法序列化配置 {}：{e}", path.display()))?;
    // 每次保存独占同目录的临时文件；并发写入不会穿插，最后一次成功替换生效。
    let (tmp, mut file) = new_temp(path).map_err(write_error)?;
    let result = (|| {
        let written = file.write_all(&bytes).and_then(|()| file.sync_all());
        drop(file);
        written.map_err(write_error)?;
        validate_current().map_err(|e| format!("拒绝覆盖：{e}"))?;
        fs::rename(&tmp, path).map_err(write_error)
    })();
    if result.is_err() {
        let _ = fs::remove_file(&tmp);
    }
    result
}

#[cfg(test)]
#[path = "store_tests.rs"]
mod tests;
