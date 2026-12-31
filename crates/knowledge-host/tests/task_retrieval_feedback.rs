use anyhow::Result;
use knowledge_host::Host;
use serde_json::json;

#[tokio::test]
async fn work_feedback_requires_consent_and_the_original_document_revision() -> Result<()> {
    let temp = tempfile::tempdir()?;
    let root = temp.path();
    let path = root.join("project");
    std::fs::create_dir(&path)?;
    let host = Host::open(root.join("data"), root.join("resources"), root.join("mcp"))?;
    let project = host.register(path).await?["id"].clone();
    host.dispatch("set_mcp_access", json!({"project_id":project}))
        .await?;
    let doc = host
        .tool(
            "create_document",
            json!({
                "project_id":project,"title":"Payment reconciliation","body":"Settlement discounts"
            }),
        )
        .await?;
    let unoffered = host
        .tool(
            "create_document",
            json!({
                "project_id":project,"title":"Completely unrelated","body":"Botany"
            }),
        )
        .await?;
    let key = json!({"project_id":project});
    let start = |key: &str| {
        host.tool(
            "start_task",
            json!({"project_id":project,"title":"Payment reconciliation","request_key":key}),
        )
    };
    let opted_out = start("opted-out").await?;
    host.dispatch("save_settings", json!({"search_log_queries":true}))
        .await?;
    let task = start("with-consent").await?;
    assert!(
        task["context"]["sources"]
            .as_array()
            .unwrap()
            .iter()
            .any(|source| source["id"] == doc["id"])
    );
    host.tool(
        "record_context_feedback",
        json!({
            "project_id":project,"id":task["id"],"used_sources":[doc["id"],unoffered["id"]]
        }),
    )
    .await?;
    assert_eq!(
        host.tool("retrieval_dataset", key.clone()).await?,
        json!([])
    );
    for item in [&opted_out, &task] {
        host.tool(
            "finish_task",
            json!({
                "project_id":project,"id":item["id"],"body":"Completed using cited evidence",
                "used_sources":[doc["id"],unoffered["id"]]
            }),
        )
        .await?;
    }
    let dataset = host.tool("retrieval_dataset", key.clone()).await?;
    assert_eq!(
        dataset,
        json!([{
            "id":format!("task:{}",task["id"].as_str().unwrap()),
            "query":"Payment reconciliation",
            "relevant":[{"document_id":doc["id"],"revision":doc["revision"]}]
        }])
    );
    let benchmark = host.tool("run_retrieval_benchmark", json!({
        "project_id":project,"configurations":[{"mode":"keyword"},{"mode":"keyword","reranker":"bm25","chunk_size":3200}]
    })).await?;
    assert_eq!(benchmark["sample_count"], 1);
    assert_eq!(benchmark["metrics"][0]["recall_at_5"], 1.0);
    assert_eq!(benchmark["metrics"][0]["mrr_at_5"], 1.0);

    host.tool("update_document",json!({
        "project_id":project,"id":doc["id"],"revision":doc["revision"],"body":"Updated settlement discounts"
    })).await?;
    assert_eq!(
        host.tool("retrieval_dataset", key.clone()).await?,
        json!([])
    );
    assert!(
        host.tool(
            "set_benchmark_monitor",
            json!({"project_id":project,"run_id":benchmark["id"]})
        )
        .await
        .is_err()
    );

    let task = start("revoked").await?;
    host.dispatch("save_settings", json!({"search_log_queries":false}))
        .await?;
    host.dispatch("save_settings", json!({"search_log_queries":true}))
        .await?;
    host.tool("finish_task", json!({
        "project_id":project,"id":task["id"],"body":"Completed after consent changed","used_sources":[doc["id"]]
    })).await?;
    assert_eq!(
        host.tool("retrieval_dataset", key.clone()).await?,
        json!([])
    );
    assert_eq!(host.tool("list_benchmark_runs", key).await?, json!([]));
    Ok(())
}
