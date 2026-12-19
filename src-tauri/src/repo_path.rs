//! Preflight for user-selected working-tree files (not a sandbox against concurrent external changes).
use std::{
    fs, io,
    path::{Component, Path, PathBuf},
};

fn root_dir(root: &str) -> Result<PathBuf, String> {
    let root = Path::new(root);
    if !root.is_absolute() {
        return Err("项目根必须是绝对路径".into());
    }
    let root = root
        .canonicalize()
        .map_err(|e| format!("无法确认项目根：{e}"))?;
    if !root.is_dir() {
        return Err("项目根不是目录".into());
    }
    Ok(root)
}

#[cfg(windows)]
fn invalid_windows_component(s: &str) -> bool {
    let stem = s
        .split('.')
        .next()
        .unwrap_or("")
        .trim_end()
        .to_ascii_uppercase();
    let device = matches!(
        stem.as_str(),
        "CON" | "PRN" | "AUX" | "NUL" | "CONIN$" | "CONOUT$"
    ) || ["LPT", "COM"].iter().any(|p| {
        stem.strip_prefix(p).is_some_and(|n| {
            matches!(
                n,
                "0" | "1" | "2" | "3" | "4" | "5" | "6" | "7" | "8" | "9" | "¹" | "²" | "³"
            )
        })
    });
    device || s.ends_with([' ', '.']) || s.contains([':', '*', '?', '"', '<', '>', '|'])
}

fn check(root: &Path, file: &str) -> Result<(), String> {
    let invalid = || format!("写操作只支持项目内的普通文件：{file:?}");
    if file.chars().any(char::is_control)
        || !Path::new(file)
            .components()
            .all(|c| matches!(c, Component::Normal(_)))
    {
        return Err(invalid());
    }
    let mut path = root.to_owned();
    let mut parts = file.split(std::path::is_separator).peekable();
    while let Some(name) = parts.next() {
        if matches!(name, "" | "." | "..")
            || name.eq_ignore_ascii_case(".git")
            || name.eq_ignore_ascii_case(".svn")
        {
            return Err(invalid());
        }
        #[cfg(windows)]
        if invalid_windows_component(name) {
            return Err(invalid());
        }
        path.push(name);
        match fs::symlink_metadata(&path) {
            Ok(m) => {
                if m.is_symlink()
                    || (parts.peek().is_some() && !m.is_dir())
                    || (parts.peek().is_none() && !m.is_file())
                {
                    return Err(invalid());
                }
                #[cfg(windows)]
                {
                    use std::os::windows::fs::MetadataExt;
                    if m.file_attributes() & 0x400 != 0 {
                        return Err(invalid());
                    } // FILE_ATTRIBUTE_REPARSE_POINT
                      // Reject alternate short names leading into administrative directories.
                    let actual = path.canonicalize().map_err(|_| invalid())?;
                    if !actual.starts_with(root)
                        || actual.file_name().is_some_and(|x| {
                            let s = x.to_string_lossy();
                            s.eq_ignore_ascii_case(".git") || s.eq_ignore_ascii_case(".svn")
                        })
                    {
                        return Err(invalid());
                    }
                }
            }
            Err(e) if e.kind() == io::ErrorKind::NotFound => (), // deleted file or not created yet
            Err(e) => return Err(format!("无法核验路径 {file:?}：{e}")),
        }
    }
    Ok(())
}

pub fn validate_write_file(root: &str, file: &str) -> Result<(), String> {
    check(&root_dir(root)?, file)
}
pub fn validate_write_files(root: &str, files: &[String]) -> Result<(), String> {
    if files.is_empty() {
        return Err("未选择文件".into());
    }
    let root = root_dir(root)?;
    for file in files {
        check(&root, file)?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    struct Tmp(PathBuf);
    impl Tmp {
        fn new() -> Self {
            let p = std::env::temp_dir().join(format!(
                "codemgr-path-{}-{}",
                std::process::id(),
                std::time::SystemTime::now()
                    .duration_since(std::time::UNIX_EPOCH)
                    .unwrap()
                    .as_nanos()
            ));
            fs::create_dir(&p).unwrap();
            Self(p)
        }
    }
    impl Drop for Tmp {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }
    #[test]
    fn selected_files_accept_normal_and_deleted_but_reject_non_file_targets() {
        let d = Tmp::new();
        let r = d.0.to_str().unwrap();
        fs::create_dir(d.0.join("docs")).unwrap();
        fs::write(d.0.join("docs/版本 1.txt"), "data").unwrap();
        validate_write_files(
            r,
            &[
                "docs/版本 1.txt".into(),
                "deleted/file".into(),
                "-a@b".into(),
            ],
        )
        .unwrap();
        for bad in [
            "",
            ".",
            "docs/../file",
            "docs/",
            "docs",
            ".git/config",
            "docs/.SvN/wc.db",
            "docs/版本 1.txt/child",
            "/absolute",
        ] {
            assert!(validate_write_file(r, bad).is_err(), "{bad}");
        }
        assert!(validate_write_files(r, &[]).is_err());
        #[cfg(windows)]
        for bad in [
            r"C:relative",
            r"docs\..\file",
            "aux.txt",
            "file:stream",
            ".git./config",
        ] {
            assert!(validate_write_file(r, bad).is_err(), "{bad}");
        }
    }
    #[test]
    fn redirected_directory_cannot_supply_missing_or_existing_target() {
        let a = Tmp::new();
        let b = Tmp::new();
        fs::write(b.0.join("existing"), "keep").unwrap();
        let link = a.0.join("redirect");
        #[cfg(windows)]
        {
            let output = std::process::Command::new("cmd.exe")
                .args(["/D", "/C", "mklink", "/J"])
                .arg(&link)
                .arg(&b.0)
                .output()
                .unwrap();
            assert!(
                output.status.success(),
                "{}",
                String::from_utf8_lossy(&output.stderr)
            );
        }
        #[cfg(unix)]
        std::os::unix::fs::symlink(&b.0, &link).unwrap();
        for f in ["redirect/existing", "redirect/missing"] {
            assert!(validate_write_file(a.0.to_str().unwrap(), f).is_err());
        }
        assert_eq!(fs::read(b.0.join("existing")).unwrap(), b"keep");
    }
}
