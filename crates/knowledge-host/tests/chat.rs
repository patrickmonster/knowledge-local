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
    let file = files.remove(0);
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
