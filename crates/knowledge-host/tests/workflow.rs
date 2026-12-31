use anyhow::Result;
use knowledge_host::Host;
use serde_json::json;
use std::{fs, path::Path, time::Duration};

fn new_host(root: &Path) -> Result<Host> {
    Host::open(
        root.join("app"),
        root.join("resources"),
        root.join("knowledge-mcp"),
    )
}
#[tokio::test]
async fn desktop_to_mcp_and_recovery() -> Result<()> {
    let tmp = tempfile::tempdir()?;
    let root = tmp.path();
    let a = root.join("테스트 프로젝트");
    let b = root.join("또 다른 프로젝트");
    fs::create_dir_all(&a)?;
    fs::create_dir_all(&b)?;
    fs::write(
        a.join("main.rs"),
        "fn signin() { verify(); } fn verify() {}",
    )?;
    fs::write(a.join(".env"), "password=never-index-this")?;
    // 이전 버전의 읽기 전용 설정이 남아 있어도 쓰기가 가능해야 한다.
    fs::write(
        root.join("access.json"),
        r#"{"read_only":true,"project_id":null}"#,
    )?;
    let h = new_host(root)?;
    let project = h.register(a.clone()).await?;
    let id = &project["id"];
    let other = h.register(b).await?;
    assert!(
        h.dispatch("register_project", json!({"path":"/"}))
            .await
            .is_err()
    );
    h.tool(
        "save_memory",
        json!({"project_id":id,"title":"x","body":"y"}),
    )
    .await?;
    h.dispatch("set_mcp_access", json!({"project_id":id}))
        .await?;
    assert_eq!(
        h.tool("list_projects", json!({}))
            .await?
            .as_array()
            .unwrap()
            .len(),
        1
    );
    // 에이전트가 모든 종류를 만들고, 일부 속성만 고치고, 지울 수 있다.
    for noun in ["rule", "skill", "task_prompt", "decision", "todo", "issue"] {
        let made = h
            .tool(
                &format!("create_{noun}"),
                json!({"project_id":id,"title":"처음","body":"본문"}),
            )
            .await?;
        let key = json!({"project_id":id,"id":made["id"]});
        let edited = h
            .tool(
                &format!("update_{noun}"),
                json!({"project_id":id,"id":made["id"],"title":"수정"}),
            )
            .await?;
        assert_eq!(
            (edited["title"].as_str(), edited["body"].as_str()),
            (Some("수정"), Some("본문"))
        );
        h.tool(&format!("delete_{noun}"), key.clone()).await?;
        assert!(h.tool(&format!("get_{noun}"), key).await.is_err(), "{noun}");
    }
    let todo = h
        .tool("create_todo", json!({"project_id":id,"title":"연결 할 일"}))
        .await?;
    let run = h
        .tool(
            "start_task",
            json!({"project_id":id,"title":"작업","request_key":"crud","todo_id":todo["id"]}),
        )
        .await?;
    let run_key = json!({"project_id":id,"id":run["id"]});
    let edited = h
        .tool(
            "update_task",
            json!({"project_id":id,"id":run["id"],"title":"고친 작업"}),
        )
        .await?;
    assert_eq!(edited["title"], "고친 작업");
    h.tool("delete_task", run_key).await?;
    let todo = h
        .tool("get_todo", json!({"project_id":id,"id":todo["id"]}))
        .await?;
    assert_eq!(todo["status"], "not_started");

    let menu = h
        .tool(
            "create_menu",
            json!({"name":"고객","fields":[{"name":"담당자","type":"text"}]}),
        )
        .await?;
    let kind = format!("menu:{}", menu["id"].as_str().unwrap());
    let renamed = h
        .tool("update_menu", json!({"id":menu["id"],"name":"거래처"}))
        .await?;
    assert_eq!(renamed["fields"], menu["fields"]);
    assert_eq!(h.tool("list_menus", json!({})).await?[0]["kind"], kind);
    let doc = h
        .tool(
            "create_document",
            json!({"project_id":id,"title":"첫 거래처","body":"---\n담당자: 김\n---\n","kind":kind}),
        )
        .await?;
    let key = json!({"project_id":id,"id":doc["id"]});
    let doc = h
        .tool(
            "update_document",
            json!({"project_id":id,"id":doc["id"],"revision":doc["revision"],"title":"새 이름"}),
        )
        .await?;
    assert_eq!(doc["body"], "---\n담당자: 김\n---\n");
    assert!(h.tool("purge_document", key.clone()).await.is_err());
    h.tool("delete_document", key.clone()).await?;
    let trash = h
        .tool("list_documents", json!({"project_id":id,"trash":true}))
        .await?;
    assert_eq!(trash[0]["id"], doc["id"]);
    h.tool("restore_document", key.clone()).await?;
    h.tool("delete_document", key.clone()).await?;
    h.tool("purge_document", key.clone()).await?;
    assert!(h.tool("get_document", key).await.is_err());
    h.tool("delete_menu", json!({"id":menu["id"]})).await?;
    let renamed = h
        .tool(
            "update_project",
            json!({"project_id":id,"name":"새 프로젝트"}),
        )
        .await?;
    assert_eq!(renamed["name"], "새 프로젝트");
    assert!(
        h.tool("get_project", json!({"project_id":other["id"]}))
            .await
            .is_err()
    );
    // 내보낸 파일을 에이전트가 빈 프로젝트에 가져온다.
    let c = root.join("가져올 프로젝트");
    fs::create_dir_all(&c)?;
    let empty = h.register(c).await?;
    let bundle = root.join("bundle.json");
    let data = h
        .dispatch("export_project", json!({"project_id":id}))
        .await?;
    fs::write(&bundle, serde_json::to_vec(&data)?)?;
    h.dispatch("set_mcp_access", json!({"project_id":null}))
        .await?;
    let imported = h
        .tool(
            "import_project",
            json!({"project_id":empty["id"],"path":bundle}),
        )
        .await?;
    assert_eq!(
        imported["document_count"],
        data["documents"].as_array().unwrap().len()
    );
    assert!(
        h.tool(
            "import_project",
            json!({"project_id":empty["id"],"path":bundle}),
        )
        .await
        .is_err()
    );
    h.dispatch("set_mcp_access", json!({"project_id":id}))
        .await?;
    for hidden in [
        "create_oauth_client",
        "decide_oauth",
        "set_public_url",
        "search_ai_chats",
        "recommend_entries",
        "list_ai_chats",
        "get_ai_chat",
        "save_ai_turn",
        "delete_ai_chat",
    ] {
        assert!(h.tool(hidden, json!({})).await.is_err(), "{hidden}");
    }
    assert!(h.tool("get_mcp_status", json!({})).await.is_err());
    assert!(
        h.tool(
            "search_knowledge",
            json!({"project_id":id,"query":"test","path":"/"})
        )
        .await
        .is_err()
    );
    let document=h.tool("create_document",json!({"project_id":id,"title":"인증 가이드","body":"로그인 signin 처리","tags":["auth"]})).await?;
    let key = json!({"project_id":id,"id":document["id"]});
    assert_eq!(
        h.dispatch("get_document", key.clone()).await?["title"],
        "인증 가이드"
    );
    let status = h
        .dispatch("index_project", json!({"project_id":id}))
        .await?;
    assert!(status["symbols"].as_u64().unwrap() >= 2);
    for mode in ["keyword", "hybrid", "semantic", "graph"] {
        let results = h
            .tool(
                "search_knowledge",
                json!({"project_id":id,"query":"signin","mode":mode}),
            )
            .await?;
        assert!(!results.as_array().unwrap().is_empty(), "{mode}");
    }
    assert_eq!(
        h.tool(
            "search_knowledge",
            json!({"project_id":id,"query":"never-index-this"})
        )
        .await?,
        json!([])
    );
    let task = json!({"project_id":id,"title":"변경 확인","request_key":"abc","paths":["main.rs"]});
    let run = h.tool("start_task", task.clone()).await?;
    assert_eq!(run["id"], h.tool("start_task", task).await?["id"]);
    h.tool(
        "finish_task",
        json!({"project_id":id,"id":run["id"],"body":"정상 완료"}),
    )
    .await?;
    let backup = h.dispatch("backup", json!({})).await?;
    let file = Path::new(backup["path"].as_str().unwrap())
        .file_name()
        .unwrap();
    h.dispatch("delete_document", key.clone()).await?;
    h.dispatch("restore_backup", json!({"name":file.to_str()}))
        .await?;
    assert_eq!(
        h.dispatch("get_document", key.clone()).await?["body"],
        "로그인 signin 처리"
    );
    fs::write(a.join("AGENTS.md"), "사용자 직접 편집\n")?;
    h.dispatch(
        "save_entry",
        json!({"project_id":id,"title":"한국어","body":"한국어 사용","kind":"rule"}),
    )
    .await?;
    h.dispatch("sync_guides", json!({"project_id":id})).await?;
    let guide = fs::read_to_string(a.join("AGENTS.md"))?;
    assert!(guide.starts_with("사용자 직접 편집") && guide.contains("한국어 사용"));
    drop(h);
    let again = new_host(root)?;
    assert_eq!(
        again.tool("get_document", key).await?["title"],
        "인증 가이드"
    );
    assert_eq!(
        again
            .tool("get_task_run", json!({"project_id":id,"id":run["id"]}))
            .await?["status"],
        "completed"
    );
    assert!(
        again
            .tool("get_project", json!({"project_id":other["id"]}))
            .await
            .is_err()
    );
    Ok(())
}

