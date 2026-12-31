//! Commands originate from the current provider call. Only the desktop can grant permission.
use super::*;
use anyhow::{Context, Result, ensure};
use knowledge_host::Host;

#[cfg(target_os = "macos")]
pub(super) const SHELL: &str = "zsh";
#[cfg(all(unix, not(target_os = "macos")))]
pub(super) const SHELL: &str = "sh";
#[cfg(windows)]
pub(super) const SHELL: &str = "PowerShell";

#[derive(PartialEq)]
struct Grant {
    project: String,
    chat: String,
    directory: PathBuf,
}

static GRANTS: Mutex<Vec<Grant>> = Mutex::new(Vec::new());

// This IPC can inspect or revoke, never create a grant.
pub fn terminal_access(args: &Value) -> Value {
    let mut grants = GRANTS.lock().unwrap();
    let matches = |g: &Grant| args["project_id"] == g.project && args["chat_id"] == g.chat;
    if args["revoke"] == true {
        grants.retain(|g| !matches(g));
    }
    json!(grants.iter().any(matches))
}

pub fn clear_terminal_access(op: &str, args: &Value) {
    GRANTS.lock().unwrap().retain(|g| match op {
        "delete_ai_chat" => args["id"] != g.chat,
        "delete_project" => args["project_id"] != g.project,
        "restore_backup" => false,
        _ => true,
    });
}

pub(super) async fn execute(
    session: &Session<'_>,
    host: &Host,
    project: &str,
    input: &Value,
    step: &mut Value,
) -> Result<Option<Value>> {
    let script = input["command"]
        .as_str()
        .filter(|s| !s.trim().is_empty() && s.len() <= 8192)
        .context("실행할 명령을 8192바이트 이내로 입력하세요")?;
    ensure!(
        input.as_object().is_some_and(|m| m.len() == 1)
            && !script
                .chars()
                .any(|c| (c.is_control() && !matches!(c, '\n' | '\t'))
                    || matches!(c, '\u{202a}'..='\u{202e}' | '\u{2066}'..='\u{2069}')),
        "터미널 명령에는 command 문자열만 사용할 수 있습니다. 숨겨진 제어 문자를 제거하세요"
    );
    let directory = host.chat_directory(project).await?;
    let key = session.chat.filter(|id| !id.is_empty()).map(|id| Grant {
        project: project.to_owned(),
        chat: id.to_owned(),
        directory: directory.clone(),
    });
    let display = host.chat_clean(project, json!(script)).await?;
    step["shell"] = json!(SHELL);
    step["command"] = json!(
        display
            .as_str()
            .unwrap_or_default()
            .chars()
            .take(250)
            .collect::<String>()
    );
    if !key
        .as_ref()
        .is_some_and(|k| GRANTS.lock().unwrap().contains(k))
    {
        let Some(answer) = expect_confirmation(session.request, step["index"].as_u64().unwrap())
        else {
            return Ok(None);
        };
        // The complete command and absolute path are only for the transient approval panel.
        let mut preview = step.clone();
        preview["status"] = json!("confirm");
        preview["preview"] =
            json!({"command":script,"directory":directory,"can_remember":key.is_some()});
        (session.send)(preview);
        let choice = match timeout(project::CONFIRM_WAIT, answer).await {
            Ok(Ok(approval)) if approval != Approval::Decline => approval,
            _ => return Ok(None),
        };
        ensure!(
            host.chat_directory(project).await? == directory,
            "프로젝트 폴더가 변경되었습니다"
        );
        if choice == Approval::Chat
            && let Some(key) = key
        {
            let mut grants = GRANTS.lock().unwrap();
            if !grants.contains(&key) {
                grants.push(key);
            }
        }
    }
    (session.send)(step.clone());
    let result = timeout(Duration::from_secs(120), run(&directory, script)).await
        .context("터미널 명령이 120초를 초과해 중단했습니다. 이미 실행한 변경 사항은 남아 있을 수 있습니다")??;
    let result = host.chat_clean(project, result).await?;
    step["exit_code"] = result["exit_code"].clone();
    let output = format!(
        "{}{}{}",
        result["stdout"].as_str().unwrap_or_default(),
        if result["stdout"] != "" && result["stderr"] != "" {
            "\n"
        } else {
            ""
        },
        result["stderr"].as_str().unwrap_or_default()
    );
    step["output"] = json!(output.chars().take(300).collect::<String>());
    step["truncated"] = json!(result["truncated"] == true || output.chars().nth(300).is_some());
    Ok(Some(result))
}

