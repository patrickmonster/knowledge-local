use anyhow::Result;
use knowledge_host::Host;
use serde_json::json;

#[tokio::test]
async fn chat_scopes_live_evidence_and_filters_private_values() -> Result<()> {
    let temp = tempfile::tempdir()?;
    let root = temp.path();
    let host = Host::open(root.join("data"), root.join("resources"), root.join("mcp"))?;
    let app = root.join("selfie");
    let other = root.join("unrelated");
    std::fs::create_dir_all(&app)?;
    std::fs::create_dir_all(&other)?;
    std::fs::write(app.join("main.rs"), "fn camera_ready() { }")?;
    std::fs::write(app.join(".env"), "password=hidden-1234567")?;
    let project = host.register(app).await?["id"].clone();
    let outside = host.register(other).await?["id"].clone();
    host.dispatch("create_document",json!({"project_id":project,"title":"Camera","body":"camera_ready uses local frames. password=private-123456789"})).await?;
    host.dispatch(
        "create_document",
        json!({"project_id":outside,"title":"Camera","body":"camera_ready forbidden content"}),
    )
    .await?;
    let id = project.as_str().unwrap();
    let context = host.chat_context(id, "프로젝트 우선 확인해줘").await?;
    assert_eq!(context["name"], "selfie");
    let data = context.to_string();
    assert!(
        data.contains("main.rs") && data.contains("camera_ready") && data.contains("local frames"),
        "{data}"
    );
    for private in [
        "forbidden",
        "hidden-",
        "private-",
        ".env",
        root.to_str().unwrap(),
    ] {
        assert!(!data.contains(private), "{private}");
    }
    assert!(host.chat_context("unknown", "ask").await.is_err());
    Ok(())
}

#[tokio::test]
async fn skill_packages_are_chat_data_and_do_not_register_skills() -> Result<()> {
    use knowledge_host::chat::attachments;
    use std::io::Write;
    use zip::{ZipWriter, write::SimpleFileOptions};
    let dir = tempfile::tempdir()?;
    let root = dir.path();
    let host = Host::open(root.join("data"), root.join("resources"), root.join("mcp"))?;
    let path = root.join("project");
    std::fs::create_dir(&path)?;
    let id = host.register(path).await?["id"]
        .as_str()
        .unwrap()
        .to_owned();
    let package = root.join("업로드.skill");
    let mut bundle = ZipWriter::new(std::fs::File::create(&package)?);
    let body = format!(
        "---\r\nname: 'release-check'\r\ndescription: 배포 전 확인\r\ntrigger: 배포\r\n---\r\n# 배포 확인\n{}\n끝까지",
        "내용".repeat(9000)
    );
    for (path, content) in [
        ("../SKILL.md", "skip"),
        ("release/scripts/install.sh", "echo hello"),
        ("release/SKILL.md", &body),
        ("release/references/guide.md", "설명서"),
        ("release/templates/example.json", "{\"sample\":true}"),
    ] {
        bundle.start_file(path, SimpleFileOptions::default())?;
        bundle.write_all(content.as_bytes())?;
    }
    bundle.finish()?;
    let mut files = attachments(&package)?;
    assert_eq!(files.len(), 5);
    assert!(files[0]["error"].is_string());
    assert_eq!(
        files[1]["title"],
        "업로드.skill · release/scripts/install.sh"
    );
    assert_eq!(files[1]["text"], "echo hello");
    assert_eq!(files[3]["text"], "설명서");
    assert_eq!(files[4]["text"], "{\"sample\":true}");
    let file = files.remove(2);
    assert_eq!(file["title"], "업로드.skill · release/SKILL.md");
    assert_eq!(file["text"], body);
    assert_eq!(
        host.chat_tool(&id, "list_skills", &json!({})).await?,
        json!([])
    );
    let chat = json!({"id":uuid::Uuid::new_v4().to_string(),"request":uuid::Uuid::new_v4().to_string(),"project_id":id,
        "provider":"codex","question":"이 스킬을 프로젝트에 맞게 어떻게 수정할까?","answer":"응답","excerpts":vec![file;8]});
    host.dispatch("save_ai_turn", chat.clone()).await?;
    let turns = host.dispatch("get_ai_chat", chat).await?;
    assert_eq!(turns[0]["excerpts"][7]["text"], body);
    assert_eq!(
        host.chat_tool(&id, "list_skills", &json!({})).await?,
        json!([])
    );
    Ok(())
}

