use anyhow::Result;
use chrono::{DateTime, Local};
use knowledge_host::Host;
use serde_json::json;

#[tokio::test]
async fn mcp_decision_recommendations_and_review_count_share_desktop_storage() -> Result<()> {
    let tmp = tempfile::tempdir()?;
    let root = tmp.path();
    let path = root.join("project");
    std::fs::create_dir(&path)?;
    let host = Host::open(root.join("app"), root.join("resources"), root.join("mcp"))?;
    let project = host.register(path).await?["id"].clone();

    let draft = host
        .dispatch(
            "save_document",
            json!({
                "project_id":project, "kind":"decision", "title":"Use Swift",
                "body":"Native implementation", "status":"draft", "metadata":{"key":"client"}
            }),
        )
        .await?;
    assert_eq!(
        host.tool("count_pending_reviews", json!({"project_id":project}))
            .await?,
        1
    );
    let entry = host
        .tool(
            "create_decision",
            json!({
                "project_id":project, "title":"채택 언어", "body":"타입스크립트를 사용한다",
                "metadata":{"topic":"client"}
            }),
        )
        .await?;
    assert_eq!(entry["similar_decisions"][0]["reason"], "possible_conflict");
    assert_eq!(entry["similar_decisions"][0]["id"], draft["id"]);
    host.tool("review_document", json!({
        "project_id":project, "id":draft["id"], "revision":draft["revision"], "outcome":"reject", "reason":"Replaced"
    })).await?;
    assert_eq!(
        host.tool("count_pending_reviews", json!({"project_id":project}))
            .await?,
        0
    );
    assert_eq!(
        host.tool("attachment_storage", json!({"project_id":project}))
            .await?,
        json!({"count":0,"bytes":0})
    );
    Ok(())
}

#[tokio::test]
async fn mcp_filters_and_ranks_documents_with_replacement_history() -> Result<()> {
    let tmp = tempfile::tempdir()?;
    let root = tmp.path();
    let path = root.join("project");
    std::fs::create_dir(&path)?;
    let host = Host::open(root.join("app"), root.join("resources"), root.join("mcp"))?;
    let project = host.register(path).await?["id"].clone();
    let old = host
        .tool(
            "create_document",
            json!({
                "project_id":project, "title":"zebrafish zebrafish zebrafish", "body":"zebrafish",
                "metadata":{"author":"Taylor","area_id":"legacy"}
            }),
        )
        .await?;
    let new = host
        .tool(
            "create_document",
            json!({
                "project_id":project, "title":"Modern guide", "body":"zebrafish",
                "metadata":{"author":"Kim","area_id":"frontend"}
            }),
        )
        .await?;
    host.tool(
        "link_documents",
        json!({
            "project_id":project,"id":new["id"],"target_id":old["id"],"relation":"supersedes"
        }),
    )
    .await?;
    // updated_at은 UTC지만 날짜 필터는 사용자의 현지 날짜를 기준으로 한다.
    let day = DateTime::parse_from_rfc3339(new["updated_at"].as_str().unwrap())?
        .with_timezone(&Local)
        .date_naive();
    let filtered = host
        .tool(
            "list_documents",
            json!({
                "project_id":project,"author":"Kim","area_id":"frontend",
                "updated_since":day.to_string(),"updated_until":day.to_string()
            }),
        )
        .await?;
    assert_eq!(filtered.as_array().unwrap().len(), 1);
    assert_eq!(filtered[0]["id"], new["id"]);
    for adjacent in [day.pred_opt().unwrap(), day.succ_opt().unwrap()] {
        let excluded = host
            .tool(
                "list_documents",
                json!({
                    "project_id":project,"author":"Kim","area_id":"frontend",
                    "updated_since":adjacent.to_string(),"updated_until":adjacent.to_string()
                }),
            )
            .await?;
        assert_eq!(excluded, json!([]));
    }

    let search = host
        .tool(
            "search_knowledge",
            json!({
                "project_id":project,"query":"zebrafish","mode":"keyword","diagnostics":true
            }),
        )
        .await?;
    let hits = search["hits"].as_array().unwrap();
    assert_eq!(hits[0]["document_id"], new["id"]);
    assert_eq!(hits[1]["document_id"], old["id"]);
    assert_eq!(hits[1]["superseded"], true);
    Ok(())
}
