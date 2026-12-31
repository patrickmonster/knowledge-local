//! 데스크톱 채팅이 선택한 프로젝트의 메뉴를 다루는 도구. 삭제는 호출자가 사용자 승인을 받은 뒤 실행한다.
use super::*;
use crate::mcp::{TOOLS, entry_tool, schema};
use axum::{
    Router,
    extract::{Request, State},
    http::{StatusCode, header},
    middleware::{self, Next},
    response::{IntoResponse, Response},
};
use rmcp::{
    ErrorData, RoleServer, ServerHandler,
    model::*,
    service::RequestContext,
    transport::streamable_http_server::{
        StreamableHttpServerConfig, StreamableHttpService, session::local::LocalSessionManager,
    },
};
use subtle::ConstantTimeEq;
use tokio::sync::{mpsc, oneshot};

/// 외부 MCP에는 노출하지 않고 채팅의 프로젝트 범위 검사와 인자 검증을 공유한다.
pub(super) const CHAT_ONLY: &[(&str, &str, &str, bool)] = &[(
    "list_git_commits",
    "선택한 프로젝트의 Git 커밋 이력 조회. 기본은 현재 브랜치의 로컬 Git, 실패하면 GitHub. branch는 브랜치 이름, source는 auto/local/github, page는 1부터, limit은 1~30(기본 20).",
    "project_id* branch source page limit",
    false,
)];

/// 터미널은 데스크톱 승인 경로에서만 실행한다. 일반 도구 디스패치에는 등록하지 않는다.
pub const TERMINAL: &str = "run_terminal";

/// 프로젝트 설정, 저장소 연결, 가져오기와 영구 삭제는 앱에서만 한다.
const ALLOWED: &[&str] = &[
    "search_knowledge",
    "get_project_overview",
    "get_usage_stats",
    "list_documents",
    "get_document",
    "get_document_history",
    "get_document_links",
    "create_document",
    "update_document",
    "archive_document",
    "restore_document",
    "restore_version",
    "link_documents",
    "get_document_graph",
    "get_document_concepts",
    "get_concept_graph",
    "get_concept",
    "save_document_concepts",
    "list_menus",
    "create_menu",
    "update_menu",
    "list_git_commits",
    TERMINAL,
    "list_task_runs",
    "get_task_run",
    "start_task",
    "update_task",
    "finish_task",
    "resume_task",
    "cancel_task",
    "list_todos",
    "get_todo",
    "create_todo",
    "update_todo",
    "move_todo",
    "list_issues",
    "get_issue",
    "create_issue",
    "update_issue",
    "comment_issue",
    "answer_issue",
    "resolve_issue",
    "link_issue_todo",
    "list_work_areas",
    "list_decisions",
    "get_decision",
    "create_decision",
    "update_decision",
    "list_rules",
    "get_rule",
    "create_rule",
    "update_rule",
    "list_skills",
    "get_skill",
    "create_skill",
    "update_skill",
    "list_memories",
    "get_memory",
    "save_memory",
    "update_memory",
    "list_task_prompts",
    "get_task_prompt",
    "create_task_prompt",
    "update_task_prompt",
    "delete_document",
    "unlink_documents",
    "delete_menu",
    "delete_task",
    "delete_todo",
    "delete_issue",
    "delete_decision",
    "delete_rule",
    "delete_skill",
    "forget_memory",
    "delete_task_prompt",
];
/// 모델이 다른 프로젝트를 지정할 수 있는 인자는 받지 않는다.
const HIDDEN: [&str; 4] = [
    "project_id",
    "related_project_ids",
    "upstream_id",
    "target_project_id",
];
const LIST_BYTES: usize = 48_000;
const BODY_CHARS: usize = 200_000;

pub fn is_allowed(name: &str) -> bool {
    ALLOWED.contains(&name)
}

pub fn is_delete(name: &str) -> bool {
    name.starts_with("delete_") || matches!(name, "forget_memory" | "unlink_documents")
}

fn fields(name: &str) -> Result<&'static str> {
    ensure!(is_allowed(name), "채팅에 허용되지 않은 도구");
    match name {
        // 채팅 검색은 짧은 발췌만 보내고, 프롬프트는 변수를 채우지 않은 원문을 읽는다.
        "search_knowledge" => Ok("query*"),
        "get_task_prompt" => Ok("id*"),
        _ => TOOLS
            .iter()
            .chain(CHAT_ONLY)
            .find(|tool| tool.0 == name)
            .map(|tool| tool.2)
            .context("지원하지 않는 도구"),
    }
}

