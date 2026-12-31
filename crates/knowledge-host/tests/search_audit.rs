use anyhow::Result;
use knowledge_host::Host;
use serde_json::json;

#[tokio::test]
async fn project_score_floor_applies_to_each_ranked_search_and_survives_reopen() -> Result<()> {
    let temp = tempfile::tempdir()?;
    let root = temp.path();
    let open = || Host::open(root.join("data"), root.join("resources"), root.join("mcp"));
    let host = open()?;
    let mut projects = Vec::new();
    for name in ["alpha", "beta"] {
        let path = root.join(name);
        std::fs::create_dir(&path)?;
        let project = host.register(path).await?["id"].clone();
        host.tool(
            "create_document",
            json!({
                "project_id":project,"title":format!("Ordinary {name}"),"body":"availability"
            }),
        )
        .await?;
        host.dispatch("index_project", json!({"project_id":project}))
            .await?;
        projects.push(project);
    }
    let a = &projects[0];
    let b = &projects[1];
    host.tool(
        "set_search_thresholds",
        json!({"project_id":a,"vector_p95_ms":321,"scanned_chunks":500}),
    )
    .await?;
    host.tool(
        "set_search_thresholds",
        json!({"project_id":a,"min_score":2}),
    )
    .await?;
    assert!(
        host.tool(
            "set_search_thresholds",
            json!({"project_id":a,"min_score":2.1})
        )
        .await
        .is_err()
    );
    drop(host);
    let host = open()?;
    let stored = host
        .tool("get_search_thresholds", json!({"project_id":a}))
        .await?;
    assert_eq!(stored["vector_p95_ms"], 321.0);
    assert_eq!(stored["scanned_chunks"], 500);
    assert_eq!(stored["min_score"], 2.0);
    for mode in ["keyword", "semantic", "hybrid", "graph"] {
        let report = host
            .tool(
                "search_across_projects",
                json!({
                    "project_ids":projects,"query":"availability","mode":mode,
                }),
            )
            .await?;
        let hits = report["hits"].as_array().unwrap();
        assert!(!hits.is_empty(), "{mode}");
        assert!(hits.iter().all(|hit| hit["project_id"] == *b), "{mode}");
        let reports = report["projects"].as_array().unwrap();
        let alpha = reports.iter().find(|row| row["project_id"] == *a).unwrap();
        assert!(alpha["diagnostics"]["score_excluded"].as_u64().unwrap() > 0);
        let beta = reports.iter().find(|row| row["project_id"] == *b).unwrap();
        if mode != "keyword" {
            assert_eq!(beta["diagnostics"]["fallback"], "model_unavailable");
            assert!(beta["diagnostics"]["unindexed_chunks"].as_u64().unwrap() > 0);
            assert_eq!(
                beta["diagnostics"]["unindexed_chunks"],
                beta["diagnostics"]["total_chunks"]
            );
        }
        assert_eq!(
            host.tool(
                "search_knowledge",
                json!({
                    "project_id":b,"query":"availability","mode":mode,"min_score":2
                })
            )
            .await?,
            json!([]),
            "{mode}"
        );
    }
    assert!(
        host.tool("reindex_project_embeddings", json!({"project_id":b}))
            .await
            .is_err()
    );
    Ok(())
}

#[tokio::test]
async fn graph_discovers_isolated_documents_and_expands_current_shared_concepts() -> Result<()> {
    let temp = tempfile::tempdir()?;
    let root = temp.path();
    let host = Host::open(root.join("data"), root.join("resources"), root.join("mcp"))?;
    let project_path = root.join("project");
    std::fs::create_dir(&project_path)?;
    let project = host.register(project_path).await?["id"].clone();
    let seed = host
        .tool(
            "create_document",
            json!({
                "project_id":project,"title":"Endpoint","body":"Quasiparticle example"
            }),
        )
        .await?;
    let other = host
        .tool(
            "create_document",
            json!({
                "project_id":project,"title":"Notation","body":"Independent wording"
            }),
        )
        .await?;
    let linked = host
        .tool(
            "create_document",
            json!({
                "project_id":project,"title":"Third document","body":"Listed separately"
            }),
        )
        .await?;
    host.tool(
        "link_documents",
        json!({
            "project_id":project,"id":seed["id"],"target_id":linked["id"]
        }),
    )
    .await?;
    let graph = host
        .tool(
            "get_document_graph",
            json!({
                "project_id":project,"isolated":true
            }),
        )
        .await?;
    assert_eq!(graph["nodes"].as_array().unwrap().len(), 1);
    assert_eq!(graph["nodes"][0]["id"], other["id"]);
    for doc in [&seed, &other] {
        host.tool(
            "save_document_concepts",
            json!({
                "project_id":project,"document_id":doc["id"],"revision":doc["revision"],
                "concepts":[{"name":"Physics","evidence":doc["body"]}]
            }),
        )
        .await?;
    }
    let original = host
        .tool(
            "get_document_concepts",
            json!({
                "project_id":project,"document_id":other["id"]
            }),
        )
        .await?;
    assert_eq!(original["extracted_revision"], original["revision"]);
    assert_eq!(original["concepts"][0]["evidence"], "Independent wording");
    let report = host
        .tool(
            "search_knowledge",
            json!({
                "project_id":project,"mode":"keyword","query":"quasiparticle","graph":true
            }),
        )
        .await?;
    let related = report["graph"]["related"].as_array().unwrap();
    let via = &related.iter().find(|row| row["id"] == other["id"]).unwrap()["via"][0];
    assert_eq!(via["kind"], "concept");
    assert_eq!(via["document_id"], seed["id"]);
    assert_eq!(via["name"], "Physics");
    host.tool(
        "update_document",
        json!({
            "project_id":project,"id":other["id"],"revision":other["revision"],"body":"New wording"
        }),
    )
    .await?;
    let queue = host
        .tool("list_concept_queue", json!({"project_id":project}))
        .await?;
    let stale = queue
        .as_array()
        .unwrap()
        .iter()
        .find(|row| row["id"] == other["id"])
        .unwrap();
    assert_ne!(stale["extracted_revision"], stale["revision"]);
    Ok(())
}
