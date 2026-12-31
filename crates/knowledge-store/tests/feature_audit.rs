use anyhow::Result;
use knowledge_store::Store;
use serde_json::json;

#[test]
fn decisions_suggest_cross_type_conflicts_without_a_word_match() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let mut store = Store::open(dir.path())?;
    let project =
        store.call("register_project", json!({"name":"local","path":"/local"}))?["id"].clone();
    let document = store.call("save_document", json!({
        "project_id":project,"kind":"decision","title":"Use PostgreSQL","body":"Replicate the records.",
        "status":"active","metadata":{"key":"datastore"}
    }))?;
    let entry = store.call("save_entry", json!({
        "project_id":project,"kind":"decision","title":"SQLite 채택","body":"파일 하나로 배포한다.",
        "status":"active","metadata":{"topic":" DATASTORE "}
    }))?;
    let matched = &entry["similar_decisions"][0];
    assert_eq!(matched["id"], document["id"]);
    assert_eq!(matched["kind"], "document");
    assert_eq!(matched["reason"], "possible_conflict");
    assert_eq!(matched["score"], 0.0);

    let saved = store.call(
        "save_document",
        json!({
            "project_id":project,"id":document["id"],"revision":document["revision"],
            "title":"Use PostgreSQL","body":"Replicate to a read-only follower."
        }),
    )?;
    let matched = &saved["similar_decisions"][0];
    assert_eq!(matched["id"], entry["id"]);
    assert_eq!(matched["kind"], "entry");
    assert_eq!(matched["reason"], "possible_conflict");
    Ok(())
}

#[test]
fn review_and_attachment_counts_follow_project_lifecycle() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let mut store = Store::open(dir.path())?;
    let a = store.call("register_project", json!({"name":"a","path":"/a"}))?["id"].clone();
    let b = store.call("register_project", json!({"name":"b","path":"/b"}))?["id"].clone();
    let doc = store.call(
        "save_document",
        json!({"project_id":a,"title":"draft","body":"content","status":"draft"}),
    )?;
    assert_eq!(
        store.call("count_pending_reviews", json!({"project_id":a}))?,
        1
    );
    assert_eq!(
        store.call("count_pending_reviews", json!({"project_id":b}))?,
        0
    );
    store.call("review_document", json!({
        "project_id":a,"id":doc["id"],"revision":doc["revision"],"outcome":"approve","reason":"checked"
    }))?;
    assert_eq!(
        store.call("count_pending_reviews", json!({"project_id":a}))?,
        0
    );
    let file = store.call("upload_attachment", json!({
        "project_id":a,"owner_id":doc["id"],"owner_kind":"document","name":"text.txt","data_base64":"YWJj"
    }))?;
    assert_eq!(
        store.call("attachment_storage", json!({"project_id":a}))?,
        json!({"count":1,"bytes":3})
    );
    assert_eq!(
        store.call("attachment_storage", json!({"project_id":b}))?,
        json!({"count":0,"bytes":0})
    );
    store.call(
        "delete_attachment",
        json!({
            "project_id":a,"owner_id":doc["id"],"owner_kind":"document","id":file["id"]
        }),
    )?;
    assert_eq!(
        store.call("attachment_storage", json!({"project_id":a}))?,
        json!({"count":0,"bytes":0})
    );
    Ok(())
}

#[test]
fn required_template_headings_must_be_unique_and_outside_code_examples() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let mut store = Store::open(dir.path())?;
    let project =
        store.call("register_project", json!({"name":"local","path":"/local"}))?["id"].clone();
    let mut args = json!({
        "project_id": project, "kind": "glossary", "title": "Term",
        "body": "```md\n## Definition\nfake\n```\n## Synonyms\nNone\n## Usage and examples\nExample\n## References\nNone"
    });
    assert!(
        store
            .call("create_templated_document", args.clone())
            .is_err()
    );
    args["body"] = json!(
        "## Definition\nMeaning\n## Synonyms\nNone\n## Usage and examples\nExample\n## References\nNone\n## Definition\nDuplicate"
    );
    assert!(
        store
            .call("create_templated_document", args.clone())
            .is_err()
    );
    args["body"] = json!(
        "## Definition\nMeaning\n## Synonyms\nNone\n## Usage and examples\n```md\n## Definition\nExample\n```\n## References\nNone"
    );
    assert_eq!(
        store.call("create_templated_document", args)?["status"],
        "draft"
    );
    Ok(())
}