#[tokio::test]
async fn explicit_skill_import_survives_chat_deletion_and_stays_in_its_project() -> Result<()> {
    use std::io::Write;
    let temp = tempfile::tempdir()?;
    let root = temp.path();
    let host = Host::open(root.join("data"), root.join("resources"), root.join("mcp"))?;
    let path = root.join("project");
    let other = root.join("other");
    std::fs::create_dir(&path)?;
    std::fs::create_dir(&other)?;
    let id = host.register(path).await?["id"]
        .as_str()
        .unwrap()
        .to_owned();
    let other_id = host.register(other).await?["id"].clone();
    let package = root.join("bug-bash.zip");
    let body = "---\nname: bug-bash\ndescription: 전체 점검\ntrigger: 버그 점검\n---\n# Bug Bash\n문제를 재현하세요.";
    let mut archive = zip::ZipWriter::new(std::fs::File::create(&package)?);
    archive.start_file(
        "bug-bash/SKILL.md",
        zip::write::SimpleFileOptions::default(),
    )?;
    archive.write_all(body.as_bytes())?;
    archive.finish()?;
    let files = knowledge_host::chat::attachments(&package)?;
    let chat = json!({"id":uuid::Uuid::new_v4().to_string(),"request":uuid::Uuid::new_v4().to_string(),"project_id":id,
        "provider":"codex","question":"이거 스킬로 적용해줘","answer":"등록 권한 없음","excerpts":files});
    host.dispatch("save_ai_turn", chat.clone()).await?;
    let turns = host.dispatch("get_ai_chat", chat.clone()).await?;
    let file = &turns[0]["excerpts"][0];
    assert_eq!(file["title"], "bug-bash.zip · bug-bash/SKILL.md");
    assert_eq!(file["file"], true);
    let import = json!({
        "project_id":id,"kind":"skill","title":"bug-bash","status":"active",
        "body":file["text"],"require_unique_title":true,
        "metadata":{"description":"전체 점검","trigger":"버그 점검"}
    });
    assert!(host.chat_tool(&id, "save_entry", &import).await.is_err());
    let saved = host.dispatch("save_entry", import.clone()).await?;
    assert!(saved["metadata"].get("require_unique_title").is_none());
    assert!(host.dispatch("save_entry", import).await.is_err());
    host.dispatch("delete_ai_chat", chat).await?;
    assert_eq!(
        host.chat_tool(other_id.as_str().unwrap(), "list_skills", &json!({}))
            .await?,
        json!([])
    );
    let library = host
        .dispatch("list_entries", json!({"project_id":id,"kind":"skill"}))
        .await?;
    assert_eq!(library, json!([saved]));
    let catalog = host.chat_tool(&id, "list_skills", &json!({})).await?;
    assert_eq!(catalog[0]["trigger"], "버그 점검");
    assert_eq!(catalog[0]["body"], "전체 점검");
    let guide = host
        .chat_tool(&id, "get_skill", &json!({"id":saved["id"]}))
        .await?;
    assert_eq!(guide[0]["body"], body);
    Ok(())
}

#[test]
fn selected_text_is_not_clipped_or_rejected_over_eight_mib() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let big = dir.path().join("large.txt");
    let contents = "a".repeat(8 * 1024 * 1024 + 1);
    std::fs::write(&big, &contents)?;
    assert_eq!(
        knowledge_host::chat::attachments(&big)?[0]["text"],
        contents
    );
    Ok(())
}

