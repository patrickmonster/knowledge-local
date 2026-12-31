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

#[test]
fn reviews_work_areas_and_binary_backups_round_trip() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let mut db = Store::open(dir.path())?;
    let a = db.call("register_project", json!({"name":"first","path":"/test-a"}))?["id"].clone();
    let b = db.call(
        "register_project",
        json!({"name":"second","path":"/test-b"}),
    )?["id"]
        .clone();
    let area = db.call(
        "set_work_area",
        json!({"project_id":a,"name":"Checkout","assignee_label":"Kim"}),
    )?;
    let doc=db.call("create_document",json!({"project_id":a,"title":"Flow","body":"Details","metadata":{"area_id":area["id"]},"status":"draft"}))?;
    let id = &doc["id"];
    db.call(
        "review_document",
        json!({"project_id":a,"id":id,"revision":1,"outcome":"approve","reason":"Verified"}),
    )?;
    db.call(
        "assign_recheck_owner",
        json!({"project_id":a,"id":id,"interval_days":30,"assignee":"Kim"}),
    )?;
    db.call(
        "confirm_recheck",
        json!({"project_id":a,"id":id,"revision":2,"note":"Checked"}),
    )?;
    let file=db.call("upload_attachment",json!({"project_id":a,"owner_id":id,"owner_kind":"document","name":"theme.css","data_base64":"cHtjb2xvcjpyZWR9"}))?;
    let input = json!({"project_id":a,"owner_id":id,"owner_kind":"document","id":file["id"]});
    let before = db.call("download_attachment", input.clone())?;
    db.call("backup", json!({}))?;
    let backup = db.call("list_backups", json!({}))?[0]["name"].clone();
    db.call("delete_attachment", input.clone())?;
    db.call("restore_backup", json!({"name":backup}))?;
    let restored = db.call("download_attachment", input)?;
    assert_eq!(restored["data_base64"], "cHtjb2xvcjpyZWR9");
    assert_eq!(restored, before);
    let bundle = db.call("export_project", json!({"project_id":a}))?;
    assert!(!bundle.to_string().contains("cHtjb2xvcjpyZWR9"));
    let import = json!({"project_id":b,"data":bundle,"merge":true});
    db.call("import_project", import.clone())?;
    assert_eq!(db.call("import_project", import)?["document_count"], 0);
    let saved = db.call("list_documents", json!({"project_id":b}))?[0].clone();
    let areas = db.call("list_work_areas", json!({"project_id":b}))?;
    assert_eq!(areas.as_array().unwrap().len(), 1);
    assert_eq!(saved["metadata"]["area_id"], areas[0]["id"]);
    assert_ne!(areas[0]["id"], area["id"]);
    let input = json!({"project_id":b,"id":saved["id"]});
    assert_eq!(
        db.call("get_document_reviews", input.clone())?[0]["reason"],
        "Verified"
    );
    assert_eq!(
        db.call("get_recheck", input)?["history"][0]["note"],
        "Checked"
    );
    Ok(())
}
