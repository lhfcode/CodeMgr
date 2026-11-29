use crate::models::{Project, Settings};
use serde::Deserialize;
use serde_json::Value;
use std::fs;
use std::path::PathBuf;

/// JSON 文件存储（项目清单与设置）
pub struct Store {
    dir: PathBuf,
}

impl Store {
    pub fn new(dir: PathBuf) -> Self {
        Store { dir }
    }

    fn projects_file(&self) -> PathBuf {
        self.dir.join("projects.json")
    }

    fn settings_file(&self) -> PathBuf {
        self.dir.join("settings.json")
    }

    pub fn load_projects(&self) -> Vec<Project> {
        read_json(&self.projects_file())
            .and_then(|v: Value| serde_json::from_value(v).ok())
            .unwrap_or_default()
    }

    pub fn save_projects(&self, projects: &[Project]) -> Result<(), String> {
        write_json(&self.projects_file(), projects)
    }

    pub fn load_settings(&self) -> Settings {
        read_json(&self.settings_file())
            .and_then(|v: Value| serde_json::from_value(v).ok())
            .unwrap_or_default()
    }

    pub fn save_settings(&self, settings: &Settings) -> Result<(), String> {
        write_json(&self.settings_file(), settings)
    }
}

fn read_json<T: for<'de> Deserialize<'de>>(path: &std::path::Path) -> Option<T> {
    let text = fs::read_to_string(path).ok()?;
    serde_json::from_str(&text).ok()
}

fn write_json<T: serde::Serialize + ?Sized>(path: &std::path::Path, value: &T) -> Result<(), String> {
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent).map_err(|e| e.to_string())?;
    }
    let text = serde_json::to_string_pretty(value).map_err(|e| e.to_string())?;
    // 原子写：先写临时文件再 rename，避免进程崩溃损坏数据文件
    let tmp = path.with_extension(format!("json.tmp.{}", std::process::id()));
    fs::write(&tmp, text).map_err(|e| e.to_string())?;
    fs::rename(&tmp, path).map_err(|e| e.to_string())
}
