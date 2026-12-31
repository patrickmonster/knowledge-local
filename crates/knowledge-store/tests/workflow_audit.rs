use knowledge_store::Store;
use serde_json::{Value, json};
use tempfile::tempdir;

fn call(store: &mut Store, op: &str, args: Value) -> Value {
    store
        .call(op, args)
        .unwrap_or_else(|error| panic!("{op}: {error:#}"))
}

fn project(store: &mut Store) -> Value {
    call(
        store,
        "register_project",
        json!({"path":"/work","name":"Workflow audit"}),
    )["id"]
        .clone()
}

#[test]
fn completed_history_filters_and_edits_discard_reasons() {
    let data = tempdir().unwrap();
    let mut store = Store::open(data.path()).unwrap();
    let p = project(&mut store);
    let completed = call(
        &mut store,
        "save_todo",
        json!({"project_id":p,"title":"Done","status":"completed"}),
    );
    let dropped = call(
        &mut store,
        "save_todo",
        json!({"project_id":p,"title":"Dropped","status":"completed","resolution":"dropped","resolution_note":"Out of scope"}),
    );
    let active = call(
        &mut store,
        "save_todo",
        json!({"project_id":p,"title":"Active"}),
    );
    assert_eq!(
        call(
            &mut store,
            "list_todos",
            json!({"project_id":p,"status":"active"})
        )[0]["id"],
        active["id"]
    );
    assert_eq!(
        call(
            &mut store,
            "list_todos",
            json!({"project_id":p,"resolution":"done"})
        )[0]["id"],
        completed["id"]
    );
    let history =
        json!({"project_id":p,"status":"completed","resolution":"dropped","query":"out of scope"});
    let listed = call(&mut store, "list_todos", history.clone());
    assert_eq!(listed.as_array().unwrap().len(), 1);
    assert_eq!(listed[0]["id"], dropped["id"]);
    assert_eq!(listed[0]["resolution_note"], "Out of scope");
    assert!(listed[0]["completed_at"].is_string());
    assert!(
        store
            .call(
                "save_todo",
                json!({"project_id":p,"id":dropped["id"],"resolution_note":""})
            )
            .is_err()
    );
    call(
        &mut store,
        "save_todo",
        json!({"project_id":p,"id":dropped["id"],"resolution":"done"}),
    );
    assert_eq!(call(&mut store, "list_todos", history), json!([]));
    assert!(
        call(
            &mut store,
            "get_todo",
            json!({"project_id":p,"id":dropped["id"]})
        )["resolution_note"]
            .is_null()
    );
}

#[test]
fn finish_extracts_result_decisions_once_without_recreating_saved_documents() {
    let data = tempdir().unwrap();
    let mut store = Store::open(data.path()).unwrap();
    let p = project(&mut store);
    let task = call(
        &mut store,
        "start_task",
        json!({"project_id":p,"title":"Storage"}),
    );
    let finish = json!({
        "project_id":p,"id":task["id"],"session_id":task["session_id"],
        "body":"# 작업 결과\n- SQLite를 채택하기로 했다 이유: 설치가 간단하다\n- We chose WAL because it allows readers\n- We adopted staging\n- Tests passed",
        "decisions":"- We chose WAL because it allows readers",
        "documents":[
            {"kind":"brief","title":"Plan","body":"Roll out in phases"},
            {"kind":"decision","title":"Staging policy","sections":{"Decision":"We adopted staging"}}
        ]
    });
    let done = call(&mut store, "finish_task", finish.clone());
    let candidates = done["decision_candidates"].as_array().unwrap();
    assert_eq!(candidates.len(), 2);
    assert_eq!(candidates[0]["draft"]["title"], "We chose WAL");
    assert!(
        candidates[1]["draft"]["body"]
            .as_str()
            .unwrap()
            .contains("설치가 간단하다")
    );
    assert_eq!(
        done["metadata"]["document_ids"].as_array().unwrap().len(),
        2
    );
    assert_eq!(
        call(&mut store, "finish_task", finish)["decision_candidates"],
        done["decision_candidates"]
    );
}

#[test]
fn sorting_pending_release_preserves_automatic_completion() {
    let data = tempdir().unwrap();
    let mut store = Store::open(data.path()).unwrap();
    let p = project(&mut store);
    let todo = call(
        &mut store,
        "save_todo",
        json!({"project_id":p,"title":"Deploy"}),
    );
    let other = call(
        &mut store,
        "save_todo",
        json!({"project_id":p,"title":"Other","status":"pending_release"}),
    );
    let task = call(
        &mut store,
        "start_task",
        json!({"project_id":p,"title":"Deploy","todo_id":todo["id"]}),
    );
    call(
        &mut store,
        "finish_task",
        json!({"project_id":p,"id":task["id"],"session_id":task["session_id"],"body":"Submitted","pull_requests":["org/repo#5"]}),
    );
    let sorted = call(
        &mut store,
        "move_todo",
        json!({"project_id":p,"id":todo["id"],"status":"pending_release","before_id":other["id"]}),
    );
    assert_eq!(sorted["release_auto"], true);
    call(
        &mut store,
        "record_pr_status",
        json!({"project_id":p,"task_id":task["id"],"session_id":task["session_id"],"url":"org/repo#5","state":"merged"}),
    );
    assert_eq!(
        call(
            &mut store,
            "get_todo",
            json!({"project_id":p,"id":todo["id"]})
        )["status"],
        "completed"
    );
}