#[cfg(unix)]
fn shell(script: &str) -> Command {
    #[cfg(target_os = "macos")]
    let mut command = Command::new("/bin/zsh");
    #[cfg(not(target_os = "macos"))]
    let mut command = Command::new("/bin/sh");
    #[cfg(target_os = "macos")]
    command.arg("-f");
    command.args(["-c", script]).process_group(0);
    command
}

#[cfg(windows)]
fn shell(script: &str) -> Command {
    use base64::{Engine as _, engine::general_purpose::STANDARD};
    let system = PathBuf::from(env::var_os("SystemRoot").unwrap_or_else(|| r"C:\Windows".into()));
    let mut command = Command::new(system.join(r"System32\WindowsPowerShell\v1.0\powershell.exe"));
    let program = format!(
        "[Console]::OutputEncoding = [Text.UTF8Encoding]::new($false)\n$OutputEncoding = [Console]::OutputEncoding\n{script}\nif (!$?) {{ if ($LASTEXITCODE) {{exit $LASTEXITCODE}} else {{exit 1}} }}"
    );
    let encoded = STANDARD.encode(
        program
            .encode_utf16()
            .flat_map(u16::to_le_bytes)
            .collect::<Vec<_>>(),
    );
    command.creation_flags(0x08000000).args([
        "-NoLogo",
        "-NoProfile",
        "-NonInteractive",
        "-EncodedCommand",
        &encoded,
    ]);
    command
}

// Dropping the request on cancel or timeout also stops pipeline children.
#[cfg(unix)]
struct Group(i32);
#[cfg(unix)]
impl Drop for Group {
    fn drop(&mut self) {
        // SAFETY: the shell was started as the leader of its own process group.
        unsafe {
            libc::killpg(self.0, libc::SIGKILL);
        }
    }
}

#[cfg(windows)]
fn job(child: &tokio::process::Child) -> Result<std::os::windows::io::OwnedHandle> {
    use std::os::windows::io::{AsRawHandle, FromRawHandle, OwnedHandle};
    use windows_sys::Win32::System::JobObjects::*;
    // SAFETY: unnamed job owned here, valid borrowed child handle and correctly sized limits.
    unsafe {
        let handle = CreateJobObjectW(std::ptr::null(), std::ptr::null());
        ensure!(!handle.is_null(), "명령 실행 그룹 생성 실패");
        let job = OwnedHandle::from_raw_handle(handle);
        let mut limits = JOBOBJECT_EXTENDED_LIMIT_INFORMATION::default();
        limits.BasicLimitInformation.LimitFlags = JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE;
        ensure!(
            SetInformationJobObject(
                job.as_raw_handle(),
                JobObjectExtendedLimitInformation,
                (&limits as *const JOBOBJECT_EXTENDED_LIMIT_INFORMATION).cast(),
                std::mem::size_of_val(&limits) as u32
            ) != 0
                && AssignProcessToJobObject(
                    job.as_raw_handle(),
                    child.raw_handle().context("프로세스 누락")?
                ) != 0,
            "명령 실행 그룹 설정 실패"
        );
        Ok(job)
    }
}

async fn capture(mut stream: impl tokio::io::AsyncRead + Unpin) -> std::io::Result<(String, bool)> {
    const LIMIT: usize = 48 * 1024;
    let mut buffer = [0; 8192];
    let mut bytes = Vec::new();
    let mut truncated = false;
    loop {
        let n = stream.read(&mut buffer).await?;
        if n == 0 {
            break;
        }
        let keep = n.min(LIMIT - bytes.len());
        bytes.extend_from_slice(&buffer[..keep]);
        truncated |= keep < n;
    }
    Ok((String::from_utf8_lossy(&bytes).into_owned(), truncated))
}

async fn run(directory: &Path, script: &str) -> Result<Value> {
    let mut cmd = shell(script);
    let mut dirs = cli_dirs();
    if let Some(home) = env::home_dir() {
        dirs.push(home.join(".cargo/bin"));
    }
    #[cfg(windows)]
    if let Some(root) = env::var_os("ProgramFiles").map(PathBuf::from) {
        dirs.extend([root.join("Git/cmd"), root.join("GitHub CLI")]);
    }
    if let Ok(path) = env::join_paths(dirs) {
        cmd.env("PATH", path);
    }
    let mut child = cmd
        .current_dir(dunce::simplified(directory))
        .kill_on_drop(true)
        .env("NO_COLOR", "1")
        .env("GIT_TERMINAL_PROMPT", "0")
        .env("GH_PROMPT_DISABLED", "1")
        .env("GIT_PAGER", "cat")
        .env("GH_PAGER", "")
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .context("터미널을 실행하지 못했습니다")?;
    #[cfg(unix)]
    let _group = Group(child.id().context("프로세스 누락")? as i32);
    #[cfg(windows)]
    let _group = job(&child)?;
    let stdout = child.stdout.take().context("표준 출력 누락")?;
    let stderr = child.stderr.take().context("표준 오류 누락")?;
    let ((out, a), (err, b), status) =
        tokio::try_join!(capture(stdout), capture(stderr), child.wait())?;
    Ok(json!({"stdout":out,"stderr":err,"exit_code":status.code(),"truncated":a||b}))
}