#[tokio::test]
async fn watch_file_and_reconcile() -> Result<()> {
    let tmp = tempfile::tempdir()?;
    let path = tmp.path().join("workspace");
    fs::create_dir(&path)?;
    let h = new_host(tmp.path())?;
    let project = h.register(path.clone()).await?;
    let arg = json!({"project_id":project["id"]});
    h.dispatch("index_project", arg.clone()).await?;
    for count in [1, 0] {
        let file = path.join("answer.py");
        if count == 1 {
            fs::write(file, "def answer():\n    return 42\n")?;
        } else {
            fs::remove_file(file)?;
        }
        tokio::time::timeout(Duration::from_secs(15), async {
            loop {
                tokio::time::sleep(Duration::from_millis(200)).await;
                if let Ok(status) = h.dispatch("get_index_status", arg.clone()).await
                    && status["files"] == count
                {
                    break;
                }
            }
        })
        .await?;
    }
    Ok(())
}

#[tokio::test]
async fn stale_content_and_feedback() -> Result<()> {
    let tmp = tempfile::tempdir()?;
    let folder = tmp.path().join("문서");
    fs::create_dir(&folder)?;
    fs::write(folder.join("일정.md"), "# 일정\nmeetinghandout")?;
    let h = new_host(tmp.path())?;
    let p = h.register(folder).await?;
    let id = &p["id"];
    let args = json!({"project_id":id});
    let doc = h
        .dispatch(
            "save_document",
            json!({"project_id":id,"title":"임시","body":"obsoletephrase"}),
        )
        .await?;
    let memory = h
        .dispatch(
            "save_entry",
            json!({"project_id":id,"kind":"memory","title":"기억","body":"uniquememory"}),
        )
        .await?;
    h.dispatch("index_project", args.clone()).await?;
    h.dispatch("pause_index", args.clone()).await?;
    let query = |q: &str| json!({"project_id":id,"query":q,"mode":"keyword"});
    let hits = h.dispatch("search", query("meetinghandout")).await?;
    assert_eq!(hits[0]["path"], "일정.md");
    h.dispatch(
        "submit_feedback",
        json!({"project_id":id,"search_id":hits[0]["search_id"],"helpful":true}),
    )
    .await?;
    assert_eq!(
        h.dispatch("get_search_stats", args.clone()).await?["helpful"],
        1
    );
    assert_eq!(
        h.dispatch("search", query("uniquememory")).await?[0]["entry_id"],
        memory["id"]
    );
    h.dispatch("delete_entry", json!({"project_id":id,"id":memory["id"]}))
        .await?;
    h.dispatch("delete_document", json!({"project_id":id,"id":doc["id"]}))
        .await?;
    for word in ["uniquememory", "obsoletephrase"] {
        assert_eq!(h.dispatch("search", query(word)).await?, json!([]));
    }
    assert_eq!(
        h.dispatch("get_index_status", args.clone()).await?["state"],
        "paused"
    );
    assert_eq!(h.dispatch("resume_index", args).await?["state"], "queued");
    Ok(())
}

