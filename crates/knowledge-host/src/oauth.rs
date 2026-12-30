//! 외부 AI 앱(Gemini 등)을 위한 OAuth 2.0 인증 서버. 새 연결은 데스크톱 앱에서 승인해야 한다.
use super::*;
use axum::{
    Form, Router,
    extract::{Query, State},
    http::{HeaderMap, StatusCode, header},
    response::{Html, IntoResponse, Redirect, Response},
    routing::{get, post},
};
use base64::{Engine as _, engine::general_purpose::URL_SAFE_NO_PAD};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::{
    collections::HashMap,
    time::{Instant, SystemTime, UNIX_EPOCH},
};

const LOCAL: &str = "http://127.0.0.1:8765";
const ACCESS_SECONDS: u64 = 3600;
const REFRESH_SECONDS: u64 = 90 * 24 * 3600;
const PENDING_LIMIT: usize = 20;
const PENDING_LIFETIME: Duration = Duration::from_secs(600);

#[derive(Default, Serialize, Deserialize)]
pub(super) struct Saved {
    #[serde(default)]
    public_url: String,
    #[serde(default)]
    clients: Vec<Client>,
    #[serde(default)]
    tokens: Vec<Token>,
}
#[derive(Clone, Serialize, Deserialize)]
struct Client {
    id: String,
    name: String,
    redirect_uri: String,
    secret_hash: String,
    created_at: u64,
}
#[derive(Serialize, Deserialize)]
struct Token {
    client_id: String,
    access_hash: String,
    access_expires: u64,
    refresh_hash: String,
    refresh_expires: u64,
}
struct Pending {
    client_id: String,
    redirect_uri: String,
    state: Option<String>,
    challenge: Option<String>,
    verification: String,
    created: Instant,
    approved: Option<bool>,
}
struct Code {
    client_id: String,
    redirect_uri: String,
    challenge: Option<String>,
    created: Instant,
}
#[derive(Default)]
pub(super) struct OAuth {
    saved: Saved,
    pending: HashMap<String, Pending>,
    codes: HashMap<String, Code>,
}

impl OAuth {
    pub(super) fn open(root: &Path) -> Result<Self> {
        let path = root.join("oauth.json");
        let saved = if path.is_file() {
            serde_json::from_slice(&fs::read(path)?)?
        } else {
            Saved::default()
        };
        Ok(Self {
            saved,
            ..Default::default()
        })
    }
    fn save(&self, root: &Path) -> Result<()> {
        let tmp = root.join("oauth.tmp");
        fs::write(&tmp, serde_json::to_vec(&self.saved)?)?;
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            fs::set_permissions(&tmp, fs::Permissions::from_mode(0o600))?;
        }
        fs::rename(tmp, root.join("oauth.json"))?;
        Ok(())
    }
    fn base(&self) -> &str {
        if self.saved.public_url.is_empty() {
            LOCAL
        } else {
            &self.saved.public_url
        }
    }
    fn expire(&mut self) {
        self.pending
            .retain(|_, p| p.created.elapsed() < PENDING_LIFETIME);
        self.codes
            .retain(|_, c| c.created.elapsed() < Duration::from_secs(120));
    }
}

fn now() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs()
}
fn random() -> String {
    format!(
        "{}{}",
        uuid::Uuid::new_v4().simple(),
        uuid::Uuid::new_v4().simple()
    )
}
fn hash(value: &str) -> String {
    URL_SAFE_NO_PAD.encode(Sha256::digest(value.as_bytes()))
}
fn text<'a>(args: &'a Value, key: &str) -> &'a str {
    args[key].as_str().unwrap_or_default().trim()
}
fn loopback(url: &str) -> bool {
    ["http://127.0.0.1", "http://localhost"].iter().any(|base| {
        url.strip_prefix(base)
            .is_some_and(|rest| rest.is_empty() || rest.starts_with([':', '/']))
    })
}

