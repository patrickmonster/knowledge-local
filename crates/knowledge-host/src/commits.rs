//! Read commit metadata for the selected checkout, never a model-supplied path or command.
use super::*;
use std::process::Stdio;
use tokio::{io::AsyncReadExt, process::Command, time::timeout};

fn valid_branch(name: &str) -> bool {
    !name.is_empty()
        && name.len() <= 240
        && !name.starts_with('-')
        && !name.ends_with('.')
        && !name.contains("..")
        && !name.contains("@{")
        && name
            .split('/')
            .all(|s| !s.is_empty() && !s.starts_with('.') && !s.ends_with(".lock"))
        && !name
            .chars()
            .any(|c| c.is_control() || c.is_whitespace() || "~^:?*[\\".contains(c))
}

fn commit(sha: &str, date: &str, subject: &str) -> Result<Value> {
    ensure!(
        matches!(sha.len(), 40 | 64)
            && sha.bytes().all(|b| b.is_ascii_hexdigit())
            && !date.is_empty(),
        "커밋 정보를 읽을 수 없습니다"
    );
    Ok(
        json!({"sha":sha,"date":date,"subject":subject.lines().next().unwrap_or_default()
        .chars().filter(|c| !c.is_control()).collect::<String>()}),
    )
}

async fn local(path: &Path, branch: Option<&str>, page: u64, limit: u64) -> Result<Value> {
    let git = path.join(".git");
    ensure!(
        path.is_absolute()
            && path.canonicalize().ok().as_deref() == Some(path)
            && git.is_dir()
            && !git.is_symlink(),
        "등록한 프로젝트 폴더에서 Git 저장소를 찾을 수 없습니다"
    );
    let revision = branch.map_or_else(|| "HEAD".to_owned(), |b| format!("refs/heads/{b}"));
    let shallow = git.join("shallow").is_file();
    let mut cmd = Command::new("git");
    #[cfg(windows)]
    cmd.creation_flags(0x08000000);
    for key in std::env::vars_os().map(|(k, _)| k) {
        if key.to_string_lossy().starts_with("GIT_") {
            cmd.env_remove(key);
        }
    }
    // Keep Windows verbatim paths out of Git's argv. An explicit .git also prevents
    // Git from walking up into an unrelated parent repository.
    cmd.current_dir(dunce::simplified(path))
        .env("GIT_OPTIONAL_LOCKS", "0")
        .env("GIT_NO_LAZY_FETCH", "1")
        .env("GIT_ALLOW_PROTOCOL", "")
        .env("GIT_TERMINAL_PROMPT", "0")
        .args([
            "--no-pager",
            "-c",
            "core.fsmonitor=false",
            "--git-dir=.git",
            "log",
            "--no-show-signature",
            "--no-notes",
            "--no-patch",
            "-z",
            "--format=%H%x00%aI%x00%s",
        ])
        .arg(format!("--skip={}", (page - 1) * limit))
        .arg(format!("--max-count={}", limit + 1))
        .args(["--end-of-options", &revision, "--"])
        .stdin(Stdio::null())
        .stderr(Stdio::null())
        .stdout(Stdio::piped())
        .kill_on_drop(true);
    let mut child = cmd
        .spawn()
        .context("Git을 실행할 수 없습니다. Git 설치를 확인하세요")?;
    let mut bytes = Vec::new();
    let mut stdout = child.stdout.take().context("Git 출력 누락")?;
    (&mut stdout)
        .take(1024 * 1024 + 1)
        .read_to_end(&mut bytes)
        .await?;
    ensure!(
        bytes.len() <= 1024 * 1024,
        "Git 출력이 너무 큽니다. limit을 줄이세요"
    );
    ensure!(
        child.wait().await?.success(),
        "로컬 Git 이력 조회 실패. 브랜치 이름과 커밋 존재 여부를 확인하세요"
    );
    let output = String::from_utf8_lossy(&bytes);
    let mut fields = output.split_terminator('\0');
    let mut items = Vec::new();
    while let Some(sha) = fields.next() {
        items.push(commit(
            sha,
            fields.next().context("Git 날짜 누락")?,
            fields.next().context("Git 제목 누락")?,
        )?);
    }
    let next = (items.len() > limit as usize).then_some(page + 1);
    items.truncate(limit as usize);
    Ok(
        json!({"source":"local","branch":branch,"shallow":shallow,"page":page,"next_page":next,"items":items}),
    )
}

