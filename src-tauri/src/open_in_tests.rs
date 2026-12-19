use super::vscode_args;
use std::{fs, path::PathBuf};

struct Fixture(PathBuf);
impl Drop for Fixture {
    fn drop(&mut self) { let _ = fs::remove_dir_all(&self.0); }
}

#[test]
fn vscode_literal_argv_file_location_and_directory() {
    let dir = Fixture(std::env::temp_dir().join(uuid::Uuid::new_v4().to_string()));
    let repo = dir.0.join("project space");
    fs::create_dir_all(&repo).unwrap();
    let root = repo.to_str().unwrap();
    let file = "-冲突 &[x] %TEMP% #1.txt";
    let path = repo.join(file);
    fs::write(&path, b"test").unwrap();
    assert_eq!(vscode_args(root, None, None).unwrap(), [root]);
    assert_eq!(vscode_args(root, Some(file), None).unwrap(), [path.to_str().unwrap()]);
    assert_eq!(vscode_args(root, Some(file), Some(7)).unwrap(), ["--goto".to_string(), format!("{}:7:1", path.display())]);
    assert!(vscode_args(root, None, Some(7)).is_err());
    assert!(vscode_args(root, Some(file), Some(0)).is_err());
    assert!(vscode_args(root, Some("missing"), None).unwrap_err().contains("不存在"));
    fs::create_dir(repo.join("folder")).unwrap();
    fs::write(dir.0.join("outside"), b"outside").unwrap();
    for bad in ["", "folder", "../outside", root, ".git/config", "bad\nname"] {
        assert!(vscode_args(root, Some(bad), None).is_err(), "{bad:?}");
    }
}
