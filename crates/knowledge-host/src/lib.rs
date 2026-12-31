//! 데스크톱과 MCP가 공유하는 애플리케이션 서비스.
pub mod archive;
mod benchmark;
pub mod chat;
pub mod chat_tools;
mod commits;
mod github;
mod guides;
mod mcp;
mod menu_libraries;
mod menus;
mod oauth;
#[cfg(windows)]
mod protection;
mod retrieval;
mod search;
mod watch;
mod worker;

use anyhow::{Context, Result, bail, ensure};
use knowledge_embedding::{Performance, RUNTIME, Vectors};
use knowledge_engine::Engine;
use knowledge_store::Store;
use serde_json::{Value, json};
use std::{
    fs,
    path::{Path, PathBuf},
    sync::{
        Arc,
        atomic::{AtomicBool, AtomicU64, Ordering},
    },
    time::Duration,
};
use tokio::sync::{Mutex, RwLock};
use worker::Worker;

#[derive(Clone)]
pub struct Host(Arc<Inner>);
struct Inner {
    root: PathBuf,
    store: Worker,
    engine: Worker,
    vectors: Worker,
    bridge: PathBuf,
    http: AtomicBool,
    token: String,
    access: RwLock<Value>,
    indexing: Mutex<()>,
    jobs: RwLock<std::collections::HashMap<String, Value>>,
    settings: Mutex<()>,
    download: Mutex<()>,
    github_refresh: Mutex<()>,
    watchers: Mutex<watch::Watchers>,
    retrieval_monitor: Mutex<()>,
    dirty: tokio::sync::mpsc::Sender<String>,
    oauth: Mutex<oauth::OAuth>,
    /// 에이전트가 데이터를 바꾼 횟수. 화면은 값이 달라지면 다시 읽는다.
    changes: AtomicU64,
}

fn private_dir(path: &Path) -> Result<()> {
    fs::create_dir_all(path)?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        fs::set_permissions(path, fs::Permissions::from_mode(0o700))?;
    }
    Ok(())
}

pub fn data_dir() -> Result<PathBuf> {
    Ok(directories::BaseDirs::new()
        .context("사용자 데이터 경로 누락")?
        .data_local_dir()
        .join("Knowledge Local"))
}

