use super::*;
use notify::{RecursiveMode, Watcher};
use std::collections::{HashMap, HashSet};

pub(super) type Watchers = HashMap<String, notify::RecommendedWatcher>;
impl Host {
    pub(super) async fn schedule(&self, id: &Value) {
        if let Some(id) = id.as_str() {
            let _ = self.0.dirty.try_send(id.into());
        }
    }
    pub(super) async fn track(&self, p: &Value) {
        let (Some(id), Some(path)) = (p["id"].as_str(), p["path"].as_str()) else {
            return;
        };
        let path = Path::new(path);
        if path.canonicalize().ok().as_deref() != Some(path) {
            return;
        }
        let tx = self.0.dirty.clone();
        let key = id.to_string();
        if let Ok(mut watcher) =
            notify::recommended_watcher(move |event: notify::Result<notify::Event>| {
                if let Ok(e) = event
                    && (e.kind.is_access()
                        || (!e.paths.is_empty()
                            && e.paths.iter().all(|p| {
                                p.components().any(|s| {
                                    matches!(
                                        s.as_os_str().to_str(),
                                        Some("target" | "node_modules" | "dist" | ".cache")
                                    )
                                })
                            })))
                {
                    return;
                }
                let _ = tx.try_send(key.clone());
            })
            && watcher.watch(path, RecursiveMode::Recursive).is_ok()
        {
            self.0.watchers.lock().await.insert(id.to_owned(), watcher);
        }
        self.schedule(&p["id"]).await;
    }
}
pub(super) fn start(host: &Host, mut rx: tokio::sync::mpsc::Receiver<String>) {
    let weak = Arc::downgrade(&host.0);
    tokio::spawn(async move {
        if let Some(inner) = weak.upgrade() {
            let h = Host(inner);
            if let Ok(projects) = h.projects().await {
                for p in projects {
                    h.track(&p).await;
                }
            }
        }
        // 백업이나 대규모 코드 색인 때문에 모델 해제가 지연되지 않게 한다.
        let embedding = weak.clone();
        tokio::spawn(async move {
            while let Some(h) = embedding.upgrade() {
                let delay = h
                    .vectors
                    .call("idle", json!({}))
                    .await
                    .ok()
                    .and_then(|value| value.as_u64())
                    .unwrap_or(60_000);
                drop(h);
                tokio::time::sleep(Duration::from_millis(delay)).await;
            }
        });
        let maintenance = weak.clone();
        tokio::spawn(async move {
            loop {
                let Some(h) = maintenance.upgrade() else {
                    break;
                };
                if h.store
                    .call("expire_todo_leases", json!({}))
                    .await
                    .is_ok_and(|count| count.as_u64().is_some_and(|count| count > 0))
                {
                    h.changes.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
                }
                let _ = h.store.call("backup_if_due", json!({})).await;
                let _ = h.engine.call("idle", json!({})).await;
                drop(h);
                tokio::time::sleep(Duration::from_secs(60)).await;
            }
        });
        let mut interval = tokio::time::interval(Duration::from_secs(900));
        interval.tick().await;
        loop {
            let mut ids = HashSet::new();
            tokio::select! {
                id=rx.recv()=>{let Some(id)=id else{break};ids.insert(id);},
                _=interval.tick()=>{
                    let Some(h)=weak.upgrade() else{break};
                    if let Ok(projects)=Host(h).projects().await{
                        for p in projects{if let Some(id)=p["id"].as_str(){ids.insert(id.to_owned());}}
                    }
                }
            }
            tokio::time::sleep(Duration::from_millis(550)).await;
            while let Ok(id) = rx.try_recv() {
                ids.insert(id);
            }
            for id in ids {
                let Some(h) = weak.upgrade() else { return };
                if Host(h).index(&json!(id)).await.is_err() {
                    eprintln!("자동 색인 실패. 프로젝트 경로와 모델 상태를 확인해주세요.");
                }
            }
        }
    });
}