#[tokio::test]
async fn performance_settings_are_validated_persisted_and_restored() -> Result<()> {
    let tmp = tempfile::tempdir()?;
    let host = new_host(tmp.path())?;
    for (mode, threads, batch) in [
        ("power_saver", 1, 2),
        ("low_memory", 2, 1),
        ("balanced", 3, 4),
        ("high_performance", 6, 8),
        ("custom", 5, 7),
    ] {
        host.dispatch(
            "save_settings",
            json!({"performance_mode":mode,"inference_threads":5,"embedding_batch_size":7}),
        )
        .await?;
        let status = host.dispatch("get_embedding_status", json!({})).await?;
        assert_eq!(status["inference_threads"], threads);
        assert_eq!(status["embedding_batch_size"], batch);
    }
    for invalid in [
        json!({"performance_mode":"other"}),
        json!({"inference_threads":17}),
        json!({"embedding_batch_size":0}),
        json!({"inference_threads":1.5}),
    ] {
        assert!(host.dispatch("save_settings", invalid).await.is_err());
    }
    host.dispatch("save_settings", json!({"language":"en"}))
        .await?;
    let backup = host.dispatch("backup", json!({})).await?;
    let name = Path::new(backup["path"].as_str().unwrap())
        .file_name()
        .unwrap()
        .to_str()
        .unwrap();
    host.dispatch("save_settings", json!({"performance_mode":"balanced"}))
        .await?;
    host.dispatch("restore_backup", json!({"name":name}))
        .await?;
    let status = host.dispatch("get_embedding_status", json!({})).await?;
    assert_eq!(status["inference_threads"], 5);
    drop(host);
    let again = new_host(tmp.path())?;
    let status = again.dispatch("get_embedding_status", json!({})).await?;
    assert_eq!(status["embedding_batch_size"], 7);
    assert_eq!(
        again.dispatch("get_settings", json!({})).await?["language"],
        "en"
    );
    Ok(())
}