#[test]
fn ordinary_zip_keeps_nested_files_without_skill_metadata() -> Result<()> {
    use base64::{Engine as _, engine::general_purpose::STANDARD};
    use std::io::{Cursor, Write};
    use zip::{ZipWriter, write::SimpleFileOptions};
    fn archive(items: &[(&str, &[u8])]) -> Result<Vec<u8>> {
        let mut zip = ZipWriter::new(Cursor::new(Vec::new()));
        for &(name, data) in items {
            zip.start_file(name, SimpleFileOptions::default())?;
            zip.write_all(data)?;
        }
        Ok(zip.finish()?.into_inner())
    }
    let nested = archive(&[("src/main.rs", b"fn main() {}")])?;
    let dir = tempfile::tempdir()?;
    let path = dir.path().join("project.ZIP");
    let image = b"\x89PNG\r\n\x1a\n";
    let bytes = archive(&[
        ("nested.zip", &nested),
        ("assets/pic.png", image),
        (".config", b"hello"),
        ("data.bin", &[0, 255, 1]),
        ("empty.txt", b""),
        ("broken.zip", b"bad archive"),
        ("tools/runner", b"#!/bin/sh\necho ok"),
        (r"docs\guide\readme.txt", b"guide"),
    ])?;
    std::fs::write(&path, &bytes)?;
    let files = knowledge_host::chat::attachments(&path)?;
    assert_eq!(
        knowledge_host::chat::pasted_attachments("project.ZIP", &STANDARD.encode(&bytes))?,
        files
    );
    let entry = |key: &str| files.iter().find(|f| f["title"] == key).unwrap();
    assert_eq!(files.len(), 8);
    assert_eq!(
        entry("project.ZIP · docs/guide/readme.txt")["text"],
        "guide"
    );
    assert_eq!(
        entry("project.ZIP · nested.zip · src/main.rs")["text"],
        "fn main() {}"
    );
    assert_eq!(
        entry("project.ZIP · assets/pic.png")["image_base64"],
        "iVBORw0KGgo="
    );
    assert_eq!(entry("project.ZIP · data.bin")["binary_base64"], "AP8B");
    assert_eq!(entry("project.ZIP · empty.txt")["text"], "");
    assert_eq!(entry("project.ZIP · .config")["text"], "hello");
    assert_eq!(
        entry("project.ZIP · tools/runner")["text"],
        "#!/bin/sh\necho ok"
    );
    assert!(files.iter().any(|f| {
        f["error"]
            .as_str()
            .is_some_and(|e| e.contains("broken.zip"))
    }));
    assert!(!dir.path().join("tools").exists());
    Ok(())
}