fn github_page(data: Value, branch: Option<&str>, page: u64, more: bool) -> Result<Value> {
    let mut items = Vec::new();
    for row in data.as_array().context("GitHub 커밋 목록 누락")? {
        let value = &row["commit"];
        items.push(commit(
            row["sha"].as_str().unwrap_or_default(),
            value["author"]["date"]
                .as_str()
                .or_else(|| value["committer"]["date"].as_str())
                .unwrap_or_default(),
            value["message"].as_str().unwrap_or_default(),
        )?);
    }
    let next = more.then_some(page + 1);
    Ok(json!({"source":"github","branch":branch,"page":page,"next_page":next,"items":items}))
}

fn repository(project: &Value) -> Option<String> {
    let github = |raw: &str| github::repo_name(raw).ok();
    if let Some(repo) = project["metadata"]["github_repository"]
        .as_str()
        .and_then(github)
        .or_else(|| {
            project["git_remote"]
                .as_str()
                .filter(|s| s.contains(':'))
                .and_then(github)
        })
    {
        return Some(repo);
    }
    // Never guess between several additional repositories.
    let mut candidates = project["repositories"]
        .as_array()?
        .iter()
        .filter_map(|v| v.as_str().and_then(github));
    let only = candidates.next()?;
    candidates.next().is_none().then_some(only)
}

impl Host {
    pub(super) async fn git_commits(&self, args: &Value) -> Result<Value> {
        let project = self
            .0
            .store
            .call("get_project", json!({"project_id":args["project_id"]}))
            .await?;
        let source = args["source"].as_str().unwrap_or("auto");
        let page = args["page"].as_u64().unwrap_or(1);
        let limit = args["limit"].as_u64().unwrap_or(20);
        let branch = args["branch"].as_str();
        ensure!(
            matches!(source, "local" | "github" | "auto")
                && (1..=10000).contains(&page)
                && (1..=30).contains(&limit)
                && branch.is_none_or(valid_branch),
            "저장소 유형, 브랜치 이름 또는 페이지 범위를 확인하세요"
        );
        let repo = repository(&project);
        if source != "github" {
            let path = Path::new(project["path"].as_str().context("프로젝트 경로 누락")?);
            let result = timeout(Duration::from_secs(10), local(path, branch, page, limit))
                .await
                .context("로컬 Git 조회 시간 초과")
                .and_then(|r| r);
            if result.is_ok() || source == "local" {
                return result;
            }
            if repo.is_none() {
                return result.map_err(|e| {
                    anyhow::anyhow!(
                        "{e}. GitHub로 조회하려면 프로젝트 개요에서 저장소를 연결하세요"
                    )
                });
            }
        }
        let repo = repo.context("프로젝트 개요에서 GitHub 저장소를 연결하세요")?;
        let branch = branch.or_else(|| project["git_branch"].as_str().filter(|s| valid_branch(s)));
        let mut url = format!("commits?per_page={limit}&page={page}");
        if let Some(name) = branch {
            url.push_str("&sha=");
            url.push_str(
                &url::form_urlencoded::byte_serialize(name.as_bytes()).collect::<String>(),
            );
        }
        let (data, more) =
            tokio::task::spawn_blocking(move || github::Client::new(repo).page(&url)).await??;
        github_page(data, branch, page, more)
    }
}

#[test]
fn github_history_uses_one_registered_repo_and_only_commit_metadata() -> Result<()> {
    let repos = json!(["github.com/test/one", "github.com/test/two"]);
    assert!(repository(&json!({"repositories":repos})).is_none());
    assert_eq!(
        repository(&json!({"repositories":[repos[0]]})).as_deref(),
        Some("test/one")
    );
    assert_eq!(
        repository(&json!({"repositories":repos,"git_remote":"git@github.com:Org/Main.git"}))
            .as_deref(),
        Some("org/main")
    );
    let sha = "a".repeat(40);
    let data = json!([{"sha":sha,"commit":{"author":{"date":"2026-12-30T10:00:00Z","email":"private"},"message":"subject\nprivate body"}}]);
    let result = github_page(data, Some("develop"), 1, true)?;
    assert_eq!(result["items"][0]["subject"], "subject");
    assert_eq!(result["next_page"], 2);
    assert!(!result.to_string().contains("private"));
    Ok(())
}
