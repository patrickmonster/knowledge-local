use anyhow::Result;
use knowledge_host::Host;
use serde_json::json;

fn setup(root: &std::path::Path) -> Result<Host> {
    for name in ["source", "target"] {
        std::fs::create_dir(root.join(name))?;
    }
    Host::open(
        root.join("app"),
        root.join("resources"),
        root.join("knowledge-mcp"),
    )
}

#[tokio::test]
async fn issue_types_areas_links_messages_and_automatic_publication() -> Result<()> {
    let root = tempfile::tempdir()?;
    let host = setup(root.path())?;
    let project = host.register(root.path().join("source")).await?;
    let p = &project["id"];
    let area = host
        .tool(
            "set_work_area",
            json!({"project_id":p,"name":"배포","assignee_label":"윤"}),
        )
        .await?;
    let document = host
        .tool(
            "create_document",
            json!({"project_id":p,"title":"Runbook","body":"Steps"}),
        )
        .await?;
    let todo = host
        .tool("create_todo", json!({"project_id":p,"title":"배포 확인"}))
        .await?;
    let task = host
        .tool(
            "start_task",
            json!({"project_id":p,"title":"점검","request_key":"audit-54","todo_id":todo["id"]}),
        )
        .await?;
    let question = host.tool("create_issue", json!({
        "project_id":p,"title":"어떻게 배포하나요?","body":"절차가 필요합니다","issue_kind":"question",
        "area_id":area["id"],"tags":["Deploy"],"document_id":document["id"],"task_id":task["id"]
    })).await?;
    let q = &question["id"];
    assert_eq!(question["metadata"]["assignee_label"], "윤");
    assert_eq!(question["metadata"]["todo_id"], todo["id"]);
    let matching = host.tool("list_issues", json!({"project_id":p,"issue_kind":"question","tag":"deploy","document_id":document["id"],"task_id":task["id"],"todo_id":todo["id"]})).await?;
    assert_eq!(matching[0]["id"], *q);

    let comment = host
        .tool(
            "comment_issue",
            json!({"project_id":p,"id":q,"body":"참고 자료"}),
        )
        .await?;
    let follow_up = host
        .tool(
            "follow_up_issue",
            json!({"project_id":p,"id":q,"body":"운영에서는요?"}),
        )
        .await?;
    let m = &follow_up["created_comment_id"];
    assert_ne!(m, &comment["created_comment_id"]);
    assert!(host.tool("edit_issue_message", json!({"project_id":p,"id":q,"message_id":m,"body":"수정","revision":comment["revision"]})).await.is_err());
    let edited = host.tool("edit_issue_message", json!({"project_id":p,"id":q,"message_id":m,"body":"운영 환경에서는요?","revision":follow_up["revision"]})).await?;
    assert_eq!(edited["comments"][1]["kind"], "follow_up");
    assert_eq!(edited["comments"][1]["history"][0]["body"], "운영에서는요?");

    let resolved = host
        .tool("resolve_issue", json!({"project_id":p,"id":q}))
        .await?;
    assert!(resolved["metadata"]["knowledge_document_id"].is_null());
    let answered = host
        .tool(
            "answer_issue",
            json!({"project_id":p,"id":q,"body":"점검 후 반영"}),
        )
        .await?;
    assert_eq!(answered["status"], "resolved");
    let generated = &answered["knowledge_document_id"];
    assert!(generated.is_string());
    let latest = host.tool("edit_issue_message", json!({"project_id":p,"id":q,"message_id":answered["answer"]["id"],"body":"승인 후 반영"})).await?;
    assert_eq!(latest["knowledge_document_id"], *generated);
    assert_eq!(latest["answer"]["history"][0]["body"], "점검 후 반영");
    let doc = host
        .tool("get_document", json!({"project_id":p,"id":generated}))
        .await?;
    assert!(doc["body"].as_str().unwrap().contains("승인 후 반영"));
    assert_eq!(doc["metadata"]["issue_id"], *q);
    let published = host
        .tool("publish_issue_answer", json!({"project_id":p,"id":q}))
        .await?;
    assert_eq!(published["revision"], latest["revision"]);
    assert_eq!(published["knowledge_document_id"], *generated);
    assert_eq!(
        host.tool("get_document", json!({"project_id":p,"id":generated}))
            .await?["revision"],
        doc["revision"]
    );

    let other = host
        .tool(
            "create_issue",
            json!({"project_id":p,"title":"두 번째 질의","body":"질문","issue_kind":"question"}),
        )
        .await?;
    host.tool(
        "answer_issue",
        json!({"project_id":p,"id":other["id"],"body":"답변"}),
    )
    .await?;
    let saved = host.dispatch("save_entry", json!({"project_id":p,"kind":"issue","id":other["id"],"title":"두 번째 질의","body":"질문","status":"resolved"})).await?;
    assert!(saved["metadata"]["knowledge_document_id"].is_string());
    let regular = host
        .tool(
            "create_issue",
            json!({"project_id":p,"title":"버그","body":"오류","issue_kind":"issue"}),
        )
        .await?;
    host.tool(
        "answer_issue",
        json!({"project_id":p,"id":regular["id"],"body":"수정"}),
    )
    .await?;
    let regular = host
        .tool(
            "update_issue",
            json!({"project_id":p,"id":regular["id"],"status":"resolved"}),
        )
        .await?;
    assert!(regular["metadata"]["knowledge_document_id"].is_null());
    Ok(())
}