#[tokio::test]
async fn chat_tools_edit_every_menu_only_in_the_selected_project() -> Result<()> {
    use knowledge_host::chat_tools::{chat_tools, is_allowed, is_delete};
    let temp = tempfile::tempdir()?;
    let root = temp.path();
    let host = Host::open(root.join("data"), root.join("resources"), root.join("mcp"))?;
    let mut ids = Vec::new();
    for name in ["project", "other"] {
        let path = root.join(name);
        std::fs::create_dir(&path)?;
        ids.push(
            host.register(path).await?["id"]
                .as_str()
                .unwrap()
                .to_owned(),
        );
    }
    let (id, other) = (ids[0].as_str(), ids[1].as_str());

    // Every advertised tool exists and none lets the model name a project.
    let specs = chat_tools();
    assert!(specs.len() > 60);
    for spec in &specs {
        assert!(is_allowed(spec["name"].as_str().unwrap()));
        let properties = spec["inputSchema"]["properties"].as_object().unwrap();
        assert!(
            !properties.keys().any(|key| key.contains("project_id")
                || key == "related_project_ids"
                || key == "upstream_id"),
            "{spec}"
        );
    }
    for name in [
        "delete_project",
        "purge_document",
        "import_project",
        "add_project_repository",
        "delete_ai_chat",
    ] {
        assert!(
            host.chat_call(id, name, &json!({})).await.is_err(),
            "{name}"
        );
    }

    let menu = host
        .chat_call(id, "create_menu", &json!({"name":"발주"}))
        .await?;
    let view = json!({"startField":"날짜","colors":{"완료":"#10B981"}});
    host.chat_call(
        id,
        "update_menu",
        &json!({"id":menu["id"],"layout":"gantt",
      "fields":[{"name":"날짜","type":"date"}],"layoutConfig":view,"views":{"calendar":view}}),
    )
    .await?;
    let saved_menus = host.chat_call(id, "list_menus", &json!({})).await?;
    assert_eq!(saved_menus["items"][0]["views"]["calendar"], view);
    assert_eq!(saved_menus["items"][0]["layoutConfig"], view);
    let menu_kind = format!("menu:{}", menu["id"].as_str().unwrap());
    for (create, update, get, list, delete, kind) in [
        (
            "create_document",
            "update_document",
            "get_document",
            "list_documents",
            "delete_document",
            Some("note"),
        ),
        (
            "create_document",
            "update_document",
            "get_document",
            "list_documents",
            "delete_document",
            Some("wiki"),
        ),
        (
            "create_document",
            "update_document",
            "get_document",
            "list_documents",
            "delete_document",
            Some(menu_kind.as_str()),
        ),
        (
            "create_todo",
            "update_todo",
            "get_todo",
            "list_todos",
            "delete_todo",
            None,
        ),
        (
            "create_issue",
            "update_issue",
            "get_issue",
            "list_issues",
            "delete_issue",
            None,
        ),
        (
            "create_decision",
            "update_decision",
            "get_decision",
            "list_decisions",
            "delete_decision",
            None,
        ),
        (
            "create_rule",
            "update_rule",
            "get_rule",
            "list_rules",
            "delete_rule",
            None,
        ),
        (
            "create_skill",
            "update_skill",
            "get_skill",
            "list_skills",
            "delete_skill",
            None,
        ),
        (
            "save_memory",
            "update_memory",
            "get_memory",
            "list_memories",
            "forget_memory",
            None,
        ),
        (
            "create_task_prompt",
            "update_task_prompt",
            "get_task_prompt",
            "list_task_prompts",
            "delete_task_prompt",
            None,
        ),
    ] {
        let mut input = json!({"title":"항목","body":"이전 {{env}}"});
        if let Some(kind) = kind {
            input["kind"] = json!(kind);
        }
        if create == "create_task_prompt" {
            input["body"] = json!("이전");
        }
        let item = host.chat_call(id, create, &input).await?;
        let key = json!({"id":item["id"]});
        // Lists carry excerpts, not a body that could be written back.
        let rows = host.chat_call(id, list, &json!({})).await?;
        assert_eq!(rows["items"][0]["id"], item["id"], "{list}");
        assert!(rows["items"][0]["body"].is_null() && rows["items"][0]["revision"].is_null());
        // A body can only be replaced after reading the current revision.
        let blind = json!({"id":item["id"],"body":"새 본문"});
        assert!(
            host.chat_call(id, update, &blind).await.is_err(),
            "{update}"
        );
        let read = host.chat_call(id, get, &key).await?;
        let edit = json!({"id":item["id"],"revision":read["revision"],"body":"새 본문"});
        assert!(host.chat_call(other, update, &edit).await.is_err());
        host.chat_call(id, update, &edit).await?;
        assert_eq!(host.chat_call(id, get, &key).await?["body"], "새 본문");

        assert!(is_delete(delete));
        assert!(host.chat_delete_target(other, delete, &key).await.is_err());
        let (title, checked) = host.chat_delete_target(id, delete, &key).await?;
        assert_eq!(title, "항목");
        host.chat_call(id, delete, &checked).await?;
        assert!(host.chat_call(id, get, &key).await.is_err() || delete == "delete_document");
        assert_eq!(
            host.chat_call(id, list, &json!({})).await?["items"],
            json!([])
        );
    }

    let task = host
        .chat_call(id, "start_task", &json!({"title":"작업","request_key":"k"}))
        .await?;
    let key = json!({"id":task["id"]});
    let (_, checked) = host.chat_delete_target(id, "delete_task", &key).await?;
    host.chat_call(id, "delete_task", &checked).await?;

    let a = host
        .chat_call(id, "create_document", &json!({"title":"A","body":"a"}))
        .await?;
    let b = host
        .chat_call(id, "create_document", &json!({"title":"B","body":"b"}))
        .await?;
    let link = json!({"id":a["id"],"target_id":b["id"]});
    host.chat_call(id, "link_documents", &link).await?;
    let (title, checked) = host
        .chat_delete_target(id, "unlink_documents", &link)
        .await?;
    assert_eq!(title, "A ↔ B");
    host.chat_call(id, "unlink_documents", &checked).await?;

    let key = json!({"id":menu["id"]});
    assert_eq!(
        host.chat_delete_target(id, "delete_menu", &key).await?.0,
        "발주"
    );
    host.chat_call(id, "delete_menu", &key).await?;

    // A tool for one kind cannot remove another kind.
    let rule = host
        .chat_call(id, "create_rule", &json!({"title":"R"}))
        .await?;
    assert!(
        host.chat_delete_target(id, "delete_todo", &json!({"id":rule["id"]}))
            .await
            .is_err()
    );
    // An item changed while waiting for approval is kept.
    let (_, stale) = host
        .chat_delete_target(id, "delete_rule", &json!({"id":rule["id"]}))
        .await?;
    host.chat_call(id, "update_rule", &json!({"id":rule["id"],"title":"R2"}))
        .await?;
    assert!(host.chat_call(id, "delete_rule", &stale).await.is_err());
    Ok(())
}