#[tokio::test]
async fn knowledge_tools_enforce_target_project_scope_and_return_prompt_matches() -> Result<()> {
    let temp = tempfile::tempdir()?;
    let source = temp.path().join("source");
    let target = temp.path().join("target");
    fs::create_dir_all(&source)?;
    fs::create_dir_all(&target)?;
    let host = new_host(temp.path())?;
    let source = host.register(source).await?;
    let target = host.register(target).await?;
    host.tool(
        "create_rule",
        json!({"project_id":source["id"],"title":"Verify tests","category":"quality"}),
    )
    .await?;
    host.dispatch("set_mcp_access", json!({"project_id":source["id"]}))
        .await?;
    let copy =
        json!({"project_id":source["id"],"target_project_id":target["id"],"category":"quality"});
    assert!(host.tool("copy_rules", copy.clone()).await.is_err());
    host.dispatch("set_mcp_access", json!({"project_id":null}))
        .await?;
    assert_eq!(
        host.tool("copy_rules", copy).await?["copied"][0]["title"],
        "Verify tests"
    );
    host.tool("create_task_prompt", json!({"project_id":source["id"],"title":"Release status","body":"Check {{env}}",
        "metadata":{"name":"release-status","triggers":["배포 상태"],"arguments":[{"name":"env","required":true}]}})).await?;
    let prompt = host.tool("get_task_prompt", json!({"project_id":source["id"],"request":"배포 상태 알려줘","arguments":{"env":"prod"}})).await?;
    assert_eq!(prompt["instructions"], "Check prod");
    assert!(
        host.tool("list_callable_triggers", json!({"project_id":source["id"]}))
            .await?[0]["body"]
            .is_null()
    );
    Ok(())
}

