use super::*;
use knowledge_store::repository_key;
use ureq::tls::{TlsConfig, TlsProvider};

pub(super) fn repo_name(raw: &str) -> Result<String> {
    let key = repository_key(raw).context("GitHub 저장소 주소를 확인하세요")?;
    let repo = key
        .strip_prefix("github.com/")
        .context("github.com 저장소만 지원합니다")?;
    ensure!(
        repo.matches('/').count() == 1,
        "owner/repository 형식이 필요합니다"
    );
    Ok(repo.into())
}

fn pull_number(repo: &str, url: &str) -> Option<u64> {
    url.to_ascii_lowercase()
        .trim_end_matches('/')
        .strip_prefix(&format!("https://github.com/{repo}/pull/"))?
        .parse()
        .ok()
}

pub(super) struct Client {
    http: ureq::Agent,
    token: Option<String>,
    repo: String,
}
impl Client {
    pub(super) fn new(repo: String) -> Self {
        // gh owns credential storage. Keep its token in memory for this refresh only.
        let mut candidates = vec![PathBuf::from("gh")];
        #[cfg(target_os = "macos")]
        candidates.extend([
            PathBuf::from("/opt/homebrew/bin/gh"),
            PathBuf::from("/usr/local/bin/gh"),
        ]);
        #[cfg(unix)]
        if let Some(dirs) = directories::BaseDirs::new() {
            candidates.push(dirs.home_dir().join(".local/bin/gh"));
        }
        #[cfg(windows)]
        candidates.push(PathBuf::from(r"C:\Program Files\GitHub CLI\gh.exe"));
        let token = candidates.into_iter().find_map(|exe| {
            let mut cmd = std::process::Command::new(exe);
            #[cfg(windows)]
            {
                use std::os::windows::process::CommandExt;
                cmd.creation_flags(0x08000000);
            }
            let output = cmd
                .args(["auth", "token", "--hostname", "github.com"])
                .output()
                .ok()?;
            if !output.status.success() {
                return None;
            }
            Some(String::from_utf8(output.stdout).ok()?.trim().to_owned())
        });
        let http = ureq::config::Config::builder()
            .tls_config(
                TlsConfig::builder()
                    .provider(TlsProvider::NativeTls)
                    .root_certs(ureq::tls::RootCerts::PlatformVerifier)
                    .build(),
            )
            .max_redirects(0)
            .timeout_global(Some(Duration::from_secs(20)))
            .build()
            .new_agent();
        Self { http, token, repo }
    }
    fn get(&self, suffix: &str) -> Result<Value> {
        Ok(self.page(suffix)?.0)
    }
    pub(super) fn page(&self, suffix: &str) -> Result<(Value, bool)> {
        let mut request = self
            .http
            .get(format!(
                "https://api.github.com/repos/{}/{}",
                self.repo, suffix
            ))
            .header("User-Agent", "Knowledge-Local")
            .header("Accept", "application/vnd.github+json");
        if let Some(token) = &self.token {
            request = request.header("Authorization", format!("Bearer {token}"));
        }
        let mut response = request.call().map_err(|e| match e {
            ureq::Error::StatusCode(status) => {
                anyhow::anyhow!("GitHub HTTP {status} · 저장소 접근 권한과 gh 로그인을 확인하세요")
            }
            _ => anyhow::anyhow!("GitHub 연결에 실패했습니다"),
        })?;
        ensure!(
            response.status().is_success(),
            "GitHub 저장소 주소를 확인하세요"
        );
        let more = response
            .headers()
            .get("link")
            .and_then(|v| v.to_str().ok())
            .is_some_and(|links| links.contains("rel=\"next\""));
        let data = response
            .body_mut()
            .with_config()
            .limit(16 * 1024 * 1024)
            .read_to_vec()?;
        Ok((serde_json::from_slice(&data)?, more))
    }
    fn deployment(&self, sha: &str) -> Result<bool> {
        ensure!(
            sha.len() == 40 && sha.bytes().all(|b| b.is_ascii_hexdigit()),
            "커밋 누락"
        );
        let deployments = self.get(&format!("deployments?sha={sha}&per_page=10"))?;
        for deployment in deployments.as_array().into_iter().flatten() {
            if deployment["production_environment"] != true
                && !deployment["environment"]
                    .as_str()
                    .is_some_and(|e| e.eq_ignore_ascii_case("production"))
            {
                continue;
            }
            if let Some(id) = deployment["id"].as_u64() {
                let statuses = self.get(&format!("deployments/{id}/statuses?per_page=1"))?;
                if statuses[0]["state"] == "success" {
                    return Ok(true);
                }
            }
        }
        Ok(false)
    }
    fn state(&self, number: u64) -> Result<&'static str> {
        let pr = self.get(&format!("pulls/{number}"))?;
        if pr["merged"] == true {
            if let Some(sha) = pr["merge_commit_sha"].as_str()
                && self.deployment(sha).unwrap_or(false)
            {
                return Ok("deployed");
            }
            Ok("merged")
        } else if pr["state"] == "closed" {
            Ok("closed")
        } else {
            Ok("open")
        }
    }
}