impl Host {
    /// 앱 화면에서만 호출한다. MCP 도구에는 노출하지 않는다.
    pub(super) async fn oauth_admin(&self, op: &str, args: Value) -> Result<Value> {
        let mut oauth = self.0.oauth.lock().await;
        oauth.expire();
        match op {
            "set_public_url" => {
                let url = text(&args, "public_url").trim_end_matches('/');
                let valid = url.is_empty()
                    || url.strip_prefix("https://").is_some_and(|host| {
                        !host.is_empty()
                            && host
                                .chars()
                                .all(|c| c.is_ascii_alphanumeric() || ".-:".contains(c))
                    });
                ensure!(
                    valid,
                    "공개 주소는 https://호스트 형식으로 경로 없이 입력해주세요"
                );
                oauth.saved.public_url = url.to_ascii_lowercase();
                oauth.saved.tokens.clear();
                oauth.save(&self.0.root)?;
            }
            "create_oauth_client" => {
                let name = text(&args, "name");
                let redirect = text(&args, "redirect_uri");
                ensure!(!name.is_empty(), "앱 이름을 입력해주세요");
                ensure!(
                    (redirect.starts_with("https://") || loopback(redirect))
                        && !redirect.contains(['#', ' ', '\r', '\n']),
                    "리디렉션 URI는 https 또는 localhost 주소여야 합니다"
                );
                let secret = random();
                let id = format!("kl-{}", uuid::Uuid::new_v4().simple());
                oauth.saved.clients.push(Client {
                    id: id.clone(),
                    name: name.into(),
                    redirect_uri: redirect.into(),
                    secret_hash: hash(&secret),
                    created_at: now(),
                });
                oauth.save(&self.0.root)?;
                return Ok(json!({"client_id":id,"client_secret":secret}));
            }
            "delete_oauth_client" => {
                let id = text(&args, "id");
                oauth.saved.clients.retain(|c| c.id != id);
                oauth.saved.tokens.retain(|t| t.client_id != id);
                oauth.pending.retain(|_, p| p.client_id != id);
                oauth.codes.retain(|_, c| c.client_id != id);
                oauth.save(&self.0.root)?;
            }
            "decide_oauth" => {
                let approve = args["approve"].as_bool().context("승인 여부 누락")?;
                oauth
                    .pending
                    .get_mut(text(&args, "id"))
                    .context("만료되었거나 없는 연결 요청입니다")?
                    .approved = Some(approve);
            }
            _ => {}
        }
        let base = oauth.base().to_owned();
        Ok(json!({
            "public_url": oauth.saved.public_url,
            "url": format!("{base}/mcp"),
            "clients": oauth.saved.clients.iter().map(|c| json!({
                "id": c.id, "name": c.name, "redirect_uri": c.redirect_uri
            })).collect::<Vec<_>>(),
        }))
    }

    pub(super) async fn pending_approvals(&self) -> Vec<Value> {
        let mut oauth = self.0.oauth.lock().await;
        oauth.expire();
        let oauth = &*oauth;
        oauth
            .pending
            .iter()
            .filter(|(_, p)| p.approved.is_none())
            .map(|(id, p)| {
                let client = oauth.saved.clients.iter().find(|c| c.id == p.client_id);
                json!({"id":id,"name":client.map(|c| c.name.as_str()),"code":p.verification,
                       "redirect_uri":p.redirect_uri})
            })
            .collect()
    }

    /// 요청 Host가 로컬인지 공개 주소인지 구분한다. 그 밖의 Host는 거부한다.
    pub(super) async fn request_origin(&self, headers: &HeaderMap) -> Option<bool> {
        let host = headers.get(header::HOST)?.to_str().ok()?;
        if host == "127.0.0.1:8765" || host == "localhost:8765" {
            return Some(false);
        }
        let oauth = self.0.oauth.lock().await;
        let public = oauth.saved.public_url.strip_prefix("https://")?;
        let host = host.strip_suffix(":443").unwrap_or(host);
        host.eq_ignore_ascii_case(public).then_some(true)
    }

    pub(super) async fn valid_access_token(&self, token: &str) -> bool {
        let hashed = hash(token);
        let oauth = self.0.oauth.lock().await;
        oauth
            .saved
            .tokens
            .iter()
            .any(|t| t.access_hash == hashed && t.access_expires > now())
    }

    pub(super) async fn resource_metadata_url(&self) -> String {
        format!(
            "{}/.well-known/oauth-protected-resource",
            self.0.oauth.lock().await.base()
        )
    }
}

pub(super) fn routes(host: Host) -> Router {
    Router::new()
        .route("/.well-known/oauth-protected-resource", get(resource))
        .route("/.well-known/oauth-protected-resource/mcp", get(resource))
        .route("/.well-known/oauth-authorization-server", get(server))
        .route("/authorize", get(authorize))
        .route("/authorize/wait", get(wait))
        .route("/token", post(token))
        .with_state(host)
}

fn json_response(status: StatusCode, value: Value) -> Response {
    (
        status,
        [
            (header::CONTENT_TYPE, "application/json"),
            (header::CACHE_CONTROL, "no-store"),
        ],
        value.to_string(),
    )
        .into_response()
}