#[tokio::test]
async fn issue_photo_and_github_import_storage_paths() -> Result<()> {
    let root = tempfile::tempdir()?;
    let host = setup(root.path())?;
    let project = host.register(root.path().join("source")).await?;
    let p = &project["id"];
    let issue = json!({"html_url":"https://github.com/a/b/issues/1","title":"Import me","state":"closed","labels":[{"name":"bug"}]});
    let pr = json!({"html_url":"https://github.com/a/b/pull/2","pull_request":{}});
    let page = json!({"project_id":p,"items":[issue,pr]});
    assert_eq!(
        host.dispatch("ingest_github_issues", page.clone()).await?,
        json!({"created":1,"skipped":0})
    );
    assert_eq!(
        host.dispatch("ingest_github_issues", page).await?,
        json!({"created":0,"skipped":1})
    );
    let issues = host
        .tool(
            "list_issues",
            json!({"project_id":p,"status":"closed","issue_kind":"issue","tag":"bug"}),
        )
        .await?;
    let id = &issues[0]["id"];
    assert!(id.is_string());
    let image = "R0lGODlhAQABAIAAAAAAAP///yH5BAEAAAAALAAAAAABAAEAAAIBRAA7";
    let attachment = host.tool("upload_attachment", json!({"project_id":p,"owner_kind":"issue","owner_id":id,"name":"preview.gif","data_base64":image})).await?;
    let preview = host
        .tool(
            "download_attachment",
            json!({"project_id":p,"owner_kind":"issue","owner_id":id,"id":attachment["id"]}),
        )
        .await?;
    assert_eq!(preview["mime"], "image/gif");
    assert_eq!(preview["data_base64"], image);
    assert!(host.tool("upload_attachment", json!({"project_id":p,"owner_kind":"issue","owner_id":id,"name":"not-a-photo.txt","data_base64":"aGVsbG8="})).await.is_err());
    Ok(())
}

#[tokio::test]
async fn project_context_rule_copy_and_korean_prompt_selection() -> Result<()> {
    let root = tempfile::tempdir()?;
    let host = setup(root.path())?;
    let source = host.register(root.path().join("source")).await?;
    let target = host.register(root.path().join("target")).await?;
    let p = &source["id"];
    for category in ["commit", "work", "other"] {
        host.tool(
            "create_rule",
            json!({"project_id":p,"title":category,"category":category}),
        )
        .await?;
    }
    host.tool(
        "create_rule",
        json!({"project_id":p,"title":"Archived","category":"commit","status":"archived"}),
    )
    .await?;
    let copy = json!({"project_id":p,"target_project_id":target["id"],"category":"work"});
    assert_eq!(
        host.tool("copy_rules", copy.clone()).await?["copied"][0]["metadata"]["category"],
        "work"
    );
    assert_eq!(host.tool("copy_rules", copy).await?["copied"], json!([]));

    let main = host.tool("create_task_prompt", json!({"project_id":p,"title":"운영 점검","body":"Check {{env}}",
        "metadata":{"name":"deploy-check","triggers":["배포 상태 확인","릴리스 확인"],"arguments":[{"name":"env","required":true}]}})).await?;
    let request = "상태를 배포 환경에 맞춰서 점검해줘";
    let result = host
        .tool("get_task_prompt", json!({"project_id":p,"request":request}))
        .await?;
    assert_eq!(result["id"], main["id"]);
    assert_eq!(result["missing_arguments"], json!(["env"]));
    let alt = host
        .tool(
            "create_task_prompt",
            json!({"project_id":p,"title":"별도 점검","body":"Alternative",
        "metadata":{"name":"alt-check","triggers":["배포 상태 점검"]}}),
        )
        .await?;
    let candidates = host
        .tool("get_task_prompt", json!({"project_id":p,"request":request}))
        .await?;
    assert_eq!(candidates["matched"], false);
    assert_eq!(candidates["candidates"].as_array().unwrap().len(), 2);
    let filled = host
        .tool(
            "get_task_prompt",
            json!({"project_id":p,"id":main["id"],"arguments":{"env":"prod"}}),
        )
        .await?;
    assert_eq!(filled["instructions"], "Check prod");
    assert_eq!(filled["missing_arguments"], json!([]));
    let alias = host
        .tool(
            "get_task_prompt",
            json!({"project_id":p,"request":"릴리스 확인해주세요"}),
        )
        .await?;
    assert_eq!(alias["id"], main["id"]);
    let no_match = host
        .tool(
            "get_task_prompt",
            json!({"project_id":p,"request":"deploychecklist"}),
        )
        .await?;
    assert_eq!(no_match["matched"], false);
    host.tool(
        "update_task_prompt",
        json!({"project_id":p,"id":alt["id"],"status":"archived"}),
    )
    .await?;

    let context = host
        .tool(
            "resolve_project",
            json!({"path":root.path().join("source")}),
        )
        .await?;
    assert_eq!(context["project"]["id"], *p);
    assert_eq!(context["rules"].as_array().unwrap().len(), 3);
    assert_eq!(context["task_prompts"].as_array().unwrap().len(), 1);
    assert_eq!(context["task_prompts"][0]["id"], main["id"]);
    assert!(context["task_prompts"][0]["body"].is_null());
    Ok(())
}
