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
async fn picked_skill_packages_are_registered_once_and_visible_to_chat() -> Result<()> {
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
    for path in [
        "../SKILL.md",
        "release/scripts/install.sh",
        "release/SKILL.md",
    ] {
        bundle.start_file(path, SimpleFileOptions::default())?;
        bundle.write_all(body.as_bytes())?;
    }
    bundle.finish()?;
    let mut files = attachments(&package)?;
    assert_eq!(files.len(), 1);
    let mut file = files.remove(0);
    file["project_id"] = json!(id);
    file["destination"] = json!("auto");
    let saved = host.dispatch("ai_import_file", file.clone()).await?;
    assert_eq!(saved["kind"], "skill");
    assert_eq!(saved["title"], "release-check");
    assert_eq!(saved["duplicate"], false);
    assert_eq!(
        host.dispatch("ai_import_file", file).await?["duplicate"],
        true
    );
    let skills = host.chat_tool(&id, "list_skills", &json!({})).await?;
    assert_eq!(skills.as_array().unwrap().len(), 1);
    assert_eq!(skills[0]["trigger"], "배포");
    assert_eq!(skills[0]["body"], "배포 전 확인");
    let used = host
        .chat_tool(&id, "get_skill", &json!({"id":saved["id"]}))
        .await?;
    assert!(used[0]["body"].as_str().unwrap().ends_with("끝까지"));
    let entry = host
        .dispatch("get_entry", json!({"project_id":id,"id":saved["id"]}))
        .await?;
    assert_eq!(entry["body"], body);
    assert_eq!(entry["status"], "active");
    let chat = json!({"id":uuid::Uuid::new_v4().to_string(),"request":uuid::Uuid::new_v4().to_string(),"project_id":id,
        "provider":"codex","question":"질문","answer":"응답","excerpts":vec![json!({"file":true,"title":"SKILL.md","text":body});8]});
    host.dispatch("save_ai_turn", chat.clone()).await?;
    let turns = host.dispatch("get_ai_chat", chat).await?;
    assert_eq!(turns[0]["excerpts"][7]["text"], body);
    Ok(())
}

#[tokio::test]
async fn classify_selected_files_and_allow_explicit_overrides() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let root = dir.path();
    let host = Host::open(root.join("data"), root.join("resources"), root.join("mcp"))?;
    let path = root.join("project");
    std::fs::create_dir(&path)?;
    let project = host.register(path).await?["id"].clone();
    for (name, text, destination, expected) in [
        ("AGENTS.md", "규칙 내용", "auto", "rule"),
        ("review.prompt.md", "리뷰 요청", "auto", "prompt"),
        (
            "파일.md",
            "---\nname: skill-test\ndescription: >\n  inspect\n---\n내용",
            "auto",
            "skill",
        ),
        ("작업.md", "# [스킬] 리뷰\n지침", "auto", "skill"),
        ("rule.py", "# skill\nprint(1)", "auto", "document"),
        ("업무.txt", "일반 자료", "auto", "document"),
        ("memory.md", "취향", "auto", "memory"),
        ("SKILL.md", "분류 재정의", "document", "document"),
        ("가이드.md", "직접 선택", "skill", "skill"),
    ] {
        let saved = host
            .dispatch(
                "ai_import_file",
                json!({"project_id":project,"title":name,"text":text,"destination":destination}),
            )
            .await?;
        assert_eq!(saved["kind"], expected, "{name}");
        let op = if expected == "document" {
            "get_document"
        } else {
            "get_entry"
        };
        let item = host
            .dispatch(op, json!({"project_id":project,"id":saved["id"]}))
            .await?;
        assert_eq!(item["body"], text);
    }
    let big = root.join("large.txt");
    let contents = "a".repeat(8 * 1024 * 1024 + 1);
    std::fs::write(&big, &contents)?;
    assert_eq!(
        knowledge_host::chat::attachments(&big)?[0]["text"],
        contents
    );
    let image=host.dispatch("ai_import_file",json!({"project_id":project,"title":"image.png","destination":"auto","text":"[Image]","image_base64":"iVBORw0KGgo="})).await?;
    let files = host
        .dispatch(
            "list_attachments",
            json!({"project_id":project,"owner_kind":"document","owner_id":image["id"]}),
        )
        .await?;
    assert_eq!(files[0]["mime"], "image/png");
    Ok(())
}
