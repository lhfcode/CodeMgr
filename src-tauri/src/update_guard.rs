use std::collections::BTreeSet;
use std::path::{Path, PathBuf};
use std::sync::Mutex;

// 只记录正在运行的更新。集合锁只用于插入/删除，不在 I/O 或 await 期间持有。
static ACTIVE: Mutex<BTreeSet<PathBuf>> = Mutex::new(BTreeSet::new());

#[must_use = "更新完成之前必须持有此凭据"]
#[derive(Debug)]
pub(super) struct UpdateGuard(PathBuf);

pub(super) fn try_acquire(path: &Path) -> Result<UpdateGuard, String> {
    let key = path
        .canonicalize()
        .map_err(|e| format!("无法确认仓库路径 {}：{e}", path.display()))?;
    let inserted = ACTIVE
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .insert(key.clone());
    if !inserted {
        return Err(format!("该仓库正在更新，请稍后重试：{}", path.display()));
    }
    Ok(UpdateGuard(key))
}

impl Drop for UpdateGuard {
    fn drop(&mut self) {
        ACTIVE
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .remove(&self.0);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use tokio::sync::oneshot;

    #[tokio::test]
    async fn rejects_alias_before_release_but_allows_another_repository() {
        let root = Path::new(env!("CARGO_MANIFEST_DIR"));
        let other = root.join("src");
        let (started, entered) = oneshot::channel();
        let (release, finish) = oneshot::channel();
        let first = tokio::spawn(async move {
            let _permit = try_acquire(root)?;
            started.send(()).unwrap();
            finish.await.unwrap();
            Err::<(), String>("模拟更新失败".into())
        });
        entered.await.unwrap();
        let alias = other.join("..");
        assert!(try_acquire(&alias).unwrap_err().contains("正在更新"));
        let _other = try_acquire(&other).unwrap();
        release.send(()).unwrap();
        assert_eq!(first.await.unwrap().unwrap_err(), "模拟更新失败");
        let _retry = try_acquire(&alias).unwrap();
    }

    #[tokio::test]
    async fn cancellation_removes_active_entry() {
        let repo = Path::new(env!("CARGO_MANIFEST_DIR")).join("src/vcs");
        let key = repo.canonicalize().unwrap();
        let (started, entered) = oneshot::channel();
        let task = tokio::spawn(async move {
            let _permit = try_acquire(&repo).unwrap();
            started.send(()).unwrap();
            std::future::pending::<()>().await;
        });
        entered.await.unwrap();
        task.abort();
        assert!(task.await.unwrap_err().is_cancelled());
        assert!(!ACTIVE.lock().unwrap().contains(&key));
        let _retry = try_acquire(&key).unwrap();
    }
}
