use anyhow::Result;
use knowledge_store::Store;
use serde_json::json;

#[test]
fn server_preview_then_merge_twice_and_rollback() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let mut db = Store::open(dir.path())?;
    let id = db.call("register_project", json!({"name":"local","path":"/local"}))?["id"].clone();
    db.call(
        "create_document",
        json!({"project_id":id,"title":"keep","body":"local"}),
    )?;
    let doc_id = "a23a13d2-97db-42d8-bfcf-951dfd14a9ba";
    let date = "2026-12-31T01:00:00.123456+00:00";
    let bundle = json!({"format":"knowledge-base-export","version":1,
        "documents":[{"id":doc_id,"title":"spec","kind":"brief","content":"new",
        "status":"active","revision":3,"created_at":date,"updated_at":date,
        "revisions":[{"revision":1,"snapshot":{"title":"spec","content":"old","kind":"brief","status":"draft","updated_at":date}}]}],
        "todos":[{"id":"bedc1d3f-c665-4fa4-a910-3be398dd6f3f","title":"task","status":"in_review","priority":"high","body":"test","created_at":date,"updated_at":date}],
        "links":[]});
    let mut input = json!({"project_id":id,"merge":true,"preview":true,"data":bundle});
    let preview = db.call("import_project", input.clone())?;
    assert_eq!(preview["document_count"], 1);
    assert_eq!(preview["entry_count"], 1);
    let list = json!({"project_id":id});
    assert_eq!(
        db.call("list_documents", list.clone())?
            .as_array()
            .unwrap()
            .len(),
        1
    );
    input["preview"] = json!(false);
    let mut bad = input.clone();
    bad["data"]["links"] =
        json!([{"source_id":doc_id,"target_id":"nonexistent","relation":"related"}]);
    assert!(db.call("import_project", bad).is_err());
    assert_eq!(
        db.call("list_documents", list.clone())?
            .as_array()
            .unwrap()
            .len(),
        1
    );
    assert_eq!(db.call("import_project", input.clone())?, preview);
    let repeated = db.call("import_project", input)?;
    assert_eq!(repeated["skipped"], 2);
    let docs = db.call("list_documents", list)?;
    let imported = docs
        .as_array()
        .unwrap()
        .iter()
        .find(|v| v["title"] == "spec")
        .unwrap();
    assert_eq!(imported["revision"], 2);
    let history = db.call(
        "document_history",
        json!({"project_id":id,"id":imported["id"]}),
    )?;
    assert!(history.to_string().contains("old"));
    Ok(())
}

#[test]
fn github_import_skips_pulls_and_duplicates() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let mut db = Store::open(dir.path())?;
    let project = db.call("register_project", json!({"name":"demo","path":"/demo"}))?;
    let input = json!({"project_id":project["id"],"items":[
        {"pull_request":{}},{"title":"Report","html_url":"https://github.com/org/repo/issues/1","labels":[{"name":"bug"}]}
    ]});
    assert_eq!(
        db.call("ingest_github_issues", input.clone())?["created"],
        1
    );
    assert_eq!(db.call("ingest_github_issues", input)?["skipped"], 1);
    Ok(())
}

#[test]
fn early_document_only_exports_are_repeatable() -> Result<()> {
    let root = tempfile::tempdir()?;
    let mut db = Store::open(root.path())?;
    let project = db.call("register_project", json!({"name":"Legacy","path":"/test"}))?;
    let input = json!({"project_id":project["id"],"merge":true,"data":{
        "format":"knowledge-document-export-v1","captured_date":"2026-11-14",
        "documents":[{"kind":"brief","status":"active","title":"최초 기획","tags":["초기"],"content":"이전 자료"}]
    }});
    assert_eq!(
        db.call("import_project", input.clone())?["document_count"],
        1
    );
    assert_eq!(db.call("import_project", input)?["skipped"], 1);
    Ok(())
}
