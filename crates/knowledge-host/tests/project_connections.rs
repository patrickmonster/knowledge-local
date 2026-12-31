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

#[tokio::test]
async fn upstream_standards_follow_active_revisions_without_matching_query() -> Result<()> {
    let root = tempfile::tempdir()?;
    let host = Host::open(
        root.path().join("host"),
        root.path().join("res"),
        root.path().join("bridge"),
    )?;
    let mut ids = vec![];
    for name in ["client", "design", "policy", "other"] {
        let path = root.path().join(name);
        fs::create_dir(&path)?;
        ids.push(host.register(path).await?["id"].clone());
    }
    let [client, design, policy, other] = ids.as_slice() else {
        unreachable!()
    };
    for project in [design, policy] {
        host.dispatch(
            "request_project_upstream",
            json!({"project_id":client,"upstream_id":project}),
        )
        .await?;
    }
    let old=host.tool("create_document",json!({"project_id":design,"kind":"architecture","title":"Obsolete","body":"obsolete layout"})).await?;
    let new=host.tool("create_document",json!({"project_id":design,"kind":"architecture","title":"Layout","body":"레이아웃".repeat(900)})).await?;
    host.tool(
        "link_documents",
        json!({"project_id":design,"id":new["id"],"target_id":old["id"],"relation":"supersedes"}),
    )
    .await?;
    host.tool("create_document",json!({"project_id":policy,"kind":"guide","title":"공통","tags":["공통정책"],"body":"annual review"})).await?;
    host.tool("create_document",json!({"project_id":policy,"kind":"policy","title":"Draft","status":"draft","body":"unreleased"})).await?;
    host.tool(
        "create_document",
        json!({"project_id":other,"title":"billing","body":"extra reference"}),
    )
    .await?;
    let task=host.tool("start_task",json!({"title":"billing","project_id":client,"request_key":"common","related_project_ids":[other,other]})).await?;
    let context = &task["context"];
    assert_eq!(context["upstream_sources"].as_array().unwrap().len(), 2);
    assert_eq!(context["related_sources"].as_array().unwrap().len(), 1);
    assert!(context.to_string().contains("annual review"));
    assert!(context.to_string().contains("레이아웃"));
    assert!(!context.to_string().contains("obsolete"));
    assert!(!context.to_string().contains("unreleased"));
    assert!(context["estimated_tokens"].as_u64().unwrap() <= 6000);
    host.tool("update_document",json!({"project_id":design,"id":new["id"],"revision":new["revision"],"body":"new guidelines"})).await?;
    let key = json!({"project_id":client,"id":task["id"]});
    let current = host.tool("get_task_context", key.clone()).await?;
    assert!(current.to_string().contains("new guidelines"));
    let desktop = host
        .dispatch(
            "get_task_run",
            json!({"project_id":client,"id":task["id"],"include_start_projects":true}),
        )
        .await?;
    assert!(desktop["context"].to_string().contains("extra reference"));
    assert!(!desktop["events"].to_string().contains("extra reference"));
    host.dispatch(
        "remove_project_upstream",
        json!({"project_id":client,"upstream_id":design}),
    )
    .await?;
    assert!(
        !host
            .tool("get_task_run", key.clone())
            .await?
            .to_string()
            .contains("new guidelines")
    );
    assert!(
        host.tool(
            "create_upstream_issue",
            json!({"project_id":client,"upstream_id":design,"title":"test","body":"test"})
        )
        .await
        .is_err()
    );
    let issue = host
        .tool(
            "create_upstream_issue",
            json!({"project_id":client,"upstream_id":policy,"title":"test","body":"test"}),
        )
        .await?;
    assert_eq!(issue["project_id"], *policy);
    assert_eq!(issue["metadata"]["origin_project_id"], *client);
    assert_eq!(issue["metadata"]["issue_kind"], "question");
    Ok(())
}

#[tokio::test]
async fn multiple_git_remotes_resolve_and_unregister_independently() -> Result<()> {
    let root = tempfile::tempdir()?;
    let host = Host::open(
        root.path().join("host"),
        root.path().join("res"),
        root.path().join("bridge"),
    )?;
    let path = root.path().join("source");
    fs::create_dir(&path)?;
    let id = host.register(path).await?["id"].clone();
    for remote in [
        "git@gitlab.example:Foo/Group/One.git",
        "ssh://git@gitlab.example:2222/foo/group/one",
        "https://github.com/Org/Two.git/",
    ] {
        host.tool(
            "add_project_repository",
            json!({"project_id":id,"repository":remote}),
        )
        .await?;
    }
    let query = json!({"repository":"https://gitlab.example/foo/group/one"});
    let found = host.tool("resolve_project", query.clone()).await?;
    assert_eq!(
        found["project"]["repositories"].as_array().unwrap().len(),
        2
    );
    host.tool(
        "remove_project_repository",
        json!({"project_id":id,"repository":query["repository"]}),
    )
    .await?;
    assert_eq!(host.tool("resolve_project", query).await?["matched"], false);
    assert_eq!(
        host.tool(
            "resolve_project",
            json!({"repository":"git@github.com:org/two.git"})
        )
        .await?["project"]["id"],
        id
    );
    Ok(())
}

#[tokio::test]
async fn markdown_zip_preserves_content_and_server_exports_are_readable() -> Result<()> {
    use knowledge_host::archive::{export_bytes, read_import};
    use std::io::{Read, Write};
    let root = tempfile::tempdir()?;
    let host = Host::open(
        root.path().join("host"),
        root.path().join("res"),
        root.path().join("bridge"),
    )?;
    let mut projects = Vec::new();
    for name in ["from", "to"] {
        let path = root.path().join(name);
        fs::create_dir(&path)?;
        projects.push(host.register(path).await?["id"].clone());
    }
    let from = &projects[0];
    let to = &projects[1];
    let path = root.path().join("한글.zip");
    host.tool(
        "create_document",
        json!({"project_id":from,"title":"정책","body":"원래 내용"}),
    )
    .await?;
    let data = host
        .dispatch("export_project", json!({"project_id":from}))
        .await?;
    fs::write(&path, export_bytes(&data, true)?)?;
    let mut zip = zip::ZipArchive::new(fs::File::open(&path)?)?;
    let mut content = String::new();
    zip.by_name("documents/00001-정책.md")?
        .read_to_string(&mut content)?;
    assert!(content.contains("# 정책\n\n원래 내용"));
    let merged = json!({"project_id":to,"merge":true,"data":read_import(&path)?});
    assert_eq!(
        host.dispatch("import_project", merged.clone()).await?["document_count"],
        1
    );
    assert_eq!(host.dispatch("import_project", merged).await?["skipped"], 1);
    let server = root.path().join("server.zip");
    let mut writer = zip::ZipWriter::new(fs::File::create(&server)?);
    let options = zip::write::SimpleFileOptions::default();
    writer.start_file("../ignored.md", options)?;
    writer.write_all(b"ignored")?;
    writer.start_file("export.json", options)?;
    let date = "2026-12-30T00:00:00Z";
    serde_json::to_writer(
        &mut writer,
        &json!({"format":"knowledge-base-export","version":1,
      "documents":[{"id":"d92e3012-8867-44f4-9eca-87a14e438218","title":"서버","kind":"reference",
      "status":"active","revision":1,"content":"문서","created_at":date,"updated_at":date}]}),
    )?;
    writer.finish()?;
    assert_eq!(
        host.dispatch(
            "import_project",
            json!({"project_id":to,"merge":true,"data":read_import(&server)?})
        )
        .await?["document_count"],
        1
    );
    assert!(!root.path().join("ignored.md").exists());
    Ok(())
}
