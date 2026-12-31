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