async fn resource(State(host): State<Host>) -> Response {
    let base = host.0.oauth.lock().await.base().to_owned();
    json_response(
        StatusCode::OK,
        json!({"resource":format!("{base}/mcp"),"authorization_servers":[base],
               "bearer_methods_supported":["header"]}),
    )
}

async fn server(State(host): State<Host>) -> Response {
    let base = host.0.oauth.lock().await.base().to_owned();
    json_response(
        StatusCode::OK,
        json!({
            "issuer": base,
            "authorization_endpoint": format!("{base}/authorize"),
            "token_endpoint": format!("{base}/token"),
            "response_types_supported": ["code"],
            "grant_types_supported": ["authorization_code", "refresh_token"],
            "code_challenge_methods_supported": ["S256"],
            "token_endpoint_auth_methods_supported": ["client_secret_post", "client_secret_basic"],
        }),
    )
}

fn page(status: StatusCode, refresh: bool, body: &str) -> Response {
    let refresh = if refresh {
        r#"<meta http-equiv="refresh" content="2">"#
    } else {
        ""
    };
    (
        status,
        [(header::CACHE_CONTROL, "no-store")],
        Html(format!(
            r#"<!doctype html><html lang="ko"><head><meta charset="utf-8"><meta name="viewport" content="width=device-width">{refresh}<title>Knowledge Local</title></head><body style="font-family:sans-serif;max-width:420px;margin:15vh auto;padding:0 20px;text-align:center">{body}</body></html>"#
        )),
    )
        .into_response()
}

async fn authorize(
    State(host): State<Host>,
    Query(query): Query<HashMap<String, String>>,
) -> Response {
    let get = |key: &str| query.get(key).cloned();
    let mut oauth = host.0.oauth.lock().await;
    oauth.expire();
    let client = oauth
        .saved
        .clients
        .iter()
        .find(|c| Some(&c.id) == query.get("client_id"))
        .cloned();
    // 등록한 주소와 정확히 같지 않으면 어느 곳으로도 이동시키지 않는다.
    let Some(client) = client.filter(|c| Some(&c.redirect_uri) == query.get("redirect_uri")) else {
        return page(
            StatusCode::BAD_REQUEST,
            false,
            "<h2>연결할 수 없습니다</h2><p>클라이언트 ID 또는 리디렉션 URI가 앱에 등록한 값과 다릅니다.</p>",
        );
    };
    if get("response_type").as_deref() != Some("code")
        || get("code_challenge").is_some()
            && get("code_challenge_method").as_deref() != Some("S256")
    {
        return page(
            StatusCode::BAD_REQUEST,
            false,
            "<h2>지원하지 않는 인증 요청입니다</h2>",
        );
    }
    if oauth.pending.len() >= PENDING_LIMIT {
        return page(
            StatusCode::TOO_MANY_REQUESTS,
            false,
            "<h2>대기 중인 요청이 너무 많습니다</h2>",
        );
    }
    let id = random();
    let verification = uuid::Uuid::new_v4().simple().to_string()[..6].to_uppercase();
    oauth.pending.insert(
        id.clone(),
        Pending {
            client_id: client.id,
            redirect_uri: client.redirect_uri,
            state: get("state"),
            challenge: get("code_challenge"),
            verification,
            created: Instant::now(),
            approved: None,
        },
    );
    Redirect::to(&format!("/authorize/wait?id={id}")).into_response()
}

fn encode_query(value: &str) -> String {
    value
        .bytes()
        .map(|b| {
            if b.is_ascii_alphanumeric() || b"-._~".contains(&b) {
                char::from(b).to_string()
            } else {
                format!("%{b:02X}")
            }
        })
        .collect()
}