fn secret(root: &Path) -> Result<String> {
    let path = root.join(if cfg!(windows) {
        "mcp.dpapi"
    } else {
        "mcp.key"
    });
    if path.is_file() {
        #[cfg(windows)]
        let key = String::from_utf8(protection::transform(&fs::read(path)?, false)?)?;
        #[cfg(unix)]
        let key = fs::read_to_string(path)?;
        ensure!(
            key.len() == 64 && key.bytes().all(|c| c.is_ascii_hexdigit()),
            "잘못된 MCP 인증 파일"
        );
        return Ok(key);
    }
    let key = format!(
        "{}{}",
        uuid::Uuid::new_v4().simple(),
        uuid::Uuid::new_v4().simple()
    );
    #[cfg(windows)]
    fs::write(&path, protection::transform(key.as_bytes(), true)?)?;
    #[cfg(unix)]
    fs::write(&path, &key)?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        fs::set_permissions(path, fs::Permissions::from_mode(0o600))?;
    }
    Ok(key)
}
impl Host {
    pub fn open(root: PathBuf, resources: PathBuf, bridge: PathBuf) -> Result<Self> {
        private_dir(&root)?;
        let mut store = Store::open(&root)?;
        let mut engine = Engine::open(&root)?;
        let mut vectors = Vectors::open(&root, resources.join(RUNTIME.0))?;
        vectors.attach_content_index(&Engine::database_path(&root))?;
        let settings = store.call("get_settings", json!({}))?;
        if vectors.invoke("configure", settings).is_err() {
            eprintln!("저장된 성능 설정이 유효하지 않아 균형 모드를 사용합니다.");
        }
        let (dirty, rx) = tokio::sync::mpsc::channel(256);
        let access = if root.join("access.json").is_file() {
            serde_json::from_slice(&fs::read(root.join("access.json"))?)?
        } else {
            json!({"project_id":null})
        };
        ensure!(
            access.is_object()
                && (access["project_id"].is_null() || access["project_id"].is_string()),
            "권한 파일 형식 오류"
        );
        // 이전 버전이 저장한 read_only 값은 버린다. MCP는 항상 읽기와 쓰기가 가능하다.
        let access = json!({"project_id":access["project_id"]});
        let inner = Inner {
            token: secret(&root)?,
            oauth: Mutex::new(oauth::OAuth::open(&root)?),
            changes: AtomicU64::new(0),
            root,
            bridge,
            access: RwLock::new(access),
            http: AtomicBool::new(false),
            store: Worker::spawn("storage", move |op, a| store.call(op, a))?,
            engine: Worker::spawn("index", move |op, a| engine.call(op, a))?,
            vectors: Worker::spawn("embedding", move |op, a| vectors.invoke(op, a))?,
            indexing: Mutex::new(()),
            jobs: RwLock::new(Default::default()),
            settings: Mutex::new(()),
            download: Mutex::new(()),
            github_refresh: Mutex::new(()),
            watchers: Mutex::new(Default::default()),
            retrieval_monitor: Mutex::new(()),
            dirty,
        };
        let host = Self(Arc::new(inner));
        watch::start(&host, rx);
        github::start(&host);
        benchmark::start(&host);
        Ok(host)
    }
    pub async fn serve(&self) -> Result<()> {
        self.start_mcp().await
    }
    pub async fn register(&self, path: PathBuf) -> Result<Value> {
        let path = path.canonicalize()?;
        ensure!(
            path.is_dir() && path.parent().is_some(),
            "프로젝트 폴더를 선택해주세요"
        );
        let root = self.0.root.canonicalize()?;
        ensure!(
            !path.starts_with(&root) && !root.starts_with(&path),
            "앱 데이터 경로가 포함된 폴더는 등록할 수 없습니다"
        );
        let mut input = json!({"path":path});
        let git = path.join(".git");
        if git.is_dir() && !git.is_symlink() {
            let read = |name: &str| {
                let file = git.join(name);
                if file.is_symlink()
                    || !file
                        .metadata()
                        .is_ok_and(|m| m.is_file() && m.len() < 256 * 1024)
                {
                    return None;
                }
                fs::read_to_string(file).ok()
            };
            if let Some(head) = read("HEAD") {
                input["git_branch"] = json!(head.trim().trim_start_matches("ref: refs/heads/"));
            }
            if let Some(config) = read("config") {
                let mut origin = false;
                for line in config.lines().map(str::trim) {
                    if line.starts_with('[') {
                        origin = line == "[remote \"origin\"]";
                    }
                    if origin
                        && let Some((key, remote)) = line.split_once('=')
                        && key.trim() == "url"
                    {
                        let remote = remote.trim().split(['?', '#']).next().unwrap_or_default();
                        let safe = match remote.split_once("://") {
                            Some((protocol, url)) => format!(
                                "{protocol}://{}",
                                url.rsplit('@').next().unwrap_or_default()
                            ),
                            None => remote.to_string(),
                        };
                        input["git_remote"] = json!(safe);
                        break;
                    }
                }
            }
        }
        let project = self.0.store.call("register_project", input).await?;
        self.track(&project).await;
        Ok(project)
    }
    async fn projects(&self) -> Result<Vec<Value>> {
        let v = self.0.store.call("list_projects", json!({})).await?;
        Ok(serde_json::from_value(v)?)
    }
    async fn model_setup(&self) -> Result<Value> {
        let _guard = self
            .0
            .download
            .try_lock()
            .context("이미 모델 설치 중입니다")?;
        let dir = self.0.root.join("models/bge-m3");
        tokio::task::spawn_blocking(move || knowledge_embedding::prepare(&dir)).await??;
        self.0.vectors.call("reload", json!({})).await?;
        for project in self.projects().await? {
            self.schedule(&project["id"]).await;
        }
        self.0.vectors.call("get_embedding_status", json!({})).await
    }
    async fn recommend_entries(&self, args: Value) -> Result<Value> {
        let items: knowledge_store::RequestSet =
            serde_json::from_value(self.0.store.call("request_candidates", args).await?)?;
        let mut vectors = Vec::new();
        // Yield between batches so a long chat history cannot monopolize the search worker.
        for batch in items.texts().chunks(8) {
            let Ok(encoded) = self.0.vectors.call("request_vectors", json!(batch)).await else {
                return Ok(items.recommend(&[]));
            };
            let batch_vectors: Vec<Vec<f32>> = serde_json::from_value(encoded)?;
            if batch_vectors.len() != batch.len() {
                return Ok(items.recommend(&[]));
            }
            vectors.extend(batch_vectors);
        }
        Ok(items.recommend(&vectors))
    }