fn visible(fields: &str) -> String {
    fields
        .split_whitespace()
        .filter(|field| !HIDDEN.contains(&field.trim_end_matches('*')))
        .collect::<Vec<_>>()
        .join(" ")
}

pub fn chat_tools() -> Vec<Value> {
    ALLOWED
        .iter()
        .filter_map(|&name| {
            if name == TERMINAL {
                return Some(json!({"name":name,"description":"프로젝트 폴더에서 실제 셸 명령 실행. gh, git, cat, 파이프 등 지원. 앱에서 실행 권한을 관리합니다. 비대화형, 최대 120초. stdout, stderr, exit_code 반환.",
                    "inputSchema":schema("command*")}));
            }
            let fields = fields(name).ok()?;
            let summary = TOOLS.iter().chain(CHAT_ONLY).find(|tool| tool.0 == name)?.1;
            let detail = match name {
                "search_knowledge" => "프로젝트 문서와 색인된 코드 검색",
                "get_task_prompt" => "작업 프롬프트 원문",
                "create_document" => "문서 작성. 위키는 kind=wiki, 내 메뉴의 항목은 list_menus가 반환한 kind",
                "save_document_concepts" => "문서 개념 저장. 기존 개념을 대체하므로 먼저 조회. concepts는 {name,type,evidence} 배열이며 evidence는 본문에 있는 문장",
                "create_todo" | "update_todo" | "move_todo" => "할 일 저장. status는 idea, checklist, not_started, in_progress, in_review, pending_release, completed. priority는 high, medium, low. 날짜는 YYYY-MM-DD",
                "create_issue" => "이슈 등록. issue_kind는 issue 또는 question",
                _ => summary,
            };
            let suffix = if is_delete(name) {
                ". 사용자가 앱에서 승인해야 실행됨"
            } else {
                ""
            };
            Some(json!({"name":name,"description":format!("{detail}{suffix}"),"inputSchema":schema(&visible(fields))}))
        })
        .collect()
}

impl Host {
    fn chat_args(project: &str, name: &str, input: &Value) -> Result<Value> {
        let fields = fields(name)?;
        let visible = visible(fields);
        let mut args = json!({});
        for (key, value) in input.as_object().context("객체 인자가 필요합니다")? {
            ensure!(
                visible
                    .split_whitespace()
                    .any(|field| field.trim_end_matches('*') == key),
                "지원하지 않는 인자: {key}"
            );
            if !value.is_null() {
                args[key] = value.clone();
            }
        }
        // 가린 값을 다시 저장하면 원문이 사라진다.
        ensure!(
            ![
                "[비밀 정보 제거됨]",
                "[인증 URL 제거됨]",
                "[로컬 경로 제거됨]"
            ]
            .iter()
            .any(|mark| input.to_string().contains(mark)),
            "가려진 비밀 정보나 경로가 포함된 내용은 저장할 수 없습니다. 이 항목은 앱에서 직접 수정하세요"
        );
        if !matches!(
            name,
            "list_menus" | "create_menu" | "update_menu" | "delete_menu"
        ) {
            args["project_id"] = json!(project);
        }
        Ok(args)
    }

    /// Desktop-only. Recheck the current access restriction and folder after user confirmation.
    pub async fn chat_directory(&self, project: &str) -> Result<PathBuf> {
        let scope = self.0.access.read().await;
        ensure!(
            scope["project_id"].is_null() || scope["project_id"] == project,
            "허용되지 않은 프로젝트입니다"
        );
        let record = self
            .0
            .store
            .call("get_project", json!({"project_id":project}))
            .await?;
        let path = PathBuf::from(record["path"].as_str().context("프로젝트 경로 누락")?);
        ensure!(
            path.is_absolute()
                && path.parent().is_some()
                && path.is_dir()
                && path.canonicalize().ok().as_ref() == Some(&path),
            "등록된 프로젝트 폴더를 확인하세요"
        );
        Ok(path)
    }

    pub async fn chat_clean(&self, project: &str, value: Value) -> Result<Value> {
        self.0
            .store
            .call("ai_clean", json!({"project_id":project,"value":value}))
            .await
    }