impl Host {
    async fn reconcile_pr_releases(&self, project_id: &Value) -> Result<u64> {
        self.0
            .store
            .call("reconcile_pr_releases", json!({"project_id":project_id}))
            .await?
            .as_u64()
            .context("Release update count missing")
    }

    pub(super) async fn github(&self, op: &str, args: Value) -> Result<Value> {
        let _guard = self
            .0
            .github_refresh
            .try_lock()
            .context("GitHub 상태를 확인하는 중입니다")?;
        let id = &args["project_id"];
        let project = self
            .0
            .store
            .call("get_project", json!({"project_id":id}))
            .await?;
        let repo = project["metadata"]["github_repository"]
            .as_str()
            .context("프로젝트 개요에서 GitHub 저장소를 연결하세요")?;
        let repo = repo_name(repo)?;
        let import = op == "import_github_issues";
        let prs = if import {
            json!([])
        } else {
            self.0
                .store
                .call("list_tracked_prs", json!({"project_id":id}))
                .await?
        };
        let page = args["page"].as_u64().unwrap_or(1).clamp(1, 10000);
        let mut pending = Vec::new();
        for pr in prs.as_array().into_iter().flatten() {
            if matches!(pr["state"].as_str(), Some("closed" | "deployed")) {
                continue;
            }
            if let Some(number) = pr["url"].as_str().and_then(|url| pull_number(&repo, url)) {
                pending.push((number, pr.clone()));
            }
        }
        if !import && pending.is_empty() {
            let updated = self.reconcile_pr_releases(id).await?;
            if updated > 0 {
                self.0.changes.fetch_add(1, Ordering::Relaxed);
            }
            return Ok(json!({"checked":0,"updated":updated,"failed":0}));
        }
        // Rotate long queues so inactive merges do not monopolize API calls.
        if pending.len() > 20 {
            let minute = std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)?
                .as_secs()
                / 600;
            let offset = (minute as usize * 20) % pending.len();
            pending.rotate_left(offset);
            pending.truncate(20);
        }
        let expected = repo.clone();
        let response = tokio::task::spawn_blocking(move || -> Result<Value> {
            let client = Client::new(repo);
            if import {
                return client.get(&format!("issues?state=all&per_page=100&page={page}"));
            }
            let mut results = Vec::new();
            for (number, pr) in pending {
                results.push(json!({"record":pr,"state":client.state(number).ok()}));
            }
            Ok(Value::Array(results))
        })
        .await??;
        let current = self
            .0
            .store
            .call("get_project", json!({"project_id":id}))
            .await?;
        ensure!(
            current["metadata"]["github_repository"] == expected,
            "GitHub 연결이 변경되었습니다"
        );
        let result = if import {
            self.0
                .store
                .call(
                    "ingest_github_issues",
                    json!({"project_id":id,"items":response}),
                )
                .await?
        } else {
            let mut updated = 0;
            let mut failed = 0;
            let items = response.as_array().context("PR 상태 누락")?;
            for item in items {
                let record = &item["record"];
                if item["state"].is_null() {
                    failed += 1;
                    continue;
                }
                if item["state"] == record["state"] {
                    continue;
                }
                self.0
                    .store
                    .call(
                        "record_pr_status",
                        json!({"project_id":id,"task_id":record["task_id"],
                    "session_id":record["session_id"],"url":record["url"],"state":item["state"]}),
                    )
                    .await?;
                updated += 1;
            }
            updated += self.reconcile_pr_releases(id).await?;
            json!({"checked":items.len(),"updated":updated,"failed":failed})
        };
        if result["updated"].as_u64().unwrap_or(0) + result["created"].as_u64().unwrap_or(0) > 0 {
            self.schedule(id).await;
            self.0.changes.fetch_add(1, Ordering::Relaxed);
        }
        Ok(result)
    }
}

pub(super) fn start(host: &Host) {
    let weak = Arc::downgrade(&host.0);
    tokio::spawn(async move {
        loop {
            tokio::time::sleep(Duration::from_secs(600)).await;
            let Some(inner) = weak.upgrade() else { return };
            let host = Host(inner);
            if let Ok(projects) = host.projects().await {
                for project in projects {
                    if project["metadata"]["github_repository"].is_string() {
                        let _ = host
                            .github(
                                "check_task_deployments",
                                json!({"project_id":project["id"]}),
                            )
                            .await;
                    }
                }
            }
        }
    });
}

#[test]
fn only_pulls_in_the_selected_repository() {
    assert_eq!(
        repo_name("git@github.com:Org/Repo.git").unwrap(),
        "org/repo"
    );
    assert_eq!(
        pull_number("org/repo", "https://github.com/Org/Repo/pull/123"),
        Some(123)
    );
    assert_eq!(
        pull_number("org/repo", "https://github.com/Org/Other/pull/123"),
        None
    );
    assert!(repo_name("https://other.example/org/repo").is_err());
}
