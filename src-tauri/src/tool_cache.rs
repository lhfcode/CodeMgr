use std::sync::{Arc, Mutex};
use tokio::sync::OnceCell;

/// Each generation shares one async initialization, including a cached miss.
/// Replacing the cell never waits for I/O; an old probe cannot fill the new cell.
#[derive(Default)]
pub(super) struct ToolCache(Mutex<Arc<OnceCell<Option<String>>>>);

impl ToolCache {
    pub(super) fn invalidate(&self) {
        *self.0.lock().unwrap() = Arc::default();
    }

    pub(super) async fn resolve(
        &self,
        configured: Option<String>,
        probe: impl FnOnce() -> Option<String> + Send + 'static,
    ) -> Result<Option<String>, String> {
        if let Some(path) = configured.filter(|path| !path.is_empty()) {
            return Ok(Some(path));
        }
        let generation = self.0.lock().unwrap().clone();
        generation
            .get_or_try_init(|| async {
                tokio::task::spawn_blocking(probe)
                    .await
                    .map_err(|e| format!("工具探测任务失败：{e}"))
            })
            .await
            .cloned()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicUsize, Ordering::SeqCst};

    async fn wave(cache: &Arc<ToolCache>, count: &Arc<AtomicUsize>, found: Option<&'static str>) {
        let gate = Arc::new(tokio::sync::Barrier::new(16));
        let mut tasks = Vec::new();
        for _ in 0..16 {
            let (cache, count, gate) = (cache.clone(), count.clone(), gate.clone());
            tasks.push(tokio::spawn(async move {
                gate.wait().await;
                let runtime_thread = std::thread::current().id();
                cache
                    .resolve(None, move || {
                        assert_ne!(runtime_thread, std::thread::current().id());
                        count.fetch_add(1, SeqCst);
                        found.map(String::from)
                    })
                    .await
                    .unwrap()
            }));
        }
        for task in tasks {
            assert_eq!(task.await.unwrap().as_deref(), found);
        }
    }

    #[tokio::test]
    async fn concurrent_hits_misses_and_explicit_overrides() {
        let cache = Arc::new(ToolCache::default());
        let count = Arc::new(AtomicUsize::new(0));
        for (index, found) in [None, Some("found-svn"), None].into_iter().enumerate() {
            cache.invalidate();
            for warm in [false, true] {
                if warm {
                    wave(&cache, &count, found).await;
                }
                let explicit = cache
                    .resolve(Some("custom-svn".into()), || panic!("explicit path probed"))
                    .await;
                assert_eq!(explicit.unwrap().as_deref(), Some("custom-svn"));
            }
            wave(&cache, &count, found).await;
            assert_eq!(count.load(SeqCst), index + 1);
        }
    }

    #[tokio::test]
    async fn old_probe_cannot_repopulate_after_refresh() {
        let cache = Arc::new(ToolCache::default());
        let old = cache.clone();
        let (started, wait_start) = tokio::sync::oneshot::channel();
        let (release, wait_release) = std::sync::mpsc::channel();
        let task = tokio::spawn(async move {
            old.resolve(None, move || {
                started.send(()).unwrap();
                wait_release
                    .recv_timeout(std::time::Duration::from_secs(5))
                    .unwrap();
                None
            })
            .await
            .unwrap()
        });
        wait_start.await.unwrap();
        cache.invalidate();
        assert_eq!(
            cache
                .resolve(None, || Some("new".into()))
                .await
                .unwrap()
                .as_deref(),
            Some("new")
        );
        release.send(()).unwrap();
        assert_eq!(task.await.unwrap(), None);
        assert_eq!(
            cache
                .resolve(None, || panic!("stale probe displaced new one"))
                .await
                .unwrap()
                .as_deref(),
            Some("new")
        );
    }
}
