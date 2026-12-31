use anyhow::Result;
use knowledge_host::Host;
use serde_json::json;

#[tokio::test]
async fn retrieval_scope_graph_feedback_and_benchmarks() -> Result<()> {
    let temp = tempfile::tempdir()?;
    let root = temp.path();
    let host = Host::open(root.join("data"), root.join("resources"), root.join("mcp"))?;
    let a = root.join("a");
    let b = root.join("b");
    std::fs::create_dir_all(&a)?;
    std::fs::create_dir_all(&b)?;
    let project = host.register(a).await?["id"].clone();
    let other = host.register(b).await?["id"].clone();
    host.dispatch("set_mcp_access", json!({"project_id":project}))
        .await?;
    host.tool(
        "create_document",
        json!({"project_id":project,"title":"PG","kind":"glossary","body":"## Synonyms\ncheckout"}),
    )
    .await?;
    let doc = host
        .tool(
            "create_document",
            json!({"project_id":project,"title":"Payments","body":"first\nCheckout-42\nlast"}),
        )
        .await?;
    let linked = host
        .tool(
            "create_document",
            json!({"project_id":project,"title":"Operations","body":"Settlement evidence"}),
        )
        .await?;
    let isolated = host
        .tool(
            "create_document",
            json!({"project_id":project,"title":"Independent","body":"unrelated"}),
        )
        .await?;
    host.dispatch(
        "save_document",
        json!({"project_id":other,"title":"Outside scope","body":"PG checkout"}),
    )
    .await?;
    host.tool(
        "link_documents",
        json!({"project_id":project,"id":doc["id"],"target_id":linked["id"]}),
    )
    .await?;
    let grep = host
        .tool(
            "grep_documents",
            json!({"project_id":project,"pattern":"checkout-[0-9]+","regex":true,"context":1}),
        )
        .await?;
    assert_eq!(grep[0]["line"], 2);
    assert_eq!(grep[0]["before"], json!(["first"]));
    assert_eq!(grep[0]["after"], json!(["last"]));
    let match_case = host
        .tool(
            "grep_documents",
            json!({"project_id":project,"query":"checkout-42","case_sensitive":true}),
        )
        .await?;
    assert_eq!(match_case, json!([]));
    assert!(
        host.tool(
            "search_across_projects",
            json!({"query":"checkout","project_ids":[project,other]})
        )
        .await
        .is_err()
    );
    let across = host
        .tool(
            "search_across_projects",
            json!({"query":"checkout","mode":"keyword"}),
        )
        .await?;
    assert!(!across["hits"].as_array().unwrap().is_empty());
    assert!(
        across["hits"]
            .as_array()
            .unwrap()
            .iter()
            .all(|item| item["project_id"] == project)
    );
    let graph = host
        .tool("get_document_graph", json!({"project_id":project}))
        .await?;
    assert!(
        graph["nodes"]
            .as_array()
            .unwrap()
            .iter()
            .any(|node| node["id"] == isolated["id"] && node["degree"] == 0)
    );
    host.tool("save_document_concepts",json!({"project_id":project,"document_id":linked["id"],"revision":linked["revision"],
        "concepts":[{"name":"checkout","evidence":"Settlement evidence"},{"name":"Reconciliation"}],
        "relations":[{"source":"checkout","target":"Reconciliation","relation":"requires","evidence":"Settlement evidence"}]})).await?;
    let concept = host
        .tool(
            "get_concept",
            json!({"project_id":project,"concept_id":"PG"}),
        )
        .await?;
    assert_eq!(concept["sources"][0]["document_id"], linked["id"]);
    assert_eq!(concept["relations"][0]["kind"], "requires");
    host.dispatch("save_settings", json!({"search_log_queries":true}))
        .await?;
    let result = host
        .tool(
            "search_knowledge",
            json!({"project_id":project,"query":"PG","mode":"semantic","graph":true}),
        )
        .await?;
    assert_eq!(result["actual_mode"], "keyword_fallback");
    assert_eq!(result["expanded_terms"], json!(["checkout"]));
    assert!(
        result["hits"]
            .as_array()
            .unwrap()
            .iter()
            .any(|hit| hit["document_id"] == doc["id"])
    );
    let paths = result["graph"]["related"]
        .as_array()
        .unwrap()
        .iter()
        .find(|row| row["id"] == linked["id"])
        .unwrap();
    assert_eq!(paths["via"].as_array().unwrap().len(), 2);
    host.tool(
        "submit_feedback",
        json!({"project_id":project,"search_id":result["search_id"],"helpful":true,
        "document_id":doc["id"],"revision":doc["revision"]}),
    )
    .await?;
    let stats = host
        .tool("get_search_stats", json!({"project_id":project}))
        .await?;
    let search_count = stats["searches"].as_u64().unwrap();
    assert_eq!(search_count, 2);
    let usage = host
        .tool("get_usage_stats", json!({"project_id":project,"days":1}))
        .await?;
    assert!(
        usage["tools"]
            .as_array()
            .unwrap()
            .contains(&json!({"label":"search_across_projects","count":1}))
    );
    let dataset = host
        .tool("retrieval_dataset", json!({"project_id":project}))
        .await?;
    assert_eq!(dataset.as_array().unwrap().len(), 1);
    let run = host.tool("run_retrieval_benchmark",json!({"project_id":project,"name":"Test",
        "configurations":[{"mode":"keyword"},{"mode":"keyword","reranker":"bm25","chunk_size":800}]})).await?;
    assert_eq!(run["sample_count"], 1);
    assert_eq!(run["metrics"][0]["recall_at_5"], 1.0);
    assert_eq!(
        host.tool("get_search_stats", json!({"project_id":project}))
            .await?["searches"],
        search_count
    );
    let recommended = host
        .tool(
            "recommend_retrieval_settings",
            json!({"project_id":project}),
        )
        .await?;
    assert_eq!(recommended["status"], "recommended");
    host.tool(
        "set_benchmark_monitor",
        json!({"project_id":project,"run_id":run["id"],"interval_hours":4}),
    )
    .await?;
    assert_eq!(
        host.tool("get_benchmark_monitor", json!({"project_id":project}))
            .await?["state"],
        "scheduled"
    );
    host.dispatch("save_settings", json!({"search_log_queries":false}))
        .await?;
    assert_eq!(
        host.tool("retrieval_dataset", json!({"project_id":project}))
            .await?,
        json!([])
    );
    host.dispatch("save_settings", json!({"search_log_queries":true}))
        .await?;
    assert_eq!(
        host.tool("retrieval_dataset", json!({"project_id":project}))
            .await?,
        json!([])
    );
    assert_eq!(
        host.tool("get_benchmark_monitor", json!({"project_id":project}))
            .await?,
        serde_json::Value::Null
    );
    host.tool("update_document",json!({"project_id":project,"id":linked["id"],"revision":linked["revision"],"body":"Revised evidence"})).await?;
    assert_eq!(
        host.tool(
            "get_concept",
            json!({"project_id":project,"concept_id":"PG"})
        )
        .await?["sources"][0]["stale"],
        true
    );
    assert!(host.tool("save_document_concepts",json!({"project_id":project,"document_id":linked["id"],"revision":linked["revision"],"concepts":[]})).await.is_err());
    Ok(())
}
