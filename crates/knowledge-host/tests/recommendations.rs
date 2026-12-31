use anyhow::Result;
use knowledge_host::Host;
use serde_json::{Value, json};
use std::{fs, path::Path};
use uuid::Uuid;

async fn project(root: &Path, resources: &Path) -> Result<(Host, Value)> {
    let app = Host::open(root.join("app"), resources.to_owned(), root.join("bridge"))?;
    let dir = root.join("project");
    fs::create_dir(&dir)?;
    let project = app.register(dir).await?;
    Ok((app, json!({"project_id":project["id"]})))
}

async fn ask(host: &Host, scope: &Value, question: &str) -> Result<Value> {
    let chat = Uuid::new_v4().to_string();
    host.dispatch(
        "save_ai_turn",
        json!({
            "project_id":scope["project_id"],"id":chat,"request":Uuid::new_v4().to_string(),
            "question":question, "excerpts":[], "answer":"ok","provider":"codex"
        }),
    )
    .await?;
    Ok(json!({"project_id":scope["project_id"],"chat_id":chat}))
}

#[tokio::test]
async fn groups_familiar_paraphrases_without_a_model() -> Result<()> {
    let root = tempfile::tempdir()?;
    let (host, scope) = project(root.path(), root.path()).await?;
    assert!(
        host.dispatch("request_candidates", scope.clone())
            .await
            .is_err()
    );
    assert!(
        host.tool("request_candidates", scope.clone())
            .await
            .is_err()
    );
    let first = ask(&host, &scope, "항상 한국어로 답해줘. 대답은 한글로만 해 줘").await?;
    ask(&host, &scope, "영어로 답변해줘").await?;
    ask(&host, &scope, "응답은 한국어로 부탁해").await?;
    assert_eq!(
        host.dispatch("recommend_entries", scope.clone()).await?,
        json!([])
    );
    let last = ask(&host, &scope, "앞으로 모든 답변은 한국어로 작성해줘").await?;
    let result = host.dispatch("recommend_entries", last).await?;
    assert_eq!(result.as_array().unwrap().len(), 1);
    assert_eq!(result[0]["kind"], "rule");
    assert_eq!(result[0]["count"], 3);
    assert_eq!(result[0]["variants"].as_array().unwrap().len(), 3);
    let earlier = host.dispatch("recommend_entries", first).await?;
    assert_eq!(earlier[0]["ids"], result[0]["ids"]);
    assert_ne!(earlier[0]["command"], result[0]["command"]);
    host.dispatch("save_entry",json!({"project_id":scope["project_id"],"kind":"rule","title":"답변 언어","body":"항상 한국어로 답해줘"})).await?;
    assert_eq!(host.dispatch("recommend_entries", scope).await?, json!([]));
    Ok(())
}

#[cfg(unix)]
#[tokio::test]
#[ignore = "requires KL_TEST_MODEL and KL_TEST_ORT"]
async fn semantic_recommendations_with_real_model() -> Result<()> {
    let root = tempfile::tempdir()?;
    let models = root.path().join("app/models");
    fs::create_dir_all(&models)?;
    std::os::unix::fs::symlink(std::env::var("KL_TEST_MODEL")?, models.join("bge-m3"))?;
    let library = std::path::PathBuf::from(std::env::var("KL_TEST_ORT")?);
    let (host, scope) = project(root.path(), library.parent().unwrap()).await?;
    for question in [
        "회의록을 요약해줘",
        "미팅에서 논의한 내용을 간단히 정리해줘",
        "회의 내용을 요약해 줘",
        "회의록을 작성해줘",
        "회의 내용을 요약하지 마",
        "회의 일정을 정리해줘",
        "커밋 후에 테스트해줘",
        "커밋하기 전에는 테스트를 꼭 돌려줘",
        "커밋 전에 테스트 실행해줘",
        "변경 사항 요약해줘",
        "바뀐 내용을 정리해 줘",
        "수정한 부분을 간략하게 알려줘",
    ] {
        ask(&host, &scope, question).await?;
    }
    let status = host.dispatch("get_embedding_status", scope.clone()).await?;
    assert_eq!(status["ready"], true, "{status}");
    let items = host.dispatch("recommend_entries", scope.clone()).await?;
    assert_eq!(items.as_array().unwrap().len(), 2, "{items}");
    for item in items.as_array().unwrap() {
        assert_eq!(item["count"], 3, "{items}");
    }
    assert_eq!(items[0]["command"], "수정한 부분을 간략하게 알려줘");
    assert_eq!(items[1]["command"], "회의 내용을 요약해 줘");
    assert_eq!(
        host.dispatch("recommend_entries", scope.clone()).await?,
        items
    );
    assert_eq!(
        host.dispatch("get_embedding_status", scope).await?["indexed_chunks"],
        0
    );
    Ok(())
}