#[tokio::test]
async fn chat_tools_never_overwrite_redacted_text() -> Result<()> {
    let temp = tempfile::tempdir()?;
    let root = temp.path();
    let host = Host::open(root.join("data"), root.join("resources"), root.join("mcp"))?;
    let path = root.join("project");
    std::fs::create_dir(&path)?;
    let project = host.register(path).await?["id"].clone();
    let id = project.as_str().unwrap();
    let doc = host.dispatch("create_document", json!({"project_id":project,"title":"Deploy","body":"Run it. password=private-123456789"})).await?;
    let read = host
        .chat_call(id, "get_document", &json!({"id":doc["id"]}))
        .await?;
    assert!(!read.to_string().contains("private-"));
    for body in [read["body"].clone(), json!("Run it.")] {
        let edit = json!({"id":doc["id"],"revision":read["revision"],"body":body});
        assert!(host.chat_call(id, "update_document", &edit).await.is_err());
    }
    let title = json!({"id":doc["id"],"revision":read["revision"],"title":"Release"});
    host.chat_call(id, "update_document", &title).await?;
    let saved = host
        .dispatch("get_document", json!({"project_id":project,"id":doc["id"]}))
        .await?;
    assert_eq!(saved["title"], "Release");
    assert!(
        saved["body"]
            .as_str()
            .unwrap()
            .contains("private-123456789")
    );
    Ok(())
}

#[tokio::test]
async fn chat_endpoint_requires_its_own_token() -> Result<()> {
    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    let mut endpoint = knowledge_host::chat_tools::chat_endpoint().await?;
    let address = endpoint.url["http://".len()..]
        .trim_end_matches("/mcp")
        .to_owned();
    let body = json!({"jsonrpc":"2.0","id":1,"method":"tools/call","params":{"name":"list_todos","arguments":{}}}).to_string();
    let send = |token: String, origin: &'static str| {
        let (address, body) = (address.clone(), body.clone());
        async move {
            let mut stream = tokio::net::TcpStream::connect(&address).await?;
            stream.write_all(format!("POST /mcp HTTP/1.1\r\nHost: {address}\r\nAuthorization: Bearer {token}\r\n{origin}Accept: application/json, text/event-stream\r\nContent-Type: application/json\r\nMCP-Protocol-Version: 2025-06-18\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}", body.len()).as_bytes()).await?;
            let mut text = String::new();
            stream.read_to_string(&mut text).await?;
            anyhow::Ok(text)
        }
    };
    let token = endpoint.token.clone();
    assert!(send("wrong".into(), "").await?.starts_with("HTTP/1.1 403"));
    let browser = "Origin: https://example.com\r\n";
    assert!(
        send(token.clone(), browser)
            .await?
            .starts_with("HTTP/1.1 403")
    );
    let (reply, _) = tokio::join!(send(token, ""), async {
        let call = endpoint.calls.recv().await.unwrap();
        assert_eq!(call.name, "list_todos");
        call.reply.send((true, "row".into())).unwrap();
    });
    let reply = reply?;
    assert!(
        reply.starts_with("HTTP/1.1 200") && reply.contains("row"),
        "{reply}"
    );
    drop(endpoint);
    tokio::task::yield_now().await;
    assert!(tokio::net::TcpStream::connect(&address).await.is_err());
    Ok(())
}