#[cfg(test)]
mod tests {
    use super::*;
    use knowledge_host::chat_tools::TERMINAL;
    use std::sync::atomic::{AtomicUsize, Ordering};

    #[tokio::test]
    async fn approved_terminal_git_log_supplies_work_history() -> Result<()> {
        let temp = tempfile::tempdir()?;
        let root = temp.path();
        let repo = root.join("한글 프로젝트");
        std::fs::create_dir(&repo)?;
        for args in [
            &["init", "-b", "develop"][..],
            &[
                "-c",
                "user.name=Sample",
                "-c",
                "user.email=test@example.org",
                "commit",
                "--no-gpg-sign",
                "--allow-empty",
                "-m",
                "Terminal fixture",
            ],
        ] {
            let out = std::process::Command::new("git")
                .current_dir(&repo)
                .args(args)
                .output()?;
            assert!(
                out.status.success(),
                "{}",
                String::from_utf8_lossy(&out.stderr)
            );
        }

        let host = Host::open(root.join("data"), root.join("resources"), root.join("mcp"))?;
        let project = host.register(repo).await?;
        let request = "terminal-git-history";
        let (_guard, _cancel) = register(request).unwrap();
        let command = "git --no-pager log develop -1 --format='%H|%aI|%s' --";
        let approvals = AtomicUsize::new(0);
        let session = Session {
            host: Some(&host),
            project: project["id"].as_str(),
            chat: Some("git-history"),
            request,
            searches: Default::default(),
            activities: Mutex::new(Vec::new()),
            send: &|event| {
                if event["status"] == "confirm" {
                    assert_eq!(event["preview"]["command"], command);
                    assert_eq!(event["preview"]["directory"], project["path"]);
                    approvals.fetch_add(1, Ordering::Relaxed);
                    assert_eq!(
                        confirm(&json!({"request":request,"index":event["index"],"approve":true})),
                        true
                    );
                }
            },
        };
        async fn call(session: &Session<'_>, tool: &str, args: &Value) -> Result<Value> {
            let (ok, reply) = session.call(tool, args).await;
            assert!(ok, "{tool}: {reply}");
            Ok(serde_json::from_str(&reply)?)
        }
        let result = call(&session, TERMINAL, &json!({"command":command})).await?;
        assert_eq!(approvals.load(Ordering::Relaxed), 1);
        assert_eq!(result["exit_code"], 0);
        assert_eq!(result["truncated"], false);
        let output = result["stdout"].as_str().unwrap().trim_end();
        let (sha, rest) = output.split_once('|').context("missing commit hash")?;
        let (date, title) = rest.split_once('|').context("missing commit date")?;
        assert!(matches!(sha.len(), 40 | 64) && sha.bytes().all(|c| c.is_ascii_hexdigit()));
        assert!(date.contains('T'));
        assert_eq!(title, "Terminal fixture");

        let start = json!({"request_key":format!("git-{sha}"),"title":title,"branch":"develop"});
        let task = call(&session, "start_task", &start).await?;
        let done = call(
            &session,
            "finish_task",
            &json!({"id":task["id"],"body":format!("{date} {sha}")}),
        )
        .await?;
        assert_eq!(done["status"], "completed");
        call(&session, "start_task", &start).await?;
        let tasks = call(&session, "list_task_runs", &json!({})).await?;
        assert_eq!(tasks["items"].as_array().unwrap().len(), 1);
        assert!(tasks.to_string().contains(sha));
        Ok(())
    }