#[tokio::test]
async fn deployed_pr_reconciles_through_host_without_a_github_fetch() -> Result<()> {
    let tmp = tempfile::tempdir()?;
    let root = tmp.path();
    let h = new_host(root)?;
    let path = root.join("project");
    fs::create_dir(&path)?;
    let project = h.register(path).await?;
    let p = &project["id"];
    h.dispatch(
        "connect_github",
        json!({"project_id":p,"repository":"org/repo"}),
    )
    .await?;
    let todo = h
        .tool("create_todo", json!({"project_id":p,"title":"Release"}))
        .await?;
    let task = h
        .tool(
            "start_task",
            json!({
                "project_id":p,"title":"Release","request_key":"release","todo_id":todo["id"]
            }),
        )
        .await?;
    let taken = h
        .tool(
            "resume_task",
            json!({
                "project_id":p,"id":task["id"],"takeover_session_id":task["session_id"]
            }),
        )
        .await?;
    for session in [json!(null), task["session_id"].clone()] {
        let mut args = json!({"project_id":p,"id":task["id"]});
        if !session.is_null() {
            args["session_id"] = session;
        }
        assert!(h.tool("cancel_task", args).await.is_err());
    }
    h.tool(
        "finish_task",
        json!({
            "project_id":p,"id":task["id"],"session_id":taken["session_id"],
            "body":"Ready","pull_requests":["org/repo#1"]
        }),
    )
    .await?;
    let issue = h.tool("create_issue", json!({
        "project_id":p,"title":"Sign-off","body":"Waiting","todo_id":todo["id"],"blocking":true
    })).await?;
    h.dispatch(
        "record_pr_status",
        json!({
            "project_id":p,"task_id":task["id"],"session_id":taken["session_id"],
            "url":"org/repo#1","state":"deployed"
        }),
    )
    .await?;
    assert_eq!(
        h.dispatch("check_task_deployments", json!({"project_id":p}))
            .await?["updated"],
        0
    );
    h.tool("resolve_issue", json!({"project_id":p,"id":issue["id"]}))
        .await?;
    let poll = h
        .dispatch("check_task_deployments", json!({"project_id":p}))
        .await?;
    assert_eq!(poll, json!({"checked":0,"updated":1,"failed":0}));
    assert_eq!(
        h.tool("get_todo", json!({"project_id":p,"id":todo["id"]}))
            .await?["status"],
        "completed"
    );
    Ok(())
}