#[tokio::test]
async fn list_git_commits_respects_project_scope_and_pagination() -> Result<()> {
    let temp = tempfile::tempdir()?;
    let root = temp.path();
    let repo = root.join("Git 테스트 저장소");
    std::fs::create_dir_all(repo.join("nested"))?;
    let git = |args: &[&str]| -> Result<()> {
        let out = std::process::Command::new("git")
            .current_dir(&repo)
            .args([
                "-c",
                "user.name=Sample",
                "-c",
                "user.email=test@example.org",
                "-c",
                "commit.gpgSign=false",
            ])
            .args(args)
            .output()?;
        assert!(
            out.status.success(),
            "{}",
            String::from_utf8_lossy(&out.stderr)
        );
        Ok(())
    };
    git(&["init", "-b", "develop"])?;
    git(&["commit", "--allow-empty", "-m", "첫 기능"])?;
    git(&[
        "commit",
        "--allow-empty",
        "-m",
        "fix password=private-123456789",
        "-m",
        "hidden body",
    ])?;
    let host = Host::open(root.join("data"), root.join("resources"), root.join("mcp"))?;
    let project = host.register(repo.clone()).await?;
    let id = project["id"].as_str().unwrap();
    let other = host.register(repo.join("nested")).await?;
    let tool = "list_git_commits";
    assert!(
        knowledge_host::chat_tools::chat_tools()
            .iter()
            .any(|spec| spec["name"] == tool)
    );
    assert!(host.tool(tool, json!({"project_id":id})).await.is_err());
    assert!(
        host.chat_call(other["id"].as_str().unwrap(), tool, &json!({}))
            .await
            .is_err()
    );
    for invalid in [
        json!({"branch":"--all"}),
        json!({"branch":"main..other"}),
        json!({"project_id":id}),
        json!({"path":".."}),
        json!({"branch":"develop^"}),
        json!({"limit":31}),
        json!({"page":0}),
        json!({"source":"other"}),
    ] {
        assert!(
            host.chat_call(id, tool, &invalid).await.is_err(),
            "{invalid}"
        );
    }
    let first = host.chat_call(id, tool, &json!({"limit":1})).await?;
    assert_eq!(first["next_page"], 2);
    assert!(
        first["items"][0]["subject"]
            .as_str()
            .unwrap()
            .starts_with("fix ")
    );
    assert!(!first.to_string().contains("private-"));
    assert!(!first.to_string().contains("hidden body"));
    let page = host
        .chat_call(id, tool, &json!({"branch":"develop","limit":1,"page":2}))
        .await?;
    assert_eq!(page["items"][0]["subject"], "첫 기능");
    assert!(page["next_page"].is_null());
    assert!(page["items"][0]["sha"].is_string());
    assert!(page["items"][0]["date"].is_string());
    host.dispatch("set_mcp_access", json!({"project_id":other["id"]}))
        .await?;
    assert!(host.chat_call(id, tool, &json!({})).await.is_err());
    Ok(())
}