    #[tokio::test]
    async fn approval_is_bound_to_chat_and_project_across_requests() -> Result<()> {
        let tmp = tempfile::tempdir()?;
        let root = tmp.path();
        let host = Host::open(root.join("data"), root.join("resources"), root.join("mcp"))?;
        let folder = root.join("sample project");
        std::fs::create_dir(&folder)?;
        std::fs::write(
            folder.join("sample.txt"),
            "Alpha\npassword=private-123456789\n",
        )?;
        let project = host.register(folder.clone()).await?;
        let id = project["id"].as_str().unwrap();
        let scope = json!({"project_id":id,"chat_id":"chat-a"});
        #[cfg(unix)]
        let input = json!({"command":"cat sample.txt | cat"});
        #[cfg(windows)]
        let input = json!({"command":"cat sample.txt | Select-Object -First 2"});
        assert!(host.chat_call(id, TERMINAL, &input).await.is_err());
        assert!(
            host.tool(
                TERMINAL,
                json!({"project_id":id,"command":"cat sample.txt"})
            )
            .await
            .is_err()
        );
        let prompts = AtomicUsize::new(0);
        for (request, chat, allow, remember, expected) in [
            ("term-deny", "chat-a", false, false, 1),
            ("term-once", "chat-a", true, false, 2),
            ("term-chat", "chat-a", true, true, 3),
            ("term-again", "chat-a", true, false, 3),
            ("term-other", "chat-b", false, false, 4),
            ("term-revoke", "chat-a", false, false, 5),
        ] {
            let (_guard, _cancel) = register(request).unwrap();
            let session = Session {
                host: Some(&host),
                project: Some(id),
                chat: Some(chat),
                request,
                searches: Default::default(),
                activities: Mutex::new(Vec::new()),
                send: &|event| {
                    if event["status"] == "confirm" {
                        prompts.fetch_add(1, Ordering::Relaxed);
                        assert_eq!(event["preview"]["command"], input["command"]);
                        assert_eq!(event["preview"]["directory"], project["path"]);
                        assert_eq!(
                            confirm(&json!({"request":request,"index":99,"approve":true})),
                            false
                        );
                        assert_eq!(
                            confirm(
                                &json!({"request":request,"index":event["index"],"approve":allow,"allow_chat":remember})
                            ),
                            true
                        );
                    }
                },
            };
            assert!(
                session
                    .tools()
                    .as_array()
                    .unwrap()
                    .iter()
                    .any(|spec| spec["name"] == TERMINAL)
            );
            let (ok, text) = session.call(TERMINAL, &input).await;
            assert_eq!(ok, allow, "{text}");
            assert_eq!(prompts.load(Ordering::Relaxed), expected);
            if allow {
                assert!(
                    text.contains("Alpha") && !text.contains("private-"),
                    "{text}"
                );
                assert_eq!(serde_json::from_str::<Value>(&text)?["exit_code"], 0);
            }
            let steps = session.activities.lock().unwrap().clone();
            assert!(steps[0].get("preview").is_none());
            assert!(!steps[0].to_string().contains("private-"));
            if remember {
                assert_eq!(terminal_access(&scope), true);
                assert_eq!(
                    terminal_access(&json!({"project_id":"different","chat_id":chat})),
                    false
                );
                assert!(
                    !session
                        .call(TERMINAL, &json!({"command":"exit 0","cwd":".."}))
                        .await
                        .0
                );
                let (success, result) = session.call(TERMINAL, &json!({"command":"exit 7"})).await;
                assert!(!success);
                assert_eq!(serde_json::from_str::<Value>(&result)?["exit_code"], 7);
                assert_eq!(prompts.load(Ordering::Relaxed), expected);
            }
            if chat == "chat-b" {
                assert_eq!(
                    terminal_access(&json!({"project_id":id,"chat_id":"chat-a","revoke":true})),
                    false
                );
            }
        }
        assert_eq!(terminal_access(&scope), false);
        Ok(())
    }

    #[cfg(unix)]
    #[tokio::test]
    async fn shell_runs_pipelines_and_cancels_children() -> Result<()> {
        let tmp = tempfile::tempdir()?;
        let dir = tmp.path();
        let result = run(
            dir,
            "printf 'hello' > sample; cat sample | tr a-z A-Z; printf 'warning' >&2",
        )
        .await?;
        assert_eq!(result["stdout"], "HELLO");
        assert_eq!(result["stderr"], "warning");
        let result = run(dir, "head -c 90000 /dev/zero | tr '\\0' x").await?;
        assert_eq!(result["truncated"], true);
        assert_eq!(result["stdout"].as_str().unwrap().len(), 48 * 1024);
        let command = run(
            dir,
            "(sleep 0.4; touch should-not-run) & touch started; wait",
        );
        assert!(timeout(Duration::from_millis(200), command).await.is_err());
        assert!(dir.join("started").exists());
        tokio::time::sleep(Duration::from_millis(350)).await;
        assert!(!dir.join("should-not-run").exists());
        Ok(())
    }

    #[tokio::test]
    #[ignore = "requires installed gh and git"]
    async fn installed_git_and_gh() -> Result<()> {
        let tmp = tempfile::tempdir()?;
        for cmd in ["git --version", "gh --version"] {
            let result = run(tmp.path(), cmd).await?;
            assert_eq!(result["exit_code"], 0, "{result}");
            assert!(result["stdout"].as_str().unwrap().contains("version"));
        }
        Ok(())
    }
}