    pub async fn dispatch(&self, op: &str, args: Value) -> Result<Value> {
        ensure!(args.is_object(), "인자는 객체여야 합니다");
        match op {
            "recommend_entries" => self.recommend_entries(args).await,
            "request_candidates" => bail!("내부 전용 요청입니다"),
            "register_project" | "register_project_path" => {
                bail!("네이티브 폴더 선택이 필요합니다")
            }
            "save_settings" => {
                let _guard = self.0.settings.lock().await;
                let mut merged = self.0.store.call("get_settings", json!({})).await?;
                merged
                    .as_object_mut()
                    .context("설정 형식 오류")?
                    .extend(args.as_object().context("설정 누락")?.clone());
                Performance::from_settings(&merged)?;
                let value = self.0.store.call(op, args).await?;
                self.0.vectors.call("configure", value.clone()).await?;
                Ok(value)
            }
            "import_github_issues" | "check_task_deployments" => self.github(op, args).await,
            "connect_github" => {
                let name = args["repository"].as_str().unwrap_or("").trim();
                let repo = if name.is_empty() {
                    None
                } else {
                    Some(github::repo_name(name)?)
                };
                self.0.store.call("update_project", json!({"project_id":args["project_id"],"metadata":{"github_repository":repo}})).await
            }
            "get_document" | "inspect_retrieval_document" => {
                let doc = self.0.store.call("get_document", args).await?;
                if doc["deleted_at"].is_null() {
                    let _=self.0.store.call("record_activity",json!({"project_id":doc["project_id"],"tool":"view","document_id":doc["id"]})).await;
                }
                Ok(doc)
            }
            "create_upstream_issue" => {
                let target = args["upstream_id"].clone();
                let issue = self.0.store.call(op, args).await?;
                self.schedule(&target).await;
                Ok(issue)
            }
            "prepare_model" => self.model_setup().await,
            "menu_libraries" => self.menu_libraries(args).await,
            "save_menu" => self.save_menu(args).await,
            "delete_menu" => self.delete_menu(args).await,
            "get_oauth"
            | "set_public_url"
            | "create_oauth_client"
            | "delete_oauth_client"
            | "decide_oauth" => self.oauth_admin(op, args).await,
            "get_activity" => Ok(json!({
                "changes": self.0.changes.load(Ordering::Relaxed),
                "approvals": self.pending_approvals().await,
            })),
            "delete_project" => {
                let _guard = self.0.indexing.lock().await;
                let id = args["project_id"]
                    .as_str()
                    .context("프로젝트가 필요합니다")?
                    .to_owned();
                let result = self.0.store.call(op, args.clone()).await?;
                self.0.watchers.lock().await.remove(&id);
                self.0.jobs.write().await.remove(&id);
                self.0.engine.call("remove_index", args).await?;
                let empty = json!({"project_id":id,"first":true,"last":true,"items":[]});
                if self.0.vectors.call("sync", empty).await.is_err() {
                    eprintln!("삭제한 프로젝트의 의미 색인을 정리하지 못했습니다.");
                }
                Ok(result)
            }
            "sync_guides" => self.guides(args).await,
            "get_embedding_status" => {
                let mut status = self.0.vectors.call(op, args.clone()).await?;
                if let Some(id) = args["project_id"].as_str() {
                    self.0.store.call("get_project", args.clone()).await?;
                    let jobs = self.0.jobs.read().await;
                    if let Some(job) = jobs.get(id) {
                        for field in [
                            "state",
                            "progress",
                            "embedding_attempts",
                            "retry_at",
                            "retries_exhausted",
                        ] {
                            status[field] = job[field].clone();
                        }
                    }
                }
                Ok(status)
            }
            "get_mcp_status" => {
                let mut v = self.0.access.read().await.clone();
                v["token"] = json!(self.0.token);
                v["bridge"] = json!(self.0.bridge);
                v["enabled"] = json!(self.0.http.load(Ordering::Relaxed));
                v["url"] = json!("http://127.0.0.1:8765/mcp");
                Ok(v)
            }
            "set_mcp_access" => {
                if !args["project_id"].is_null() {
                    self.0.store.call("get_project", args.clone()).await?;
                }
                let access = json!({"project_id":args["project_id"]});
                let mut guard = self.0.access.write().await;
                let tmp = self.0.root.join("access.tmp");
                fs::write(&tmp, serde_json::to_vec(&access)?)?;
                fs::rename(tmp, self.0.root.join("access.json"))?;
                *guard = access.clone();
                Ok(access)
            }
            "index_project" => self.index(&args["project_id"]).await,
            "get_index_status" => {
                let id = args["project_id"]
                    .as_str()
                    .context("프로젝트가 필요합니다")?;
                if let Some(job) = self.0.jobs.read().await.get(id) {
                    return Ok(job.clone());
                }
                self.0.engine.call(op, args).await
            }
            "pause_index" | "cancel_index" | "resume_index" => {
                let id = args["project_id"]
                    .as_str()
                    .context("프로젝트가 필요합니다")?;
                self.0.store.call("get_project", args.clone()).await?;
                let mut jobs = self.0.jobs.write().await;
                let job = jobs.entry(id.to_string()).or_insert_with(
                    || json!({"files":0,"nodes":0,"edges":0,"symbols":0,"progress":0}),
                );
                if op == "resume_index" {
                    job["retry_at"] = Value::Null;
                    job["retries_exhausted"] = json!(false);
                    job["embedding_attempts"] = json!(0);
                }
                job["state"] = json!(match op {
                    "pause_index" => "paused",
                    "cancel_index" => "cancelled",
                    _ => "queued",
                });
                let result = job.clone();
                drop(jobs);
                if op == "resume_index" {
                    self.0
                        .dirty
                        .send(id.to_string())
                        .await
                        .context("색인 작업이 종료됐습니다")?;
                }
                Ok(result)
            }
            "rate_retrieval_result" => self.0.store.call("submit_feedback", args).await,
            "search" => self.search(args).await,
            "search_knowledge" if args["diagnostics"] != true && args["graph"] != true => {
                self.search(args).await
            }
            "search_knowledge" | "search_report" => self.search_report(args, true).await,
            "search_across_projects" => self.search_projects(args, self.projects().await?).await,
            "get_document_graph" => self.document_graph(args).await,
            "get_concept_graph" | "get_concept" => self.concepts(args, op == "get_concept").await,
            "vector_projection" | "vector_neighbors" => {
                let mut args = args;
                args["revisions"] = self
                    .0
                    .store
                    .call(
                        "retrieval_revisions",
                        json!({"project_id":args["project_id"]}),
                    )
                    .await?;
                self.0.vectors.call(op, args).await
            }
            "benchmark_retrieval"
            | "run_retrieval_benchmark"
            | "recommend_retrieval_settings"
            | "set_benchmark_monitor" => self.benchmark(op, args).await,
            "retry_embeddings" | "reindex_project_embeddings" => {
                self.retry_embeddings(args, op == "reindex_project_embeddings")
                    .await
            }
            "get_graph" | "query_graph" | "search_code" | "graph_search" | "get_graph_node"
            | "get_dependencies" | "get_dependents" | "get_related_nodes" | "get_callers"
            | "get_callees" | "get_architecture" | "search_symbols" | "get_file_context"
            | "analyze_impact" | "find_path" | "import_graphify" => {
                self.0
                    .store
                    .call("get_project", json!({"project_id":args["project_id"]}))
                    .await?;
                self.0.engine.call(op, args).await
            }
            "restore_backup" => {
                let _guard = self.0.indexing.lock().await;
                let _settings = self.0.settings.lock().await;
                let result = self.0.store.call(op, args).await?;
                self.0.vectors.call("reset", json!({})).await?;
                let settings = self.0.store.call("get_settings", json!({})).await?;
                let settings = if Performance::from_settings(&settings).is_ok() {
                    settings
                } else {
                    json!({})
                };
                self.0.vectors.call("configure", settings).await?;
                self.0.engine.call("reset", json!({})).await?;
                self.0.watchers.lock().await.clear();
                self.0.jobs.write().await.clear();
                for p in self.projects().await? {
                    self.track(&p).await;
                }
                Ok(result)
            }
            "list_projects" => Ok(Value::Array(self.projects().await?)),
            "check_health" => Ok(json!({"status":"ok","version":env!("CARGO_PKG_VERSION")})),
            _ => {
                let id = args["project_id"].clone();
                let preview = op == "import_project" && args["preview"] == true;
                let value = self.0.store.call(op, args).await?;
                if matches!(op, "set_todo_chat" | "delete_ai_chat" | "save_ai_turn") {
                    self.0.changes.fetch_add(1, Ordering::Relaxed);
                }
                if !preview
                    && matches!(
                        op,
                        "save_document"
                            | "create_document"
                            | "update_document"
                            | "archive_document"
                            | "restore_version"
                            | "delete_document"
                            | "purge_document"
                            | "restore_document"
                            | "link_documents"
                            | "unlink_documents"
                            | "import_project"
                            | "save_entry"
                            | "create_templated_document"
                            | "review_document"
                            | "save_wiki_section"
                            | "save_todo"
                            | "move_todo"
                            | "answer_issue"
                            | "edit_issue_message"
                            | "publish_issue_answer"
                            | "record_pr_status"
                            | "finish_task"
                            | "delete_entry"
                    )
                {
                    self.schedule(&id).await;
                }
                Ok(value)
            }
        }
    }
}

#[cfg(windows)]
mod pipe;