#[test]
fn stale_cleanup_rejects_a_changed_preview_without_closing_other_runs() {
    let data = tempdir().unwrap();
    let mut store = Store::open(data.path()).unwrap();
    let p = project(&mut store);
    let first = call(
        &mut store,
        "start_task",
        json!({"project_id":p,"title":"First"}),
    );
    let second = call(
        &mut store,
        "start_task",
        json!({"project_id":p,"title":"Second"}),
    );
    let db = rusqlite::Connection::open(data.path().join("knowledge.db")).unwrap();
    db.execute("UPDATE task_runs SET started_at='2000-01-01T00:00:00Z'", [])
        .unwrap();
    let preview = call(
        &mut store,
        "cleanup_stale_task_runs",
        json!({"project_id":p}),
    );
    let ids: Vec<_> = preview["tasks"]
        .as_array()
        .unwrap()
        .iter()
        .map(|task| task["id"].clone())
        .collect();
    assert_eq!(ids.len(), 2);
    call(
        &mut store,
        "close_task_run",
        json!({"project_id":p,"id":first["id"],"reason":"Handled individually"}),
    );
    assert!(
        store
            .call(
                "cleanup_stale_task_runs",
                json!({"project_id":p,"apply":true,"reason":"Old runs","expected_task_ids":ids})
            )
            .is_err()
    );
    let still_open = call(
        &mut store,
        "list_task_runs",
        json!({"project_id":p,"status":"open","older_than_days":7}),
    );
    assert_eq!(still_open[0]["id"], second["id"]);
    let closed = call(
        &mut store,
        "cleanup_stale_task_runs",
        json!({"project_id":p,"apply":true,"reason":"Old runs","expected_task_ids":[second["id"]]}),
    );
    assert_eq!(closed["tasks"][0]["status"], "abandoned");
    assert_eq!(closed["tasks"][0]["metadata"]["close_reason"], "Old runs");
}

#[test]
fn stale_detection_and_used_source_feedback_survive_reopen() {
    let data = tempdir().unwrap();
    let mut store = Store::open(data.path()).unwrap();
    let p = project(&mut store);
    let todo = call(
        &mut store,
        "save_todo",
        json!({"project_id":p,"title":"Storage protocol"}),
    );
    let abandoned_idea = call(
        &mut store,
        "save_todo",
        json!({"project_id":p,"title":"Idea","status":"idea"}),
    );
    let raw = rusqlite::Connection::open(data.path().join("knowledge.db")).unwrap();
    raw.execute(
        "UPDATE entries SET updated_at='2000-01-01T00:00:00Z' WHERE kind='todo'",
        [],
    )
    .unwrap();
    let stale = call(
        &mut store,
        "list_stale_todos",
        json!({"project_id":p,"older_than_days":7}),
    );
    assert_eq!(stale["total"], 1);
    assert_eq!(stale["todos"][0]["id"], todo["id"]);
    assert_ne!(stale["todos"][0]["id"], abandoned_idea["id"]);
    let doc = call(
        &mut store,
        "save_document",
        json!({"project_id":p,"title":"Storage protocol","body":"SQLite storage protocol","status":"active"}),
    );
    let task = call(
        &mut store,
        "start_task",
        json!({"project_id":p,"title":"Storage protocol","todo_id":todo["id"]}),
    );
    assert_eq!(
        call(
            &mut store,
            "list_stale_todos",
            json!({"project_id":p,"older_than_days":7})
        )["total"],
        0
    );
    let feedback = call(
        &mut store,
        "record_context_feedback",
        json!({
            "project_id":p,"id":task["id"],"session_id":task["session_id"],
            "used_sources":[doc["id"]],"misleading_sources":[p],"missing_knowledge":["Recovery process"]
        }),
    );
    assert!(
        feedback["offered_sources"]
            .as_array()
            .unwrap()
            .contains(&doc["id"])
    );
    drop(store);
    let mut reopened = Store::open(data.path()).unwrap();
    assert_eq!(
        call(
            &mut reopened,
            "get_task_run",
            json!({"project_id":p,"id":task["id"]})
        )["context_feedback"],
        feedback
    );
}
