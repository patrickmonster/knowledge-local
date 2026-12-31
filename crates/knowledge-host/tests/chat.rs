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
    std::fs::write(&path, bytes)?;
    let files = knowledge_host::chat::attachments(&path)?;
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
