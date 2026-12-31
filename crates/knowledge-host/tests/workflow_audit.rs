use anyhow::Result;
use knowledge_host::Host;
use serde_json::json;

#[tokio::test]
async fn mcp_lists_completed_resolutions_and_exposes_result_candidates() -> Result<()> {
    let temp = tempfile::tempdir()?;
    let root = temp.path();
    let folder = root.join("project");
    std::fs::create_dir(&folder)?;
    let host = Host::open(
        root.join("app"),
        root.join("resources"),
        root.join("knowledge-mcp"),
    )?;
    let project = host.register(folder).await?;
    let p = &project["id"];
    let discarded = host.tool("create_todo", json!({"project_id":p,"title":"Discarded","status":"completed","resolution":"dropped","resolution_note":"Out of scope"})).await?;
    let todo = host
        .tool(
            "create_todo",
            json!({"project_id":p,"title":"Storage protocol"}),
        )
        .await?;
    let request = json!({"project_id":p,"title":"Storage protocol","request_key":"storage"});
    let task = host.tool("start_task", request.clone()).await?;
    assert_eq!(task["context"]["todos"]["candidates"][0]["id"], todo["id"]);
    assert_eq!(host.tool("start_task", request).await?["id"], task["id"]);
    assert!(
        host.tool(
            "start_task",
            json!({"project_id":p,"title":"Changed","request_key":"storage"})
        )
        .await
        .is_err()
    );
    host.tool("link_task_todo", json!({"project_id":p,"id":task["id"],"todo_id":todo["id"],"session_id":task["session_id"]})).await?;
    let result = host
        .tool(
            "finish_task",
            json!({
                "project_id":p,"id":task["id"],"session_id":task["session_id"],
                "body":"We chose SQLite because it is embedded"
            }),
        )
        .await?;
    assert_eq!(
        result["decision_candidates"][0]["draft"]["title"],
        "We chose SQLite"
    );
    let dropped = host
        .tool(
            "list_todos",
            json!({"project_id":p,"status":"completed","resolution":"dropped"}),
        )
        .await?;
    assert_eq!(dropped.as_array().unwrap().len(), 1);
    assert_eq!(dropped[0]["id"], discarded["id"]);
    assert_eq!(dropped[0]["resolution_note"], "Out of scope");
    let done = host
        .dispatch(
            "list_todos",
            json!({"project_id":p,"status":"completed","resolution":"done"}),
        )
        .await?;
    assert_eq!(done.as_array().unwrap().len(), 1);
    assert_eq!(done[0]["id"], todo["id"]);
    Ok(())
}