async fn wait(State(host): State<Host>, Query(query): Query<HashMap<String, String>>) -> Response {
    let id = query.get("id").cloned().unwrap_or_default();
    let mut oauth = host.0.oauth.lock().await;
    oauth.expire();
    let Some(pending) = oauth.pending.get(&id) else {
        return page(
            StatusCode::NOT_FOUND,
            false,
            "<h2>요청이 만료되었습니다</h2><p>AI 앱에서 다시 연결해주세요.</p>",
        );
    };
    let Some(approved) = pending.approved else {
        return page(
            StatusCode::OK,
            true,
            &format!(
                "<h2>Knowledge Local 앱에서 승인해주세요</h2><p>앱에 표시된 확인 코드가 아래와 같은지 확인하세요.</p><p style=\"font-size:32px;letter-spacing:6px\"><b>{}</b></p>",
                pending.verification
            ),
        );
    };
    let Some(pending) = oauth.pending.remove(&id) else {
        return page(
            StatusCode::NOT_FOUND,
            false,
            "<h2>요청이 만료되었습니다</h2>",
        );
    };
    let mut answer = if approved {
        let code = random();
        oauth.codes.insert(
            code.clone(),
            Code {
                client_id: pending.client_id,
                redirect_uri: pending.redirect_uri.clone(),
                challenge: pending.challenge,
                created: Instant::now(),
            },
        );
        format!("code={code}")
    } else {
        "error=access_denied".into()
    };
    if let Some(state) = pending.state {
        answer = format!("{answer}&state={}", encode_query(&state));
    }
    let separator = if pending.redirect_uri.contains('?') {
        '&'
    } else {
        '?'
    };
    Redirect::to(&format!("{}{separator}{answer}", pending.redirect_uri)).into_response()
}

fn percent_decode(value: &str) -> String {
    let bytes = value.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'%'
            && let Some(byte) = value
                .get(i + 1..i + 3)
                .and_then(|hex| u8::from_str_radix(hex, 16).ok())
        {
            out.push(byte);
            i += 3;
        } else {
            out.push(if bytes[i] == b'+' { b' ' } else { bytes[i] });
            i += 1;
        }
    }
    String::from_utf8_lossy(&out).into_owned()
}

fn basic(headers: &HeaderMap) -> Option<(String, String)> {
    let value = headers.get(header::AUTHORIZATION)?.to_str().ok()?;
    let decoded = base64::engine::general_purpose::STANDARD
        .decode(value.strip_prefix("Basic ")?)
        .ok()?;
    let decoded = String::from_utf8(decoded).ok()?;
    let (id, secret) = decoded.split_once(':')?;
    Some((percent_decode(id), percent_decode(secret)))
}

fn failure(error: &str) -> Response {
    let status = if error == "invalid_client" {
        StatusCode::UNAUTHORIZED
    } else {
        StatusCode::BAD_REQUEST
    };
    json_response(status, json!({"error":error}))
}

async fn token(
    State(host): State<Host>,
    headers: HeaderMap,
    Form(form): Form<HashMap<String, String>>,
) -> Response {
    let field = |key: &str| form.get(key).map(String::as_str).unwrap_or_default();
    let (client_id, secret) = basic(&headers)
        .unwrap_or_else(|| (field("client_id").into(), field("client_secret").into()));
    let mut oauth = host.0.oauth.lock().await;
    oauth.expire();
    let secret_hash = hash(&secret);
    if !oauth.saved.clients.iter().any(|c| {
        c.id == client_id
            && bool::from(subtle::ConstantTimeEq::ct_eq(
                c.secret_hash.as_bytes(),
                secret_hash.as_bytes(),
            ))
    }) {
        return failure("invalid_client");
    }
    let time = now();
    match field("grant_type") {
        "authorization_code" => {
            let Some(code) = oauth.codes.remove(field("code")) else {
                return failure("invalid_grant");
            };
            if code.client_id != client_id
                || code.redirect_uri != field("redirect_uri")
                || code
                    .challenge
                    .is_some_and(|c| c != hash(field("code_verifier")))
            {
                return failure("invalid_grant");
            }
        }
        "refresh_token" => {
            let refresh = hash(field("refresh_token"));
            let Some(index) = oauth.saved.tokens.iter().position(|t| {
                t.client_id == client_id && t.refresh_hash == refresh && t.refresh_expires > time
            }) else {
                return failure("invalid_grant");
            };
            oauth.saved.tokens.remove(index);
        }
        _ => return failure("unsupported_grant_type"),
    }
    let (access, refresh) = (random(), random());
    oauth.saved.tokens.retain(|t| t.refresh_expires > time);
    oauth.saved.tokens.push(Token {
        client_id,
        access_hash: hash(&access),
        access_expires: time + ACCESS_SECONDS,
        refresh_hash: hash(&refresh),
        refresh_expires: time + REFRESH_SECONDS,
    });
    if oauth.save(&host.0.root).is_err() {
        return failure("server_error");
    }
    json_response(
        StatusCode::OK,
        json!({"access_token":access,"token_type":"Bearer","expires_in":ACCESS_SECONDS,"refresh_token":refresh}),
    )
}