    async fn chat_item(&self, name: &str, args: &Value) -> Result<Value> {
        let document = matches!(
            name,
            "delete_document" | "update_document" | "unlink_documents"
        );
        let op = if document {
            "get_document"
        } else {
            "get_entry"
        };
        let item = self.0.store.call(op, args.clone()).await?;
        if !document {
            let kind = match name {
                "forget_memory" => Some("memory"),
                "get_task_prompt" => Some("prompt"),
                _ => entry_tool(name).map(|(_, kind)| kind),
            };
            ensure!(
                kind.is_some_and(|kind| item["kind"] == kind),
                "항목 종류가 다릅니다"
            );
        }
        Ok(item)
    }

    /// 삭제할 실제 대상과 제목. 모델이 말한 이름이 아닌 저장된 값을 승인 화면에 보여 준다.
    pub async fn chat_delete_target(
        &self,
        project: &str,
        name: &str,
        input: &Value,
    ) -> Result<(String, Value)> {
        ensure!(is_delete(name), "삭제 도구가 아닙니다");
        let args = Self::chat_args(project, name, input)?;
        ensure!(args["id"].is_string(), "필수 인자 누락: id");
        let mut input = input.clone();
        if name == "delete_menu" {
            let menus = self.menus().await?;
            let menu = menus
                .iter()
                .find(|menu| menu["id"] == args["id"])
                .context("메뉴를 찾을 수 없습니다")?;
            return Ok((menu["name"].as_str().unwrap_or_default().into(), input));
        }
        let item = self.chat_item(name, &args).await?;
        let mut title = item["title"].as_str().unwrap_or_default().to_owned();
        if name == "unlink_documents" {
            let target = json!({"project_id":project,"id":args["target_id"]});
            let other = self.0.store.call("get_document", target).await?;
            title = format!("{title} ↔ {}", other["title"].as_str().unwrap_or_default());
        } else if fields(name)?.split_whitespace().any(|f| f == "revision") {
            // 승인을 기다리는 동안 바뀐 항목은 삭제하지 않는다.
            input["revision"] = item["revision"].clone();
        }
        Ok((title, input))
    }

    /// 삭제 도구는 사용자가 승인한 뒤에만 이 함수를 호출한다.
    pub async fn chat_call(&self, project: &str, name: &str, input: &Value) -> Result<Value> {
        if name == "search_knowledge" {
            Self::chat_args(project, name, input)?;
            return self.chat_tool(project, name, input).await;
        }
        let args = Self::chat_args(project, name, input)?;
        if name.starts_with("update_") && args["body"].is_string() {
            ensure!(
                args["revision"].is_u64(),
                "본문을 바꾸려면 먼저 상세를 조회하고 그 revision을 전달하세요"
            );
            let item = self.chat_item(name, &args).await?;
            let body = &item["body"];
            ensure!(
                body.as_str()
                    .is_none_or(|text| text.chars().count() <= BODY_CHARS)
                    && self.chat_clean(project, body.clone()).await? == *body,
                "본문에 가려진 비밀 정보나 경로가 있거나 너무 깁니다. 본문은 앱에서 직접 수정하세요"
            );
        }
        let result = if name == "get_task_prompt" {
            // 접근 범위 검사는 다른 도구와 같은 경로에서 한다.
            self.tool_in(
                "list_task_prompts",
                json!({"project_id":project}),
                Some(project),
            )
            .await?;
            self.chat_item(name, &args).await?
        } else {
            self.tool_in(name, args, Some(project)).await?
        };
        let mut clean = self.chat_clean(project, result).await?;
        // Redact before clipping so a credential at the boundary is still recognized.
        if name == "list_git_commits" {
            for row in clean["items"].as_array_mut().context("커밋 목록 누락")? {
                if let Some(subject) = row["subject"].as_str() {
                    row["subject"] = json!(subject.chars().take(200).collect::<String>());
                }
            }
        }
        Ok(compact(clean))
    }

    pub async fn chat_error(&self, project: &str, error: &anyhow::Error) -> String {
        let text: String = error.to_string().chars().take(500).collect();
        match self.chat_clean(project, json!(text)).await {
            Ok(Value::String(text)) => text,
            _ => "도구를 실행하지 못했습니다".into(),
        }
    }
}