#[tokio::test]
async fn saved_todo_actions_link_only_their_project_and_latest_turn() -> Result<()> {
    let temp = tempfile::tempdir()?;
    let root = temp.path();
    let host = Host::open(root.join("data"), root.join("resources"), root.join("mcp"))?;
    for name in ["one", "two"] {
        std::fs::create_dir(root.join(name))?;
    }
    let one = host.register(root.join("one")).await?;
    let two = host.register(root.join("two")).await?;
    let project = one["id"].as_str().unwrap();
    let todo = host
        .chat_call(project, "create_todo", &json!({"title":"Task"}))
        .await?;
    let other = host
        .chat_call(
            two["id"].as_str().unwrap(),
            "create_todo",
            &json!({"title":"Other"}),
        )
        .await?;
    let chat = uuid::Uuid::new_v4().to_string();
    let scope = json!({"project_id":project});
    let key = json!({"id":chat,"project_id":project,"provider":"codex"});
    let turn = |tool: &str, status: &str| {
        json!({"id":chat,"project_id":project,"provider":"codex",
        "request":uuid::Uuid::new_v4().to_string(),"question":"private question","answer":"ok","excerpts":[],
        "activities":[{"tool":tool,"status":status,"todo_id":todo["id"]},
        {"tool":"create_todo","status":"done","todo_id":other["id"]}]})
    };
    host.dispatch("save_ai_turn", turn("get_todo", "done"))
        .await?;
    host.dispatch("save_ai_turn", turn("update_todo", "error"))
        .await?;
    assert_eq!(
        host.dispatch("list_todo_chats", scope.clone()).await?,
        json!([])
    );
    let saved = turn("create_todo", "done");
    host.dispatch("save_ai_turn", saved.clone()).await?;
    host.dispatch("save_ai_turn", turn("move_todo", "done"))
        .await?;
    host.dispatch("save_ai_turn", saved.clone()).await?;
    let links = host.dispatch("list_todo_chats", scope.clone()).await?;
    assert_eq!(links.as_array().unwrap().len(), 1);
    assert_eq!(links[0]["turn"], 3);
    assert_eq!(links[0]["id"], chat);
    assert_eq!(links[0]["todo_id"], todo["id"]);
    assert!(host.tool("list_todo_chats", scope.clone()).await.is_err());
    assert!(
        !host
            .chat_call(project, "list_todos", &json!({}))
            .await?
            .to_string()
            .contains("private question")
    );
    let mut link = json!({"project_id":project,"todo_id":todo["id"],"chat_id":chat,"linked":false});
    host.dispatch("set_todo_chat", link.clone()).await?;
    host.dispatch("save_ai_turn", saved).await?;
    assert_eq!(
        host.dispatch("list_todo_chats", scope.clone()).await?,
        json!([])
    );
    link["linked"] = json!(true);
    host.dispatch("set_todo_chat", link.clone()).await?;
    link["todo_id"] = other["id"].clone();
    assert!(host.dispatch("set_todo_chat", link).await.is_err());
    let mut second = turn("update_todo", "done");
    second["id"] = json!(uuid::Uuid::new_v4().to_string());
    host.dispatch("save_ai_turn", second.clone()).await?;
    let links = host.dispatch("list_todo_chats", scope.clone()).await?;
    assert_eq!(links.as_array().unwrap().len(), 2);
    assert_eq!(links[0]["id"], second["id"]);
    host.dispatch("delete_ai_chat", key).await?;
    let remaining = host.dispatch("list_todo_chats", scope.clone()).await?;
    assert_eq!(remaining.as_array().unwrap().len(), 1);
    assert_eq!(remaining[0]["id"], second["id"]);
    host.dispatch("delete_ai_chat", second).await?;
    assert_eq!(host.dispatch("list_todo_chats", scope).await?, json!([]));
    host.chat_call(project, "get_todo", &json!({"id":todo["id"]}))
        .await?;
    Ok(())
}

#[tokio::test]
#[ignore = "reads one page of commits from the specified GitHub repository using local gh credentials"]
async fn github_fallback_without_a_checkout() -> Result<()> {
    let temp = tempfile::tempdir()?;
    let root = temp.path();
    let host = Host::open(root.join("data"), root.join("resources"), root.join("mcp"))?;
    let dir = root.join("no-local-git");
    std::fs::create_dir(&dir)?;
    let project = host.register(dir).await?;
    host.dispatch(
        "connect_github",
        json!({"project_id":project["id"],"repository":std::env::var("TEST_GITHUB_REPOSITORY")?}),
    )
    .await?;
    let result = host
        .chat_call(
            project["id"].as_str().unwrap(),
            "list_git_commits",
            &json!({"limit":1}),
        )
        .await?;
    assert_eq!(result["source"], "github");
    assert_eq!(result["items"].as_array().unwrap().len(), 1);
    Ok(())
}
