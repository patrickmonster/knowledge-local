use anyhow::Result;
use knowledge_host::Host;
use serde_json::json;
use std::fs;

#[tokio::test]
async fn cross_project_context_is_live_and_respects_scope() -> Result<()> {
    let root = tempfile::tempdir()?;
    let host = Host::open(
        root.path().join("host"),
        root.path().join("res"),
        root.path().join("bridge"),
    )?;
    let mut ids = vec![];
    for name in ["client", "design", "reference"] {
        let path = root.path().join(name);
        fs::create_dir(&path)?;
        let project = host.register(path).await?;
        ids.push(project["id"].clone());
    }
    let id = &ids[0];
    let source = &ids[1];
    let related = &ids[2];
    for p in [source, related] {
        host.tool("create_document",json!({"project_id":p,"title":"checkout","body":"Checkout reference only","kind":"guide"})).await?;
    }
    host.tool(
        "create_rule",
        json!({"project_id":id,"title":"guide","body":"local instructions"}),
    )
    .await?;
    host.tool(
        "add_project_repository",
        json!({"project_id":id,"repository":"git@github.com:Example/Client.git"}),
    )
    .await?;
    let matched = host
        .tool(
            "resolve_project",
            json!({"repository":"https://github.com/example/client"}),
        )
        .await?;
    assert_eq!(matched["project"]["id"], *id);
    assert_eq!(matched["rules"][0]["title"], "guide");
    let pair = json!({"project_id":id,"upstream_id":source});
    host.dispatch("request_project_upstream", pair.clone())
        .await?;
    assert!(
        host.dispatch(
            "request_project_upstream",
            json!({"project_id":source,"upstream_id":id})
        )
        .await
        .is_err()
    );
    let task=host.tool("start_task",json!({"project_id":id,"request_key":"demo","title":"checkout","related_project_ids":[related]})).await?;
    assert_eq!(
        task["context"]["upstream_sources"][0]["project_id"],
        *source
    );
    assert_eq!(
        task["context"]["related_sources"][0]["project_id"],
        *related
    );
    let key = json!({"project_id":id,"id":task["id"]});
    host.dispatch("set_mcp_access", json!({"project_id":id}))
        .await?;
    for op in ["get_task_context", "get_task_run"] {
        let result = host.tool(op, key.clone()).await?;
        assert!(!result.to_string().contains("Checkout reference only"));
    }
    assert!(
        host.tool(
            "create_upstream_issue",
            json!({"project_id":id,"upstream_id":source,"title":"question","body":"where?"})
        )
        .await
        .is_err()
    );
    host.dispatch("set_mcp_access", json!({"project_id":null}))
        .await?;
    host.tool(
        "create_upstream_issue",
        json!({"project_id":id,"upstream_id":source,"title":"question","body":"where?"}),
    )
    .await?;
    host.dispatch("remove_project_upstream", pair).await?;
    assert!(
        !host
            .tool("get_task_run", key)
            .await?
            .to_string()
            .contains("Checkout reference only")
    );
    Ok(())
}

#[tokio::test]
async fn project_statistics_count_user_views_without_search_text() -> Result<()> {
    let root = tempfile::tempdir()?;
    let host = Host::open(
        root.path().join("host"),
        root.path().join("res"),
        root.path().join("bridge"),
    )?;
    let path = root.path().join("project");
    fs::create_dir(&path)?;
    let id = host.register(path).await?["id"].clone();
    let doc = host
        .tool(
            "create_document",
            json!({"project_id":id,"title":"Viewed","body":"hello"}),
        )
        .await?;
    host.tool("get_document", json!({"project_id":id,"id":doc["id"]}))
        .await?;
    host.dispatch(
        "inspect_retrieval_document",
        json!({"project_id":id,"id":doc["id"]}),
    )
    .await?;
    host.tool(
        "search_knowledge",
        json!({"project_id":id,"query":"unloggedneedle","mode":"keyword"}),
    )
    .await?;
    host.tool("create_todo", json!({"project_id":id,"title":"one"}))
        .await?;
    let report = host
        .tool("get_usage_stats", json!({"project_id":id,"days":7}))
        .await?;
    assert_eq!(report["daily"].as_array().unwrap().len(), 7);
    assert_eq!(report["documents"][0]["label"], "Viewed");
    assert_eq!(report["documents"][0]["count"], 2);
    assert_eq!(report["todos"]["total"], 1);
    assert_eq!(report["misses"], json!([]));
    assert!(!report.to_string().contains("unloggedneedle"));
    assert_eq!(report["daily"][6]["searches"], 1);
    assert_eq!(report["daily"][6]["views"], 2);
    assert!(
        report["tools"]
            .as_array()
            .unwrap()
            .contains(&json!({"label":"get_document","count":1}))
    );

    host.dispatch("save_settings", json!({"search_log_queries":true}))
        .await?;
    for query in [
        "missing-one",
        "missing-two",
        "missing-one",
        "token=secret-value-012345",
    ] {
        host.tool(
            "search_knowledge",
            json!({"project_id":id,"query":query,"mode":"keyword"}),
        )
        .await?;
    }
    let done = host
        .tool(
            "create_todo",
            json!({"project_id":id,"title":"finished","priority":"high"}),
        )
        .await?;
    host.tool(
        "update_todo",
        json!({"project_id":id,"id":done["id"],"status":"completed"}),
    )
    .await?;
    host.tool(
        "create_todo",
        json!({"project_id":id,"title":"urgent","priority":"high"}),
    )
    .await?;
    let report = host
        .tool("get_usage_stats", json!({"project_id":id,"days":7}))
        .await?;
    assert_eq!(
        report["misses"],
        json!([{"label":"missing-one","count":2},{"label":"missing-two","count":1}])
    );
    assert_eq!(report["todos"]["completed"], 1);
    assert_eq!(report["todos"]["total"], 3);
    assert_eq!(report["todos"]["average_days"], 0.0);
    assert!(
        report["todos"]["backlog"]
            .as_array()
            .unwrap()
            .contains(&json!({"label":"high","count":1}))
    );
    host.dispatch("save_settings", json!({"search_log_queries":false}))
        .await?;
    host.dispatch("save_settings", json!({"search_log_queries":true}))
        .await?;
    let report = host
        .tool("get_usage_stats", json!({"project_id":id,"days":7}))
        .await?;
    assert_eq!(report["misses"], json!([]));
    assert_eq!(report["daily"][6]["searches"], 5);
    Ok(())
}