/// 목록은 발췌만 보내 본문을 통째로 덮어쓰는 근거로 쓰지 못하게 한다.
fn compact(mut value: Value) -> Value {
    if let Value::Array(rows) = value {
        let total = rows.len();
        let mut size = 0;
        let mut items = Vec::new();
        for mut row in rows {
            if let Some(map) = row.as_object_mut()
                && let Some(body) = map.remove("body")
            {
                map.remove("revision");
                let text = body.as_str().unwrap_or_default();
                map.insert(
                    "excerpt".into(),
                    json!(text.chars().take(300).collect::<String>()),
                );
            }
            size += row.to_string().len();
            if size > LIST_BYTES && !items.is_empty() {
                break;
            }
            items.push(row);
        }
        let omitted = total - items.len();
        return json!({"items":items,"omitted":omitted});
    }
    if let Some(body) = value["body"].as_str()
        && body.chars().count() > BODY_CHARS
    {
        value["body"] = json!(body.chars().take(BODY_CHARS).collect::<String>());
        value["body_truncated"] = json!(true);
    }
    if !value["body"].is_string() {
        let text = value.to_string();
        if text.len() > LIST_BYTES {
            return json!({"truncated":true,"json":text.chars().take(LIST_BYTES / 3).collect::<String>()});
        }
    }
    value
}

pub struct ChatCall {
    pub name: String,
    pub input: Value,
    pub reply: oneshot::Sender<(bool, String)>,
}

#[derive(Clone)]
struct ChatServer(mpsc::Sender<ChatCall>);

impl ServerHandler for ChatServer {
    fn get_info(&self) -> ServerInfo {
        ServerInfo::new(ServerCapabilities::builder().enable_tools().build()).with_server_info(
            Implementation::new("knowledge-local-chat", env!("CARGO_PKG_VERSION")),
        )
    }
    async fn list_tools(
        &self,
        _: Option<PaginatedRequestParams>,
        _: RequestContext<RoleServer>,
    ) -> Result<ListToolsResult, ErrorData> {
        Ok(ListToolsResult::with_all_items(
            chat_tools()
                .into_iter()
                .filter_map(|tool| {
                    Some(Tool::new(
                        tool["name"].as_str()?.to_owned(),
                        tool["description"].as_str()?.to_owned(),
                        tool["inputSchema"].as_object()?.clone(),
                    ))
                })
                .collect(),
        ))
    }
    async fn call_tool(
        &self,
        req: CallToolRequestParams,
        _: RequestContext<RoleServer>,
    ) -> Result<CallToolResult, ErrorData> {
        let (reply, answer) = oneshot::channel();
        let call = ChatCall {
            name: req.name.into_owned(),
            input: Value::Object(req.arguments.unwrap_or_default()),
            reply,
        };
        let (ok, text) = match self.0.send(call).await {
            Ok(()) => answer.await.unwrap_or((false, "Request ended.".into())),
            Err(_) => (false, "Request ended.".into()),
        };
        let content = vec![Content::text(text)];
        Ok(if ok {
            CallToolResult::success(content)
        } else {
            CallToolResult::error(content)
        })
    }
}

/// 답변 하나 동안만 여는 루프백 MCP. 버리면 연결도 닫힌다.
pub struct ChatEndpoint {
    pub url: String,
    pub token: String,
    pub calls: mpsc::Receiver<ChatCall>,
    task: tokio::task::JoinHandle<()>,
}

impl Drop for ChatEndpoint {
    fn drop(&mut self) {
        self.task.abort();
    }
}

async fn authorize(State(token): State<Arc<str>>, req: Request, next: Next) -> Response {
    let given = req
        .headers()
        .get(header::AUTHORIZATION)
        .and_then(|value| value.to_str().ok())
        .and_then(|value| value.strip_prefix("Bearer "))
        .unwrap_or_default();
    if req.headers().contains_key(header::ORIGIN)
        || !bool::from(given.as_bytes().ct_eq(token.as_bytes()))
    {
        return StatusCode::FORBIDDEN.into_response();
    }
    next.run(req).await
}

pub async fn chat_endpoint() -> Result<ChatEndpoint> {
    let (tx, calls) = mpsc::channel(8);
    let token = format!(
        "{}{}",
        uuid::Uuid::new_v4().simple(),
        uuid::Uuid::new_v4().simple()
    );
    let service: StreamableHttpService<ChatServer, LocalSessionManager> =
        StreamableHttpService::new(
            move || Ok(ChatServer(tx.clone())),
            Default::default(),
            StreamableHttpServerConfig::default()
                .with_stateful_mode(false)
                .with_json_response(true),
        );
    let router = Router::new()
        .nest_service("/mcp", service)
        .layer(middleware::from_fn_with_state(
            Arc::<str>::from(token.as_str()),
            authorize,
        ));
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await?;
    let url = format!("http://{}/mcp", listener.local_addr()?);
    let task = tokio::spawn(async move {
        let _ = axum::serve(listener, router).await;
    });
    Ok(ChatEndpoint {
        url,
        token,
        calls,
        task,
    })
}