#[tokio::test]
async fn menu_input_and_record_layout_round_trip() -> Result<()> {
    let tmp = tempfile::tempdir()?;
    let host = new_host(tmp.path())?;
    let html = "<section><menu-field name='코드'></menu-field></section>";
    let tool = json!({"label":"오늘","packages":["dayjs@1.11.13"],"code":"return {message:libs.dayjs.default().format('YYYY-MM-DD')}"});
    let menu = host
        .tool(
            "create_menu",
            json!({"name":"기록","html":html,"tool":tool,"layout":"table","fields":[{"name":"코드","type":"barcode"}]}),
        )
        .await?;
    for invalid in ["progress", "unknown"] {
        assert!(
            host.tool("update_menu", json!({"id":menu["id"],"layout":invalid}))
                .await
                .is_err()
        );
    }
    let changed = host
        .tool(
            "update_menu",
            json!({"id":menu["id"],"layout":"progress","fields":[{"name":"코드","type":"barcode"},
                {"name":"단계","type":"select","options":["대기","완료"]}]}),
        )
        .await?;
    assert_eq!(changed["html"], html);
    assert_eq!(changed["tool"], tool);
    let mut fields = changed["fields"].clone();
    fields[0]["label"] = json!("제품 코드");
    let relabeled = host
        .tool("update_menu", json!({"id":menu["id"], "fields":fields}))
        .await?;
    assert_eq!(relabeled["fields"][0]["name"], "코드");
    assert_eq!(relabeled["fields"][0]["label"], "제품 코드");
    assert_eq!(relabeled["html"], html);
    for label in [json!("단계"), json!(" "), json!(42)] {
        fields[0]["label"] = label;
        assert!(
            host.tool("update_menu", json!({"id":menu["id"],"fields":fields}))
                .await
                .is_err()
        );
    }
    for patch in [
        json!({"fields":[],"layout":"table"}),
        json!({"layout":"list"}),
        json!({"tool":{"label":"invalid","packages":["https://example.org/a@1.2.3"],"code":"return {}"}}),
    ] {
        let mut args = patch;
        args["id"] = menu["id"].clone();
        assert!(host.tool("update_menu", args).await.is_err());
    }
    assert_eq!(host.tool("list_menus", json!({})).await?[0]["tool"], tool);
    let cleared = host
        .tool("update_menu", json!({"id":menu["id"],"tool":{}}))
        .await?;
    assert!(cleared.get("tool").is_none());
    assert_eq!(
        host.tool("list_menus", json!({})).await?[0]["layout"],
        "progress"
    );
    let dir = tmp.path().join("records");
    let other_dir = tmp.path().join("other");
    fs::create_dir_all(&dir)?;
    fs::create_dir_all(&other_dir)?;
    let project = host.register(dir).await?;
    let other = host.register(other_dir).await?;
    let kind = format!("menu:{}", menu["id"].as_str().unwrap());
    for step in ["대기", "완료"] {
        host.dispatch(
            "save_document",
            json!({"project_id":project["id"],"kind":kind,"title":"00123",
                "body":format!("---\n코드: 00123\n단계: {step}\n---\n\n")}),
        )
        .await?;
    }
    let records = host
        .dispatch(
            "list_documents",
            json!({"project_id":project["id"],"kind":kind,"query":"00123","literal":true}),
        )
        .await?;
    assert_eq!(records.as_array().unwrap().len(), 2);
    assert_ne!(records[0]["id"], records[1]["id"]);
    assert_ne!(records[0]["body"], records[1]["body"]);
    let empty = host
        .dispatch(
            "list_documents",
            json!({"project_id":other["id"],"kind":kind}),
        )
        .await?;
    assert_eq!(empty, json!([]));
    Ok(())
}

#[tokio::test]
async fn schedule_views_share_the_existing_menu() -> Result<()> {
    let tmp = tempfile::tempdir()?;
    let host = new_host(tmp.path())?;
    let menu = host.tool("create_menu", json!({"name":"일정","layout":"table","fields":[
        {"name":"시작일","type":"date"},{"name":"종료일","type":"date"},{"name":"상태","type":"text"}
    ]})).await?;
    let config = json!({"startField":"시작일","endField":"종료일","statusField":"상태","defaultZoom":"week","colors":{"완료":"#10B981"}});
    let updated = host
        .tool(
            "update_menu",
            json!({"id":menu["id"],"layout":"gantt","layoutConfig":config}),
        )
        .await?;
    assert_eq!(updated["views"]["table"], json!({}));
    assert_eq!(updated["fields"], menu["fields"]);
    for invalid in [
        json!({"startField":"unknown"}),
        json!({"colors":{"완료":"red"}}),
        json!({"defaultZoom":"year"}),
        json!({"editable":"yes"}),
    ] {
        assert!(
            host.tool(
                "update_menu",
                json!({"id":menu["id"],"layoutConfig":invalid})
            )
            .await
            .is_err()
        );
    }
    host.tool("update_menu", json!({"id":menu["id"],"layout":"calendar"}))
        .await?;
    let listed = host.tool("list_menus", json!({})).await?;
    assert_eq!(listed[0]["views"]["gantt"], config);
    assert_eq!(listed[0]["layout"], "calendar");
    let restored = host
        .tool("update_menu", json!({"id":menu["id"],"layout":"gantt"}))
        .await?;
    assert_eq!(restored["layoutConfig"], config);
    Ok(())
}
