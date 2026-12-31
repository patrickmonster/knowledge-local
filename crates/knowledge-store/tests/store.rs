use knowledge_store::Store;
use serde_json::{Value, json};
use std::{fs, path::Path};
use tempfile::tempdir;

fn call(store: &mut Store, operation: &str, args: Value) -> Value {
    store
        .call(operation, args)
        .unwrap_or_else(|error| panic!("{operation}: {error:#}"))
}

fn project(store: &mut Store, path: &str) -> String {
    call(
        store,
        "register_project",
        json!({"name": "한글 프로젝트", "path": path}),
    )["id"]
        .as_str()
        .unwrap()
        .into()
}

fn id(value: &Value) -> &str {
    value["id"].as_str().unwrap()
}

#[test]
fn documents_persist_and_detect_concurrent_updates() {
    let data = tempdir().unwrap();
    let mut first = Store::open(data.path()).unwrap();
    let project_id = project(&mut first, "/work/한글 이름");
    assert_eq!(project(&mut first, "/work/한글 이름"), project_id);
    let alternate = call(
        &mut first,
        "register_project_path",
        json!({
            "project_id": project_id, "path": "/work/다른 작업 트리", "git_branch": "topic"
        }),
    );
    assert_eq!(alternate["paths"].as_array().unwrap().len(), 2);
    let doc = call(
        &mut first,
        "save_document",
        json!({
            "project_id": project_id, "title": "초기 개요", "body": "# 목적\n기본 문서", "tags": ["설계", "Tech", "tech"]
        }),
    );
    let doc_id = id(&doc);
    assert_eq!(doc["tags"], json!(["tech", "설계"]));
    let mut second = Store::open(data.path()).unwrap();
    let edited = call(
        &mut second,
        "save_document",
        json!({
            "project_id": project_id, "id": doc_id, "title": "수정 개요", "body": "# 목적\n변경 문서", "revision": 1
        }),
    );
    assert_eq!(edited["revision"], 2);
    let stale = first.call("save_document", json!({
        "project_id": project_id, "id": doc_id, "title": "충돌", "body": "오래된 변경", "revision": 1
    })).unwrap_err();
    assert!(stale.to_string().contains("수정 충돌"));
    let diff = call(
        &mut first,
        "diff_document_versions",
        json!({
            "project_id": project_id, "id": doc_id, "from_revision": 1, "to_revision": 2
        }),
    );
    assert_eq!(diff["changes"][0]["kind"], "equal");
    assert_eq!(diff["changes"][1]["kind"], "delete");
    assert_eq!(diff["changes"][2]["kind"], "insert");
    let restored = call(
        &mut first,
        "restore_version",
        json!({
            "project_id": project_id, "id": doc_id, "revision": 1, "expected_revision": 2
        }),
    );
    assert_eq!(restored["revision"], 3);
    assert_eq!(restored["body"], doc["body"]);
    call(
        &mut first,
        "delete_document",
        json!({"project_id": project_id, "id": doc_id, "revision": 3}),
    );
    assert_eq!(
        call(
            &mut first,
            "list_documents",
            json!({"project_id": project_id})
        ),
        json!([])
    );
    assert_eq!(
        call(
            &mut first,
            "list_documents",
            json!({"project_id": project_id, "trash": true})
        )[0]["id"],
        doc_id
    );
    assert_eq!(
        call(
            &mut first,
            "search_documents",
            json!({"project_id": project_id, "query": "기본 문서"})
        ),
        json!([])
    );
    call(
        &mut first,
        "restore_document",
        json!({"project_id": project_id, "id": doc_id, "revision": 4}),
    );
    drop(second);
    drop(first);

    let mut reopened = Store::open(data.path()).unwrap();
    let result = call(
        &mut reopened,
        "search_documents",
        json!({"project_id": project_id, "query": "기본 문서"}),
    );
    assert_eq!(result[0]["id"], doc_id);
    let history = call(
        &mut reopened,
        "document_history",
        json!({"project_id": project_id, "id": doc_id}),
    );
    assert_eq!(history[0]["action"], "restore");
    assert_eq!(history.as_array().unwrap().len(), 5);
    let other_id = project(&mut reopened, "/work/다른 프로젝트");
    assert_eq!(
        call(
            &mut reopened,
            "list_documents",
            json!({"project_id": other_id})
        ),
        json!([])
    );
    assert!(
        reopened
            .call(
                "get_document",
                json!({"project_id": other_id, "id": doc_id})
            )
            .is_err()
    );
}

#[test]
fn document_search_and_links_follow_active_documents() {
    let data = tempdir().unwrap();
    let mut store = Store::open(data.path()).unwrap();
    let project_id = project(&mut store, "/work");
    let source = call(
        &mut store,
        "save_document",
        json!({
            "project_id": project_id, "title": "설계 메모", "body": "긴설계문서 [[API 사양|새 API]] [[미작성]]",
            "tags": ["설계"]
        }),
    );
    let target = call(
        &mut store,
        "save_document",
        json!({
            "project_id": project_id, "title": "API 사양", "body": "UTF-8 JSON Schema"
        }),
    );
    let partial = call(
        &mut store,
        "search_documents",
        json!({
            "project_id": project_id, "query": "설계문서"
        }),
    );
    assert_eq!(partial[0]["id"], id(&source));
    let fts = call(
        &mut store,
        "search_documents",
        json!({
            "project_id": project_id, "query": "schema ut"
        }),
    );
    assert_eq!(fts[0]["id"], id(&target));
    let grep = call(
        &mut store,
        "grep_documents",
        json!({
            "project_id": project_id, "query": "UTF-8"
        }),
    );
    assert_eq!(grep[0]["id"], id(&target));
    let links = call(
        &mut store,
        "get_document_links",
        json!({"project_id": project_id, "id": id(&source)}),
    );
    assert_eq!(links["links"][0]["id"], id(&target));
    assert_eq!(links["unresolved"], json!(["미작성"]));
    let backlinks = call(
        &mut store,
        "get_document_links",
        json!({"project_id": project_id, "id": id(&target)}),
    );
    assert_eq!(backlinks["backlinks"][0]["id"], id(&source));
    call(
        &mut store,
        "link_documents",
        json!({"project_id": project_id, "id": id(&source), "target_id": id(&target)}),
    );
    let explicit = call(
        &mut store,
        "get_document",
        json!({"project_id": project_id, "id": id(&source)}),
    );
    assert_eq!(explicit["document_links"], json!([id(&target)]));
    call(
        &mut store,
        "delete_document",
        json!({"project_id": project_id, "id": id(&target)}),
    );
    let links = call(
        &mut store,
        "get_document_links",
        json!({"project_id": project_id, "id": id(&source)}),
    );
    assert_eq!(links["links"], json!([]));
    assert_eq!(links["unresolved"], json!(["API 사양", "미작성"]));
    assert_eq!(
        call(&mut store, "list_tags", json!({"project_id": project_id})),
        json!([{"tag": "설계", "count": 1}])
    );
}

#[test]
fn task_retries_conflicts_blockers_and_handoff_are_persisted() {
    let data = tempdir().unwrap();
    let mut store = Store::open(data.path()).unwrap();
    let project_id = project(&mut store, "/work");
    for body in ["한국어로 응답", "영어로 응답"] {
        call(
            &mut store,
            "save_entry",
            json!({
                "project_id": project_id, "kind": "rule", "title": "언어", "body": body
            }),
        );
    }
    let todo = call(
        &mut store,
        "save_entry",
        json!({
            "project_id": project_id, "kind": "todo", "title": "작업", "body": ""
        }),
    );
    let note = call(
        &mut store,
        "save_document",
        json!({
            "project_id": project_id, "title": "인증 문서", "body": "인증 안내"
        }),
    );
    let first_input = json!({
        "project_id": project_id, "title": "인증 작업", "request_key": "first", "branch": "topic", "paths": ["src/auth"]
    });
    let first = call(&mut store, "start_task", first_input.clone());
    let retry = call(&mut store, "start_task", first_input);
    assert_eq!(id(&first), id(&retry));
    assert_eq!(first["warnings"][0]["kind"], "rule_conflict");
    assert!(
        first["context"]["sources"]
            .as_array()
            .unwrap()
            .iter()
            .any(|source| {
                source["kind"] == "document"
                    && source["id"] == id(&note)
                    && source["instruction"] == false
            })
    );
    let issue = call(
        &mut store,
        "save_entry",
        json!({
            "project_id": project_id, "kind": "issue", "title": "결정 대기", "body": "의사결정 필요",
            "blocking": true, "todo_id": id(&todo)
        }),
    );
    let second = call(
        &mut store,
        "start_task",
        json!({
            "project_id": project_id, "title": "관련 작업", "request_key": "second", "branch": "topic",
            "paths": ["src\\auth\\main.rs"], "todo_id": id(&todo)
        }),
    );
    assert_eq!(second["status"], "blocked");
    assert_eq!(second["blockers"][0]["issue_id"], id(&issue));
    assert_eq!(second["warnings"][0]["reasons"], json!(["branch", "paths"]));
    assert!(
        store
            .call(
                "finish_task",
                json!({
                    "project_id": project_id, "id": id(&second), "body": "결과", "session_id": second["session_id"]
                })
            )
            .is_err()
    );
    call(
        &mut store,
        "save_entry",
        json!({
            "project_id": project_id, "id": id(&issue), "kind": "issue", "title": "결정 완료",
            "body": "의사결정 완료", "status": "resolved"
        }),
    );

    drop(store);
    let mut store = Store::open(data.path()).unwrap();
    let resumed = call(
        &mut store,
        "resume_task",
        json!({"project_id": project_id, "id": id(&second), "takeover_session_id": second["session_id"]}),
    );
    assert_eq!(resumed["status"], "in_progress");
    assert_ne!(resumed["session_id"], second["session_id"]);
    assert_eq!(resumed["blockers"], json!([]));
    let finish = json!({"project_id": project_id, "id": id(&second), "body": "완료 및 확인", "session_id": resumed["session_id"]});
    let completed = call(&mut store, "finish_task", finish.clone());
    assert_eq!(completed["status"], "completed");
    assert_eq!(call(&mut store, "finish_task", finish), completed);
    let run = call(
        &mut store,
        "get_task_run",
        json!({"project_id": project_id, "task_id": id(&second)}),
    );
    assert_eq!(run["events"].as_array().unwrap().len(), 3);
    let history_id = completed["metadata"]["history_document_id"]
        .as_str()
        .unwrap();
    let document = call(
        &mut store,
        "get_document",
        json!({"project_id": project_id, "id": history_id}),
    );
    assert_eq!(document["kind"], "history");
    assert_eq!(document["body"], "완료 및 확인");
    assert_eq!(
        call(
            &mut store,
            "list_entries",
            json!({"project_id": project_id, "kind": "todo"})
        )[0]["status"],
        "completed"
    );
}

#[test]
fn backup_restores_wal_data_and_retains_current_state_separately() {
    let data = tempdir().unwrap();
    let mut store = Store::open(data.path()).unwrap();
    let project_id = project(&mut store, "/work");
    call(
        &mut store,
        "save_settings",
        json!({"theme": "dark", "language": "ko"}),
    );
    let snapshot = call(&mut store, "backup", json!({}));
    assert!(Path::new(snapshot["path"].as_str().unwrap()).is_file());
    let listed = call(&mut store, "list_backups", json!({}));
    let name = listed[0]["name"].as_str().unwrap();
    call(&mut store, "save_settings", json!({"theme": "light"}));
    let later = call(
        &mut store,
        "save_document",
        json!({
            "project_id": project_id, "title": "이후 작성", "body": ""
        }),
    );
    assert!(
        store
            .call("restore_backup", json!({"name": "../knowledge.db"}))
            .is_err()
    );
    fs::write(
        data.path().join("backups/knowledge-invalid.sqlite3"),
        b"invalid",
    )
    .unwrap();
    assert!(
        store
            .call(
                "restore_backup",
                json!({"name": "knowledge-invalid.sqlite3"})
            )
            .is_err()
    );
    assert_eq!(
        call(&mut store, "get_settings", json!({}))["theme"],
        "light"
    );
    let restored = call(&mut store, "restore_backup", json!({"name": name}));
    let safety = Path::new(restored["safety_backup"].as_str().unwrap())
        .file_name()
        .unwrap()
        .to_str()
        .unwrap();
    assert_eq!(
        call(&mut store, "get_settings", json!({})),
        json!({"theme": "dark", "language": "ko"})
    );
    assert!(
        store
            .call(
                "get_document",
                json!({"project_id": project_id, "id": id(&later)})
            )
            .is_err()
    );
    call(&mut store, "restore_backup", json!({"name": safety}));
    assert_eq!(
        call(&mut store, "get_settings", json!({}))["theme"],
        "light"
    );
    assert_eq!(
        call(
            &mut store,
            "get_document",
            json!({"project_id": project_id, "id": id(&later)})
        )["title"],
        "이후 작성"
    );
}

#[test]
fn automatic_backup_uses_retention_and_interval() {
    let data = tempdir().unwrap();
    let mut store = Store::open(data.path()).unwrap();
    assert!(call(&mut store, "backup_if_due", json!({})).is_null());
    call(
        &mut store,
        "save_settings",
        json!({"backup_interval_hours": 1, "backup_retention": 1}),
    );
    assert!(call(&mut store, "backup_if_due", json!({}))["path"].is_string());
    assert!(call(&mut store, "backup_if_due", json!({})).is_null());
    call(&mut store, "backup", json!({}));
    let files = call(&mut store, "list_backups", json!({}));
    assert_eq!(files.as_array().unwrap().len(), 1);
}

#[test]
fn portable_project_restores_versions_links_and_entries_atomically() {
    let data = tempdir().unwrap();
    let mut store = Store::open(data.path()).unwrap();
    let source = project(&mut store, "/work/비공개 경로");
    let target = project(&mut store, "/work/대상 프로젝트");
    let first = call(
        &mut store,
        "save_document",
        json!({
            "project_id": source, "title": "수집 노트", "body": "# 원본\n[[연결 문서]]\n/work/비공개 경로/config\npassword = synthetic-only-credential",
            "tags": ["설계"], "metadata": {"path": "/root/private.txt", "summary": "작업 참고용"}
        }),
    );
    let second = call(
        &mut store,
        "save_document",
        json!({
            "project_id": source, "title": "연결 문서", "body": "원본"
        }),
    );
    call(
        &mut store,
        "save_document",
        json!({
            "project_id": source, "id": id(&first), "revision": 1, "title": "수집 노트", "body": "# 현재\n[[연결 문서]]"
        }),
    );
    call(
        &mut store,
        "link_documents",
        json!({"project_id": source, "id": id(&first), "target_id": id(&second)}),
    );
    call(
        &mut store,
        "save_entry",
        json!({
            "project_id": source, "kind": "rule", "title": "언어", "body": "한국어로 응답"
        }),
    );
    let todo = call(
        &mut store,
        "save_entry",
        json!({"project_id": source, "kind": "todo", "title": "할 일", "body": ""}),
    );
    let task = call(
        &mut store,
        "start_task",
        json!({
            "project_id": source, "title": "작업 시작", "todo_id": id(&todo),
            "worktree": "/work/비공개 경로", "paths": ["/work/비공개 경로/src"]
        }),
    );
    assert_eq!(task["status"], "in_progress");
    let bundle = call(&mut store, "export_project", json!({"project_id": source}));
    let portable = serde_json::to_string(&bundle).unwrap();
    assert!(!portable.contains("비공개 경로"));
    assert!(!portable.contains("synthetic-only-credential"));
    assert!(!portable.contains("/root/private.txt"));
    assert!(!portable.contains("worktree"));
    assert!(portable.contains("비밀 정보 제거됨"));

    let mut invalid = bundle.clone();
    invalid["links"][0]["target_id"] = json!("missing");
    assert!(
        store
            .call(
                "import_project",
                json!({"project_id": target, "data": invalid})
            )
            .is_err()
    );
    assert_eq!(
        call(&mut store, "list_documents", json!({"project_id": target})),
        json!([])
    );
    assert_eq!(
        call(
            &mut store,
            "list_entries",
            json!({"project_id": target, "kind": "rule"})
        ),
        json!([])
    );

    let mut unsafe_metadata = bundle.clone();
    unsafe_metadata["documents"][0]["versions"][0]["metadata"]["path"] = json!("../../config.json");
    assert!(
        store
            .call(
                "import_project",
                json!({"project_id": target, "data": unsafe_metadata})
            )
            .is_err()
    );
    let result = call(
        &mut store,
        "import_project",
        json!({"project_id": target, "data": bundle}),
    );
    assert_eq!(
        result,
        json!({"document_count": 2, "entry_count": 3, "link_count": 1, "task_count": 1})
    );
    assert!(
        store
            .call(
                "import_project",
                json!({"project_id": target, "data": bundle})
            )
            .is_err()
    );

    let imported = call(&mut store, "list_documents", json!({"project_id": target}));
    let items = imported.as_array().unwrap();
    let restored = items
        .iter()
        .find(|item| item["title"] == "수집 노트")
        .unwrap();
    let link = items
        .iter()
        .find(|item| item["title"] == "연결 문서")
        .unwrap();
    assert_ne!(id(restored), id(&first));
    assert_eq!(restored["revision"], 2);
    assert_eq!(restored["tags"], json!(["설계"]));
    assert_eq!(restored["document_links"], json!([id(link)]));
    let versions = call(
        &mut store,
        "document_history",
        json!({"project_id": target, "id": id(restored)}),
    );
    assert_eq!(versions.as_array().unwrap().len(), 2);
    assert!(
        versions[1]["body"]
            .as_str()
            .unwrap()
            .contains("비밀 정보 제거됨")
    );
    let rule = call(
        &mut store,
        "list_entries",
        json!({"project_id": target, "kind": "rule"}),
    );
    assert_eq!(rule[0]["status"], "draft");
    let tasks = call(
        &mut store,
        "list_entries",
        json!({"project_id": target, "kind": "task"}),
    );
    let imported_run = call(
        &mut store,
        "get_task_run",
        json!({"project_id": target, "id": id(&tasks[0])}),
    );
    let resumed = call(
        &mut store,
        "resume_task",
        json!({"project_id": target, "id": id(&tasks[0]), "takeover_session_id": imported_run["session_id"]}),
    );
    assert_eq!(resumed["status"], "in_progress");
    assert_ne!(resumed["todo_id"], id(&todo));
}

#[test]
fn memory_rejects_credentials_before_persisting() {
    let data = tempdir().unwrap();
    let mut store = Store::open(data.path()).unwrap();
    let project_id = project(&mut store, "/work");
    let bad = store.call(
        "save_entry",
        json!({
            "project_id": project_id, "kind": "memory", "title": "개발 설정",
            "body": "session_token = example-test-secret"
        }),
    );
    assert!(bad.unwrap_err().to_string().contains("인증 정보"));
    let entries = call(
        &mut store,
        "list_entries",
        json!({"project_id": project_id, "kind": "memory"}),
    );
    assert_eq!(entries, json!([]));
}

#[test]
fn search_stats_aggregate_scoped_feedback_and_keep_query_logging_opt_in() {
    let data = tempdir().unwrap();
    let mut store = Store::open(data.path()).unwrap();
    let project_id = project(&mut store, "/work/검색 프로젝트");
    let other = project(&mut store, "/work/별도 프로젝트");
    let record = |store: &mut Store, query: &str, mode: &str, results: i64, ms: f64| {
        call(
            store,
            "record_search",
            json!({
                "project_id": project_id, "mode": mode, "query": query, "result_count": results, "elapsed_ms": ms
            }),
        )
    };
    let initial = record(&mut store, "기본 비저장", "keyword", 0, 12.0);
    call(
        &mut store,
        "save_settings",
        json!({"search_log_queries": true}),
    );
    let opt_in = record(&mut store, "공개 검색어", "semantic", 3, 20.0);
    let sensitive = record(
        &mut store,
        "password=synthetic-token-123",
        "semantic",
        2,
        40.0,
    );
    let local = record(&mut store, "/work/검색 프로젝트 설정", "keyword", 2, 28.0);
    let mark = json!({"project_id": project_id, "search_id": id(&opt_in), "helpful": false});
    let first = call(&mut store, "submit_feedback", mark);
    let feedback = call(
        &mut store,
        "submit_feedback",
        json!({
            "project_id": project_id, "search_id": id(&opt_in), "helpful": true, "body": "session_token=synthetic-feedback"
        }),
    );
    assert_eq!(first, feedback);
    assert!(
        store
            .call(
                "submit_feedback",
                json!({"project_id": other, "search_id": id(&opt_in), "helpful": true})
            )
            .is_err()
    );

    let stats = call(
        &mut store,
        "get_search_stats",
        json!({"project_id": project_id}),
    );
    assert_eq!(stats["searches"], 4);
    assert_eq!(stats["failed"], 1);
    assert_eq!(stats["helpful"], 1);
    assert_eq!(stats["avg_ms"], 25.0);
    assert_eq!(stats["p95_ms"], 40.0);
    assert_eq!(stats["by_mode"][0]["mode"], "keyword");
    assert_eq!(stats["by_mode"][0]["p95_ms"], 28.0);
    assert_eq!(
        call(&mut store, "get_search_stats", json!({"project_id": other}))["searches"],
        0
    );

    let db = rusqlite::Connection::open(data.path().join("knowledge.db")).unwrap();
    let persisted_query = |id: &str| -> Option<String> {
        db.query_row(
            "SELECT query FROM search_events WHERE id = ?1",
            [id],
            |row| row.get(0),
        )
        .unwrap()
    };
    assert_eq!(persisted_query(id(&initial)), None);
    assert_eq!(persisted_query(id(&opt_in)).as_deref(), Some("공개 검색어"));
    assert_eq!(persisted_query(id(&sensitive)), None);
    assert_eq!(persisted_query(id(&local)), None);
    let stored_body: String = db
        .query_row(
            "SELECT body FROM search_feedback WHERE id = ?1",
            [id(&feedback)],
            |row| row.get(0),
        )
        .unwrap();
    assert!(!stored_body.contains("synthetic-feedback"));
}

#[test]
fn quality_report_detects_duplicates_stale_documents_bad_links_and_decision_candidates() {
    let data = tempdir().unwrap();
    let mut store = Store::open(data.path()).unwrap();
    let project_id = project(&mut store, "/work");
    let original = call(
        &mut store,
        "save_document",
        json!({
            "project_id": project_id, "title": "기존 명세", "body": "같은 내용 [[없는 문서]]",
            "metadata": {"review_at": "2000-01-01"}
        }),
    );
    let duplicate = call(
        &mut store,
        "save_document",
        json!({
            "project_id": project_id, "title": "복제 명세", "body": "같은 내용 [[없는 문서]]"
        }),
    );
    let deleted = call(
        &mut store,
        "save_document",
        json!({"project_id": project_id, "title": "이전 문서", "body": ""}),
    );
    call(
        &mut store,
        "link_documents",
        json!({"project_id": project_id, "id": id(&original), "target_id": id(&deleted)}),
    );
    call(
        &mut store,
        "delete_document",
        json!({"project_id": project_id, "id": id(&deleted)}),
    );
    let entry = call(
        &mut store,
        "save_entry",
        json!({
            "project_id": project_id, "kind": "decision", "title": "저장 방식", "body": "SQLite 사용"
        }),
    );
    let document = call(
        &mut store,
        "save_document",
        json!({
            "project_id": project_id, "kind": "decision", "title": "저장 방식", "body": "일반 파일 사용"
        }),
    );
    let report = call(
        &mut store,
        "quality_report",
        json!({"project_id": project_id}),
    );
    let duplicates = report["duplicate_documents"][0]["documents"]
        .as_array()
        .unwrap();
    assert!(duplicates.iter().any(|doc| doc["id"] == id(&original)));
    assert!(duplicates.iter().any(|doc| doc["id"] == id(&duplicate)));
    assert_eq!(report["stale_documents"][0]["id"], id(&original));
    assert_eq!(report["stale_documents"][0]["reason"], "review_due");
    let broken = report["broken_links"].as_array().unwrap();
    assert!(
        broken
            .iter()
            .any(|link| link["reason"] == "missing_wiki_target")
    );
    assert!(
        broken
            .iter()
            .any(|link| link["reason"] == "target_in_trash" && link["target_id"] == id(&deleted))
    );
    let candidates = report["decision_conflicts"][0]["decisions"]
        .as_array()
        .unwrap();
    assert!(candidates.iter().any(|item| item["id"] == id(&entry)));
    assert!(candidates.iter().any(|item| item["id"] == id(&document)));
}

#[test]
fn quality_report_matches_korean_revisions_and_ignores_wiki_examples() {
    let data = tempdir().unwrap();
    let mut store = Store::open(data.path()).unwrap();
    let project_id = project(&mut store, "/work/품질");
    let other = project(&mut store, "/work/다른 프로젝트");
    let original = "검색 품질 검토에는 정확한 결과와 입력 지연 시간을 함께 확인한다.\n모든 실패 사례는 재현 절차와 함께 기록하고 담당자에게 전달한다.\n검증이 끝나면 결과표에 검토 시각과 확인한 문서 버전을 남긴다.";
    let related = original.replace("담당자에게 전달한다", "리뷰 담당자에게 전달한다");
    let save = |store: &mut Store, project: &str, title: &str, body: &str| {
        call(
            store,
            "save_document",
            json!({"project_id": project, "title": title, "body": body}),
        )
    };
    let first = save(&mut store, &project_id, "검색 검증 절차", original);
    let second = save(&mut store, &project_id, "검색 검증 절차 후속", &related);
    let duplicate = save(
        &mut store,
        &project_id,
        "줄바꿈 복제본",
        &original.replace('\n', "\r\n"),
    );
    save(
        &mut store,
        &project_id,
        "유리 공예 안내",
        "유리컵의 모양을 만들 때는 충분한 열을 가한다. 작업 시간과 사용하는 재료가 참가자의 안전에 미치는 영향을 조사한다.",
    );
    let foreign = save(&mut store, &other, "별도 프로젝트 복제본", &related);
    let first_target = save(&mut store, &project_id, "같은 제목", "첫 번째 대상");
    save(&mut store, &project_id, "같은 제목", "두 번째 대상");
    let links_doc = save(
        &mut store,
        &project_id,
        "링크 검토",
        concat!(
            "[[같은 제목]] [[없는 문서]] [[링크 검토#현재 페이지]]\n",
            "\x60[[예시 링크]]\x60\n",
            "~~~\n[[코드 블록 예시]]\n~~~",
        ),
    );

    let report = call(
        &mut store,
        "quality_report",
        json!({"project_id": project_id}),
    );
    let duplicates = report["duplicate_documents"][0]["documents"]
        .as_array()
        .unwrap();
    assert_eq!(duplicates.len(), 2);
    assert!(duplicates.iter().any(|doc| doc["id"] == id(&first)));
    assert!(duplicates.iter().any(|doc| doc["id"] == id(&duplicate)));
    let similar = report["similar_documents"].as_array().unwrap();
    assert_eq!(similar.len(), 1);
    assert!(
        similar[0]["score"]
            .as_f64()
            .is_some_and(|score| (0.68..1.0).contains(&score))
    );
    let similar_ids = similar[0]["documents"].as_array().unwrap();
    assert!(similar_ids.iter().any(|doc| doc["id"] == id(&second)));
    assert!(similar_ids.iter().all(|doc| doc["id"] != id(&foreign)));

    let broken = report["broken_links"].as_array().unwrap();
    assert_eq!(broken.len(), 2);
    assert!(
        broken
            .iter()
            .any(|link| link["reason"] == "ambiguous_wiki_target" && link["target"] == "같은 제목")
    );
    assert!(
        broken
            .iter()
            .any(|link| link["reason"] == "missing_wiki_target" && link["target"] == "없는 문서")
    );
    let existing = call(
        &mut store,
        "get_document_links",
        json!({"project_id": project_id, "id": id(&links_doc)}),
    );
    assert_eq!(existing["explicit_link_ids"], json!([]));
    assert_eq!(existing["unresolved"], json!(["같은 제목", "없는 문서"]));
    let added = call(
        &mut store,
        "link_documents",
        json!({
            "project_id": project_id, "id": id(&links_doc), "target_id": id(&first_target)
        }),
    );
    assert_eq!(added["explicit_link_ids"], json!([id(&first_target)]));
    call(
        &mut store,
        "delete_document",
        json!({"project_id": project_id, "id": id(&links_doc)}),
    );
    let trash = call(
        &mut store,
        "get_document_links",
        json!({"project_id": project_id, "id": id(&links_doc)}),
    );
    assert_eq!(trash["explicit_link_ids"], json!([]));
}

#[test]
fn backup_restore_in_long_unicode_directory_preserves_project_and_wal_search() {
    let root = tempdir().unwrap();
    let count = if cfg!(windows) { 30 } else { 8 };
    let dir = (0..count).fold(root.path().to_path_buf(), |path, index| {
        path.join(format!("{index}-한글 경로 long-backup-folder-12345"))
    });
    let mut store = Store::open(&dir).unwrap();
    let project_id = project(&mut store, r"\\?\C:\한글 프로젝트\소스 코드");
    let doc = call(
        &mut store,
        "save_document",
        json!({
            "project_id": project_id, "title": "길이 검증", "body": "한글 프로젝트 저장소 테스트"
        }),
    );
    call(&mut store, "backup", json!({}));
    let backups = call(&mut store, "list_backups", json!({}));
    let name = backups[0]["name"].as_str().unwrap();
    call(
        &mut store,
        "delete_document",
        json!({"project_id": project_id, "id": id(&doc)}),
    );
    call(&mut store, "restore_backup", json!({"name": name}));
    drop(store);
    let mut reopened = Store::open(&dir).unwrap();
    let result = call(
        &mut reopened,
        "search_documents",
        json!({"project_id": project_id, "query": "프로젝트 저장소"}),
    );
    assert_eq!(result[0]["title"], "길이 검증");
    let project = call(
        &mut reopened,
        "get_project",
        json!({"project_id": project_id}),
    );
    assert_eq!(project["path"], r"\\?\C:\한글 프로젝트\소스 코드");
}

#[test]
fn restore_aligns_a_backup_page_size_with_live_wal() {
    let source_root = tempdir().unwrap();
    let other_page_size =
        rusqlite::Connection::open(source_root.path().join("knowledge.db")).unwrap();
    other_page_size
        .pragma_update(None, "page_size", 8192)
        .unwrap();
    other_page_size.execute_batch("VACUUM").unwrap();
    drop(other_page_size);
    let mut source = Store::open(source_root.path()).unwrap();
    let source_project = project(&mut source, "/work/source");
    call(
        &mut source,
        "save_document",
        json!({
            "project_id": source_project, "title": "원본 페이지", "body": "복원 직후 검색되는 문서"
        }),
    );
    let backup = call(&mut source, "backup", json!({}));
    let backup_path = Path::new(backup["path"].as_str().unwrap());

    let target_root = tempdir().unwrap();
    let mut target = Store::open(target_root.path()).unwrap();
    let dir = target_root.path().join("backups");
    fs::create_dir_all(&dir).unwrap();
    let name = backup_path.file_name().unwrap().to_str().unwrap();
    fs::copy(backup_path, dir.join(name)).unwrap();
    call(&mut target, "restore_backup", json!({"name": name}));
    let found = call(
        &mut target,
        "search_documents",
        json!({"project_id": source_project, "query": "복원 직후"}),
    );
    assert_eq!(found[0]["title"], "원본 페이지");
    let live = rusqlite::Connection::open(target_root.path().join("knowledge.db")).unwrap();
    let page_size: i64 = live
        .pragma_query_value(None, "page_size", |row| row.get(0))
        .unwrap();
    let journal: String = live
        .pragma_query_value(None, "journal_mode", |row| row.get(0))
        .unwrap();
    assert_eq!(page_size, 4096);
    assert_eq!(journal, "wal");
}

#[cfg(unix)]
#[test]
fn backup_directory_links_cannot_redirect_reads_or_writes() {
    use std::os::unix::fs::symlink;
    let location = tempdir().unwrap();
    let external = tempdir().unwrap();
    let mut store = Store::open(location.path()).unwrap();
    symlink(external.path(), location.path().join("backups")).unwrap();
    assert!(store.call("backup", json!({})).is_err());
    assert!(store.call("list_backups", json!({})).is_err());
    assert!(
        store
            .call(
                "restore_backup",
                json!({"name": "knowledge-manual-prev.sqlite3"})
            )
            .is_err()
    );
    assert!(external.path().read_dir().unwrap().next().is_none());
}

#[test]
fn open_upgrades_indexed_wiki_links_without_changing_document_versions() {
    let root = tempdir().unwrap();
    let db = rusqlite::Connection::open(root.path().join("knowledge.db")).unwrap();
    for sql in [
        include_str!("../migrations/001_documents.sql"),
        include_str!("../migrations/002_collaboration.sql"),
        include_str!("../migrations/003_search_quality.sql"),
    ] {
        db.execute_batch(sql).unwrap();
    }
    let project_id = "wiki-project";
    let document = json!({"id":"wiki-document","project_id":project_id,"title":"예전 데이터",
        "kind":"wiki","body":"[[실제 링크]]\n`[[코드 예시]]`","revision":1,"status":"active",
        "favorite":false,"tags":[],"metadata":{},"created_at":"2026-12-01T00:00:00.000Z","updated_at":"2026-12-01T00:00:00.000Z","deleted_at":null});
    db.execute_batch(
        "PRAGMA application_id=0x4b4c4442; PRAGMA user_version=3;
        CREATE TABLE schema_migrations(version INTEGER PRIMARY KEY,applied_at TEXT);
        INSERT INTO schema_migrations(version) VALUES (1),(2),(3);
        INSERT INTO projects(id,name,path) VALUES ('wiki-project','test','/work');",
    )
    .unwrap();
    db.execute("INSERT INTO documents (id,project_id,title,title_key,body,kind,status,favorite,metadata,tags_text,revision)
        VALUES (?1,?2,'예전 데이터','예전 데이터',?3,'wiki','active',0,'{}','',1)",
        [id(&document),project_id,document["body"].as_str().unwrap()]).unwrap();
    db.execute(
        "INSERT INTO document_versions VALUES (?1,1,?2,'create')",
        [id(&document), &document.to_string()],
    )
    .unwrap();
    db.execute(
        "INSERT INTO document_mentions VALUES (?1,'코드 예시','코드 예시')",
        [id(&document)],
    )
    .unwrap();
    drop(db);

    let mut reopened = Store::open(root.path()).unwrap();
    let links = call(
        &mut reopened,
        "get_document_links",
        json!({"project_id": project_id, "id": id(&document)}),
    );
    assert_eq!(links["unresolved"], json!(["실제 링크"]));
    let versions = call(
        &mut reopened,
        "document_history",
        json!({"project_id": project_id, "id": id(&document)}),
    );
    assert_eq!(versions.as_array().unwrap().len(), 1);
    assert_eq!(versions[0]["body"], document["body"]);
    let backups = call(&mut reopened, "list_backups", json!({}));
    assert!(
        backups[0]["name"]
            .as_str()
            .unwrap()
            .starts_with("knowledge-migration-")
    );
}

#[test]
fn ai_chats_persist_with_scope_and_remain_outside_project_exports() {
    let root = tempdir().unwrap();
    let mut store = Store::open(root.path()).unwrap();
    let first = project(&mut store, "/first");
    let second = project(&mut store, "/second");
    let mut turn = json!({
        "id":uuid::Uuid::new_v4().to_string(),"project_id":first,"provider":"claude",
        "request":uuid::Uuid::new_v4().to_string(), "question":"처음\n질문",
        "excerpts":[{"title":"코드","text":"private-code"}],"answer":"private-answer","follow_up":"private-follow-up",
        "activities":[{"index":0,"tool":"list_rules","reason":"context","status":"done","count":1}]
    });
    let summary = call(&mut store, "save_ai_turn", turn.clone());
    assert_eq!(summary["title"], "처음 질문");
    call(&mut store, "save_ai_turn", turn.clone());
    turn["question"] = json!("두 번째");
    assert!(store.call("save_ai_turn", turn.clone()).is_err());
    turn["request"] = json!(uuid::Uuid::new_v4().to_string());
    turn["interruption"] = json!("timeout");
    turn["follow_up"] = Value::Null;
    call(&mut store, "save_ai_turn", turn.clone());
    call(&mut store, "save_ai_turn", turn.clone());
    let mut conflict = turn.clone();
    conflict["interruption"] = Value::Null;
    assert!(store.call("save_ai_turn", conflict).is_err());
    for (key, value) in [("project_id", json!(second)), ("provider", json!("codex"))] {
        let mut invalid = turn.clone();
        invalid[key] = value;
        invalid["request"] = json!(uuid::Uuid::new_v4().to_string());
        for op in ["get_ai_chat", "save_ai_turn", "delete_ai_chat"] {
            assert!(store.call(op, invalid.clone()).is_err());
        }
    }
    let mut general = turn.clone();
    general["id"] = json!(uuid::Uuid::new_v4().to_string());
    general["request"] = json!(uuid::Uuid::new_v4().to_string());
    general["project_id"] = Value::Null;
    general["excerpts"] = json!([]);
    call(&mut store, "save_ai_turn", general.clone());
    let mut scope = json!({"query":"PRIVATE-ANSWER","project_ids":[second]});
    assert_eq!(
        call(&mut store, "search_ai_chats", scope.clone()),
        json!([])
    );
    scope["project_ids"] = json!([first, second]);
    let hits = call(&mut store, "search_ai_chats", scope.clone());
    assert_eq!(hits.as_array().unwrap().len(), 2);
    assert_eq!(hits[0]["turn"], 1);
    assert_eq!(hits[0]["field"], "answer");
    assert_eq!(hits[1]["turn"], 0);
    let mut page = scope.clone();
    page["limit"] = json!(1);
    assert_eq!(
        call(&mut store, "search_ai_chats", page.clone()),
        json!([hits[0]])
    );
    page["offset"] = json!(1);
    assert_eq!(call(&mut store, "search_ai_chats", page), json!([hits[1]]));
    assert!(!hits.to_string().contains("private-code"));
    scope["query"] = json!("private-code");
    assert_eq!(
        call(&mut store, "search_ai_chats", scope.clone()),
        json!([])
    );
    scope["query"] = json!("처음 질문");
    assert_eq!(
        call(&mut store, "search_ai_chats", scope.clone())[0]["field"],
        "title"
    );
    scope["include_general"] = json!(true);
    scope["query"] = json!("두 번");
    assert_eq!(
        call(&mut store, "search_ai_chats", scope.clone())
            .as_array()
            .unwrap()
            .len(),
        2
    );
    scope["project_ids"] = json!([]);
    let general_hits = call(&mut store, "search_ai_chats", scope.clone());
    assert_eq!(general_hits[0]["id"], general["id"]);
    assert_eq!(general_hits[0]["field"], "question");
    drop(store);
    let mut store = Store::open(root.path()).unwrap();
    let turns = call(&mut store, "get_ai_chat", turn.clone());
    assert_eq!(turns[0]["activities"], turn["activities"]);
    assert_eq!(turns[0]["follow_up"], "private-follow-up");
    assert!(turns[0]["interruption"].is_null());
    assert_eq!(turns[1]["interruption"], "timeout");
    assert_eq!(
        call(
            &mut store,
            "search_ai_chats",
            json!({"query":"private-follow-up","project_ids":[first]})
        ),
        json!([])
    );
    assert_eq!(turns.as_array().unwrap().len(), 2);
    assert_eq!(turns[0]["excerpts"], turn["excerpts"]);
    assert_eq!(turns[1]["question"], "두 번째");
    assert_eq!(
        call(&mut store, "list_ai_chats", json!({"project_id":second})),
        json!([])
    );
    assert_eq!(
        call(&mut store, "list_ai_chats", json!({}))[0]["id"],
        general["id"]
    );
    let export = call(&mut store, "export_project", json!({"project_id":first})).to_string();
    assert!(!export.contains("private-"));
    call(&mut store, "backup", json!({}));
    let backups = call(&mut store, "list_backups", json!({}));
    call(&mut store, "delete_project", json!({"project_id":first}));
    assert!(store.call("get_ai_chat", turn.clone()).is_err());
    call(&mut store, "delete_ai_chat", general.clone());
    assert_eq!(call(&mut store, "search_ai_chats", scope), json!([]));
    assert!(store.call("get_ai_chat", general).is_err());
    assert_eq!(call(&mut store, "list_ai_chats", json!({})), json!([]));
    call(
        &mut store,
        "restore_backup",
        json!({"name":backups[0]["name"]}),
    );
    assert_eq!(call(&mut store, "get_ai_chat", turn), turns);
    assert_eq!(
        call(&mut store, "list_ai_chats", json!({}))
            .as_array()
            .unwrap()
            .len(),
        1
    );
}

#[test]
fn workflow_todos_order_relations_discard_and_issue_publication() {
    let data = tempdir().unwrap();
    let mut store = Store::open(data.path()).unwrap();
    let p = project(&mut store, "/work");
    let first = call(
        &mut store,
        "save_todo",
        json!({"project_id":p,"title":"Parent","status":"in_review","priority":"high","progress":35}),
    );
    let second = call(
        &mut store,
        "save_todo",
        json!({"project_id":p,"title":"Child","status":"in_review","priority":"high","parent_id":id(&first),"blocked_by":[id(&first)]}),
    );
    call(
        &mut store,
        "move_todo",
        json!({"project_id":p,"id":id(&second),"before_id":id(&first)}),
    );
    let listed = call(&mut store, "list_todos", json!({"project_id":p}));
    assert_eq!(id(&listed[0]), id(&second));
    assert_eq!(listed[0]["open_blocker_count"], 1);
    assert_eq!(listed[1]["subtask_count"], 1);
    assert!(
        store
            .call(
                "save_todo",
                json!({"project_id":p,"id":id(&first),"blocked_by":[id(&second)]})
            )
            .is_err()
    );
    assert!(
        store
            .call(
                "save_todo",
                json!({"project_id":p,"id":id(&second),"start_date":"2026-02-30"})
            )
            .is_err()
    );
    assert!(
        store
            .call(
                "move_todo",
                json!({"project_id":p,"id":id(&second),"status":"completed","resolution":"dropped"})
            )
            .is_err()
    );
    let closed = call(
        &mut store,
        "move_todo",
        json!({"project_id":p,"id":id(&second),"status":"completed","resolution":"dropped","resolution_note":"Out of scope"}),
    );
    assert_eq!(closed["resolution"], "dropped");
    assert!(closed["completed_at"].is_string());
    let area = call(
        &mut store,
        "set_work_area",
        json!({"project_id":p,"name":"Platform","assignee_label":"지민"}),
    );
    let issue = call(
        &mut store,
        "save_entry",
        json!({"project_id":p,"kind":"issue","issue_kind":"question","title":"Deploy?","body":"Which environment?","area_id":id(&area),"todo_id":id(&first),"blocking":true}),
    );
    let get = json!({"project_id":p,"id":id(&issue)});
    assert_eq!(
        call(
            &mut store,
            "get_todo",
            json!({"project_id":p,"id":id(&first)})
        )["blocking_issues"],
        1
    );
    let comment = call(
        &mut store,
        "comment_issue",
        json!({"project_id":p,"id":id(&issue),"body":"Please confirm"}),
    );
    assert!(comment["created_comment_id"].is_string());
    call(
        &mut store,
        "answer_issue",
        json!({"project_id":p,"id":id(&issue),"body":"Staging","assignee_label":"지민"}),
    );
    let answer = call(
        &mut store,
        "answer_issue",
        json!({"project_id":p,"id":id(&issue),"body":"Production"}),
    );
    assert_eq!(answer["body"], "Which environment?");
    assert_eq!(answer["comments"][1]["body"], "Staging");
    assert!(store.call("publish_issue_answer", get.clone()).is_err());
    call(
        &mut store,
        "save_entry",
        json!({"project_id":p,"id":id(&issue),"kind":"issue","title":"Deploy?","body":"Which environment?","status":"resolved"}),
    );
    let published = call(&mut store, "publish_issue_answer", get.clone());
    let doc = published["knowledge_document_id"].as_str().unwrap();
    assert_eq!(
        call(&mut store, "publish_issue_answer", get)["knowledge_document_id"],
        doc
    );
    assert!(
        call(&mut store, "get_document", json!({"project_id":p,"id":doc}))["body"]
            .as_str()
            .unwrap()
            .contains("Production")
    );
    call(
        &mut store,
        "delete_entry",
        json!({"project_id":p,"id":id(&first)}),
    );
    let child = call(
        &mut store,
        "get_todo",
        json!({"project_id":p,"id":id(&second)}),
    );
    assert!(child["parent_id"].is_null());
    assert_eq!(child["predecessors"], json!([]));
}

#[test]
fn workflow_lease_expiry_and_context_refresh_preserve_start_snapshot() {
    let data = tempdir().unwrap();
    let mut store = Store::open(data.path()).unwrap();
    let p = project(&mut store, "/work");
    let todo = call(
        &mut store,
        "save_todo",
        json!({"project_id":p,"title":"Deploy API"}),
    );
    let request = json!({"project_id":p,"title":"Deploy API","request_key":"a","session_id":"one"});
    let a = call(&mut store, "start_task", request.clone());
    let b = call(
        &mut store,
        "start_task",
        json!({"project_id":p,"title":"Follow-up","session_id":"two"}),
    );
    assert_eq!(a["context"]["todos"]["candidates"][0]["id"], id(&todo));
    assert!(
        store
            .call(
                "start_task",
                json!({"project_id":p,"title":"Different","request_key":"a"})
            )
            .is_err()
    );
    let attached = call(
        &mut store,
        "link_task_todo",
        json!({"project_id":p,"task_id":id(&a),"todo_id":id(&todo),"session_id":"one"}),
    );
    assert_eq!(attached["todo_id"], id(&todo));
    assert!(
        store
            .call(
                "link_task_todo",
                json!({"project_id":p,"id":id(&b),"todo_id":id(&todo)})
            )
            .is_err()
    );
    assert!(
        store
            .call(
                "heartbeat_task",
                json!({"project_id":p,"id":id(&a),"session_id":"two"})
            )
            .is_err()
    );
    call(
        &mut store,
        "heartbeat_task",
        json!({"project_id":p,"id":id(&a),"session_id":"one"}),
    );
    call(
        &mut store,
        "save_entry",
        json!({"project_id":p,"kind":"rule","title":"New rule","body":"Check deployment"}),
    );
    let refreshed = call(
        &mut store,
        "refresh_task_context",
        json!({"project_id":p,"id":id(&a),"session_id":"one"}),
    );
    assert_ne!(refreshed["context"], a["context"]);
    let retrieved = call(
        &mut store,
        "get_task_run",
        json!({"project_id":p,"id":id(&a)}),
    );
    assert_eq!(retrieved["start_snapshot"]["context"], a["context"]);
    assert_eq!(
        call(&mut store, "start_task", request)["context"],
        a["context"]
    );
    let raw = rusqlite::Connection::open(data.path().join("knowledge.db")).unwrap();
    raw.execute("UPDATE todo_leases SET expires_at=unixepoch()-1", [])
        .unwrap();
    assert_eq!(call(&mut store, "expire_todo_leases", json!({})), 1);
    assert_eq!(
        call(
            &mut store,
            "get_task_run",
            json!({"project_id":p,"id":id(&a)})
        )["status"],
        "abandoned"
    );
    assert!(
        store
            .call(
                "finish_task",
                json!({"project_id":p,"id":id(&a),"body":"Expired"})
            )
            .is_err()
    );
    call(
        &mut store,
        "link_task_todo",
        json!({"project_id":p,"id":id(&b),"todo_id":id(&todo)}),
    );
    call(
        &mut store,
        "link_task_todo",
        json!({"project_id":p,"id":id(&b),"todo_id":"","session_id":"two"}),
    );
    assert!(
        call(
            &mut store,
            "get_todo",
            json!({"project_id":p,"id":id(&todo)})
        )["session_id"]
            .is_null()
    );
}

#[test]
fn workflow_finish_is_atomic_and_tracks_pull_requests_until_terminal() {
    let data = tempdir().unwrap();
    let mut store = Store::open(data.path()).unwrap();
    let p = project(&mut store, "/work");
    let todo = call(
        &mut store,
        "save_todo",
        json!({"project_id":p,"title":"Release","progress":50}),
    );
    let task = call(
        &mut store,
        "start_task",
        json!({"project_id":p,"title":"Release","todo_id":id(&todo),"branch":"release"}),
    );
    let task_id = id(&task);
    let broken = json!({"project_id":p,"task_id":task_id,"session_id":task["session_id"],"body":"Ready","documents":[{"title":"Valid","body":"First"},{"title":"","body":"Invalid"}]});
    assert!(store.call("finish_task", broken).is_err());
    assert_eq!(
        call(&mut store, "list_documents", json!({"project_id":p})),
        json!([])
    );
    let finish = json!({"project_id":p,"task_id":task_id,"session_id":task["session_id"],"body":"Ready","documents":[{"title":"Plan","kind":"brief","sections":{"Scope":"Release"}}],
        "pull_requests":["org/repo#1","https://github.com/org/repo/pull/2"],"decisions":"We decided to retain the schedule because it is predictable.",
        "used_sources":[p],"missing_knowledge":["Deployment timing"]});
    let saved = call(&mut store, "finish_task", finish.clone());
    assert_eq!(call(&mut store, "finish_task", finish), saved);
    assert_eq!(saved["decision_candidates"][0]["draft"]["kind"], "decision");
    assert_eq!(
        saved["context_feedback"]["missing_knowledge"],
        json!(["Deployment timing"])
    );
    assert_eq!(
        call(
            &mut store,
            "get_todo",
            json!({"project_id":p,"id":id(&todo)})
        )["status"],
        "pending_release"
    );
    let tracked = call(&mut store, "list_tracked_prs", json!({"project_id":p}));
    assert_eq!(tracked.as_array().unwrap().len(), 2);
    let merged = json!({"project_id":p,"task_id":task_id,"session_id":task["session_id"],"url":"org/repo#1","state":"merged"});
    call(&mut store, "record_pr_status", merged.clone());
    assert_eq!(
        call(
            &mut store,
            "get_todo",
            json!({"project_id":p,"id":id(&todo)})
        )["status"],
        "pending_release"
    );
    call(
        &mut store,
        "record_pr_status",
        json!({"project_id":p,"task_id":task_id,"session_id":task["session_id"],"url":"org/repo#2","state":"closed"}),
    );
    let after = call(
        &mut store,
        "get_todo",
        json!({"project_id":p,"id":id(&todo)}),
    );
    assert_eq!(after["status"], "completed");
    assert_eq!(after["progress"], 100);
    let history = saved["metadata"]["history_document_id"].as_str().unwrap();
    let args = json!({"project_id":p,"id":history});
    let doc = call(&mut store, "get_document", args.clone());
    assert!(doc["body"].as_str().unwrap().contains("· merged"));
    call(&mut store, "record_pr_status", merged);
    assert_eq!(
        call(&mut store, "get_document", args)["revision"],
        doc["revision"]
    );
}

#[test]
fn workflow_pr_updates_respect_manual_release_and_newer_owners() {
    let data = tempdir().unwrap();
    let mut store = Store::open(data.path()).unwrap();
    let p = project(&mut store, "/work");
    for guard in ["manual", "newer", "closed"] {
        let todo = call(
            &mut store,
            "save_todo",
            json!({"project_id":p,"title":guard}),
        );
        let task = call(
            &mut store,
            "start_task",
            json!({"project_id":p,"title":guard,"todo_id":id(&todo)}),
        );
        call(
            &mut store,
            "finish_task",
            json!({"project_id":p,"id":id(&task),"session_id":task["session_id"],"body":"Submitted","pull_requests":["org/repo#3"]}),
        );
        if guard == "newer" {
            let next = call(
                &mut store,
                "start_task",
                json!({"project_id":p,"title":"Follow-up","todo_id":id(&todo)}),
            );
            call(
                &mut store,
                "link_task_todo",
                json!({"project_id":p,"id":id(&next),"todo_id":"","session_id":next["session_id"]}),
            );
        } else if guard == "manual" {
            call(
                &mut store,
                "move_todo",
                json!({"project_id":p,"id":id(&todo),"status":"pending_release"}),
            );
        }
        let state = if guard == "closed" {
            "closed"
        } else {
            "merged"
        };
        call(
            &mut store,
            "record_pr_status",
            json!({"project_id":p,"task_id":id(&task),"session_id":task["session_id"],"url":"org/repo#3","state":state}),
        );
        assert_eq!(
            call(
                &mut store,
                "get_todo",
                json!({"project_id":p,"id":id(&todo)})
            )["status"],
            "pending_release"
        );
    }
}

#[test]
fn knowledge_review_templates_replacements_and_recheck_history() {
    let root = tempdir().unwrap();
    let mut store = Store::open(root.path()).unwrap();
    let project_id = project(&mut store, "/knowledge");
    let incomplete = json!({"project_id":project_id,"kind":"decision","title":"Cache migration","body":"## Decision\nMove cache"});
    assert!(store.call("create_templated_document", incomplete).is_err());
    let body = "## Context\nRedis migration\n## Decision\nUse Redis cache\n## Alternatives\nIn-memory cache\n## Rationale\nShared Redis cluster\n## Consequences\nMaintain cache\n## Review conditions\nCluster latency\n## References\nCache plan";
    let first = call(
        &mut store,
        "create_templated_document",
        json!({
            "project_id":project_id,"kind":"decision","title":"Redis cache migration","body":body,
            "metadata":{"author":"Kim","area_id":"platform"}
        }),
    );
    let second = call(
        &mut store,
        "save_document",
        json!({
            "project_id":project_id,"kind":"decision","title":"Redis cache migration revised","body":body
        }),
    );
    assert_eq!(second["similar_decisions"][0]["id"], first["id"]);
    assert_eq!(call(&mut store, "list_documents", json!({
        "project_id":project_id,"author":"Kim","area_id":"platform","updated_since":"2000-01-01"
    })).as_array().unwrap().len(), 1);
    let review = json!({"project_id":project_id,"id":id(&first),"revision":1,"outcome":"approve","reason":"Verified"});
    assert_eq!(
        call(&mut store, "review_document", review.clone())["status"],
        "active"
    );
    assert!(store.call("review_document", review).is_err());
    assert_eq!(
        call(
            &mut store,
            "get_document_reviews",
            json!({
                "project_id":project_id,"id":id(&first)
            })
        )[0]["reason"],
        "Verified"
    );
    let rejected = call(
        &mut store,
        "save_document",
        json!({
            "project_id":project_id,"title":"Old proposal","body":"Draft","status":"draft"
        }),
    );
    assert_eq!(
        call(
            &mut store,
            "review_document",
            json!({
                "project_id":project_id,"id":id(&rejected),"revision":1,"outcome":"reject","reason":"New requirements"
            })
        )["status"],
        "archived"
    );

    let link = call(
        &mut store,
        "link_documents",
        json!({
            "project_id":project_id,"id":id(&second),"target_id":id(&first),"relation":"supersedes"
        }),
    );
    assert_eq!(link["relations"][0]["relation"], "supersedes");
    assert!(store.call("link_documents", json!({
        "project_id":project_id,"id":id(&first),"target_id":id(&second),"relation":"supersedes"
    })).is_err());

    call(
        &mut store,
        "assign_recheck_owner",
        json!({
            "project_id":project_id,"id":id(&first),"assignee":"Kim","interval_days":30
        }),
    );
    let database = rusqlite::Connection::open(root.path().join("knowledge.db")).unwrap();
    database
        .execute(
            "UPDATE document_rechecks SET next_due = '2000-01-01 00:00:00'",
            [],
        )
        .unwrap();
    assert_eq!(
        call(
            &mut store,
            "list_due_rechecks",
            json!({"project_id":project_id})
        )[0]["id"],
        first["id"]
    );
    let confirmed = call(
        &mut store,
        "confirm_recheck",
        json!({
            "project_id":project_id,"id":id(&first),"revision":2,"note":"Still current"
        }),
    );
    assert_eq!(confirmed["history"][0]["note"], "Still current");
    assert_eq!(
        call(
            &mut store,
            "list_due_rechecks",
            json!({"project_id":project_id})
        ),
        json!([])
    );
}

#[test]
fn knowledge_wiki_attachments_and_prompt_resolution_are_scoped() {
    let root = tempdir().unwrap();
    let mut store = Store::open(root.path()).unwrap();
    let a = project(&mut store, "/alpha");
    let b = project(&mut store, "/bravo");
    let wiki = call(
        &mut store,
        "save_document",
        json!({"project_id":a,"kind":"wiki","title":"Areas","body":"한글\n## Section\nOld"}),
    );
    let original = "## Section\nOld";
    let edit = json!({"project_id":a,"id":id(&wiki),"revision":1,
        "start":"한글\n".len(),"end":"한글\n## Section\nOld".len(),"original":original,
        "replacement":"## Section\nNew","reason":"Update work area"});
    assert_eq!(
        call(&mut store, "save_wiki_section", edit.clone())["body"],
        "한글\n## Section\nNew"
    );
    assert!(store.call("save_wiki_section", edit).is_err());
    let upload = call(
        &mut store,
        "upload_attachment",
        json!({
            "project_id":a,"owner_kind":"document","owner_id":id(&wiki),"name":"theme.css","data_base64":"cHtjb2xvcjpyZWR9"
        }),
    );
    assert_eq!(
        call(
            &mut store,
            "get_design_css",
            json!({"project_id":a,"name":"theme.css"})
        ),
        "p{color:red}"
    );
    let mut args =
        json!({"project_id":b,"owner_kind":"document","owner_id":id(&wiki),"id":upload["id"]});
    assert!(store.call("download_attachment", args.clone()).is_err());
    args["project_id"] = json!(a);
    assert_eq!(
        call(&mut store, "reextract_attachment", args.clone())["extracted_text"],
        "p{color:red}"
    );
    assert_eq!(
        call(&mut store, "download_attachment", args.clone())["data_base64"],
        "cHtjb2xvcjpyZWR9"
    );
    call(&mut store, "delete_attachment", args.clone());
    assert!(store.call("download_attachment", args).is_err());
    let issue = call(
        &mut store,
        "save_entry",
        json!({"project_id":a,"kind":"issue","title":"Question","body":""}),
    );
    let photo = json!({"project_id":a,"owner_kind":"issue","owner_id":id(&issue),
                       "name":"photo.png","data_base64":"iVBORw0KGgo="});
    assert_eq!(
        call(&mut store, "upload_attachment", photo)["mime"],
        "image/png"
    );

    let invalid = json!({"project_id":a,"kind":"prompt","title":"Bad","body":"{{missing}}","metadata":{"name":"bad"}});
    assert!(store.call("save_entry", invalid).is_err());
    for name in ["deploy-check", "release-check"] {
        call(
            &mut store,
            "save_entry",
            json!({"project_id":a,"kind":"prompt","title":name,"body":"Verify {{env}}",
            "metadata":{"name":name,"triggers":["배포 점검","배포점검"],"arguments":[{"name":"env","required":true}]}}),
        );
    }
    let candidates = call(
        &mut store,
        "get_task_prompt",
        json!({"project_id":a,"request":"운영 배포 점검해줘"}),
    );
    assert_eq!(candidates["candidates"].as_array().unwrap().len(), 2);
    assert_eq!(
        candidates["candidates"][0]["triggers"],
        json!(["배포 점검"])
    );
    assert_eq!(
        call(
            &mut store,
            "get_task_prompt",
            json!({"project_id":a,"name":"deploy-check"})
        )["missing_arguments"],
        json!(["env"])
    );
    assert_eq!(
        call(
            &mut store,
            "get_task_prompt",
            json!({
                "project_id":a,"name":"deploy-check","arguments":{"env":"production"}
            })
        )["instructions"],
        "Verify production"
    );
    assert_eq!(
        call(
            &mut store,
            "list_callable_triggers",
            json!({"project_id":b})
        ),
        json!([])
    );
    call(
        &mut store,
        "save_entry",
        json!({"project_id":a,"kind":"rule","title":"Tests","body":"Run tests","metadata":{"category":"Quality"}}),
    );
    let args = json!({"project_id":a,"target_project_id":b,"category":"Quality"});
    assert_eq!(
        call(&mut store, "copy_rules", args.clone())["copied"][0]["metadata"]["category"],
        "Quality"
    );
    assert_eq!(call(&mut store, "copy_rules", args)["copied"], json!([]));
}

#[test]
fn workflow_takeover_fences_legacy_and_stale_mutations() {
    let data = tempdir().unwrap();
    let mut store = Store::open(data.path()).unwrap();
    let p = project(&mut store, "/work");
    let todo = call(
        &mut store,
        "save_todo",
        json!({"project_id":p,"title":"Release"}),
    );
    let start =
        json!({"project_id":p,"todo_id":id(&todo),"title":"Release","request_key":"release"});
    let run = call(&mut store, "start_task", start.clone());
    let key = json!({"project_id":p,"id":id(&run)});
    assert!(store.call("resume_task", key.clone()).is_err());
    let mut takeover = key.clone();
    takeover["takeover_session_id"] = run["session_id"].clone();
    let resumed = call(&mut store, "resume_task", takeover.clone());
    assert_ne!(run["session_id"], resumed["session_id"]);
    assert!(store.call("resume_task", takeover).is_err());
    assert!(store.call("start_task", start).is_err());

    for (op, fields) in [
        ("finish_task", json!({"body":"Stale result"})),
        (
            "finish_task",
            json!({"body":"Stale cancellation","status":"cancelled"}),
        ),
        ("close_task_run", json!({"reason":"Stale close"})),
        ("heartbeat_task", json!({})),
        ("refresh_task_context", json!({})),
        ("link_task_todo", json!({"todo_id":""})),
    ] {
        let mut args = key.clone();
        args.as_object_mut()
            .unwrap()
            .extend(fields.as_object().unwrap().clone());
        assert!(
            store.call(op, args.clone()).is_err(),
            "{op} without session"
        );
        args["session_id"] = run["session_id"].clone();
        assert!(store.call(op, args).is_err(), "{op} with stale session");
    }
    let saved = call(
        &mut store,
        "finish_task",
        json!({
            "project_id":p,"id":id(&run),"session_id":resumed["session_id"],"body":"Current result"
        }),
    );
    assert_eq!(saved["status"], "completed");
}

#[test]
fn workflow_resumed_release_uses_only_the_replacement_sessions_prs() {
    let data = tempdir().unwrap();
    let mut store = Store::open(data.path()).unwrap();
    let p = project(&mut store, "/work");
    let todo = call(
        &mut store,
        "save_todo",
        json!({"project_id":p,"title":"Release"}),
    );
    let run = call(
        &mut store,
        "start_task",
        json!({"project_id":p,"todo_id":id(&todo),"title":"Release"}),
    );
    call(
        &mut store,
        "finish_task",
        json!({
            "project_id":p,"id":id(&run),"session_id":run["session_id"],"body":"First attempt",
            "pull_requests":["org/repo#1","org/repo#2"]
        }),
    );
    let resumed = call(
        &mut store,
        "resume_task",
        json!({"project_id":p,"id":id(&run)}),
    );
    let saved = call(
        &mut store,
        "finish_task",
        json!({
            "project_id":p,"id":id(&run),"session_id":resumed["session_id"],"body":"Retry",
            "pull_requests":["org/repo#1"]
        }),
    );
    assert_eq!(saved["pull_requests"].as_array().unwrap().len(), 1);
    let todo_args = json!({"project_id":p,"id":id(&todo)});
    let pending = call(&mut store, "get_todo", todo_args.clone());
    assert_eq!(
        pending["metadata"]["release_session_id"],
        resumed["session_id"]
    );
    let update = |store: &mut Store, session: &Value| {
        call(
            store,
            "record_pr_status",
            json!({
                "project_id":p,"task_id":id(&run),"session_id":session,"url":"org/repo#1","state":"merged"
            }),
        )
    };
    let history = json!({"project_id":p,"id":saved["metadata"]["history_document_id"]});
    let before = call(&mut store, "get_document", history.clone());
    update(&mut store, &run["session_id"]);
    assert_eq!(
        call(&mut store, "get_todo", todo_args.clone())["status"],
        "pending_release"
    );
    assert_eq!(call(&mut store, "get_document", history), before);
    update(&mut store, &resumed["session_id"]);
    assert_eq!(
        call(&mut store, "get_todo", todo_args)["status"],
        "completed"
    );
}

#[test]
fn workflow_reconciles_deployed_pr_after_blocker_resolution_and_preserves_history_edits() {
    let data = tempdir().unwrap();
    let mut store = Store::open(data.path()).unwrap();
    let p = project(&mut store, "/work");
    let todo = call(
        &mut store,
        "save_todo",
        json!({"project_id":p,"title":"Release"}),
    );
    let run = call(
        &mut store,
        "start_task",
        json!({"project_id":p,"todo_id":id(&todo),"title":"Release"}),
    );
    let saved = call(
        &mut store,
        "finish_task",
        json!({
            "project_id":p,"id":id(&run),"session_id":run["session_id"],"body":"Original summary",
            "pull_requests":["org/repo#1"]
        }),
    );
    let blocker = call(
        &mut store,
        "save_entry",
        json!({
            "project_id":p,"kind":"issue","todo_id":id(&todo),"blocking":true,"title":"Release sign-off","body":"Waiting"
        }),
    );
    let history = &saved["metadata"]["history_document_id"];
    let doc_args = json!({"project_id":p,"id":history});
    let doc = call(&mut store, "get_document", doc_args.clone());
    let edited_body = doc["body"]
        .as_str()
        .unwrap()
        .replace("Original summary", "Edited summary")
        + "\n\nMy follow-up notes";
    let edited = call(
        &mut store,
        "save_document",
        json!({
            "project_id":p,"id":history,"revision":doc["revision"],"title":"Edited title",
            "body":edited_body,"status":"archived","favorite":true,"tags":["release"],
            "metadata":{"task_id":id(&run),"task_session_id":run["session_id"],"custom":"keep"}
        }),
    );
    call(
        &mut store,
        "record_pr_status",
        json!({
            "project_id":p,"task_id":id(&run),"session_id":run["session_id"],"url":"org/repo#1","state":"deployed"
        }),
    );
    let updated = call(&mut store, "get_document", doc_args);
    assert_eq!(updated["body"], edited_body.replace("· open", "· deployed"));
    for field in ["title", "status", "favorite", "tags", "metadata"] {
        assert_eq!(updated[field], edited[field], "{field}");
    }
    assert_eq!(
        updated["revision"].as_i64(),
        edited["revision"].as_i64().map(|r| r + 1)
    );
    assert_eq!(
        call(&mut store, "reconcile_pr_releases", json!({"project_id":p})),
        0
    );
    call(
        &mut store,
        "save_entry",
        json!({"project_id":p,"id":id(&blocker),"kind":"issue","title":"Release sign-off","body":"Approved","status":"resolved"}),
    );
    assert_eq!(
        call(&mut store, "reconcile_pr_releases", json!({"project_id":p})),
        1
    );
    assert_eq!(
        call(
            &mut store,
            "get_todo",
            json!({"project_id":p,"id":id(&todo)})
        )["status"],
        "completed"
    );
    assert_eq!(
        call(&mut store, "reconcile_pr_releases", json!({"project_id":p})),
        0
    );
}

#[test]
fn repeated_commands_use_only_distinct_project_turns_and_respect_existing_entries() {
    let root = tempdir().unwrap();
    let mut store = Store::open(root.path()).unwrap();
    let project_id = project(&mut store, "/my-project");
    let other = project(&mut store, "/other-project");
    let first = uuid::Uuid::new_v4().to_string();
    let second = uuid::Uuid::new_v4().to_string();
    let scope = json!({"project_id":project_id});
    let add = |store: &mut Store, chat: &str, project: Value, question: &str| {
        call(
            store,
            "save_ai_turn",
            json!({
                "id":chat, "request":uuid::Uuid::new_v4().to_string(), "project_id":project,
                "provider":"codex", "question":question, "answer":"매번 답변을 표로 만들어 줘",
                "excerpts":[{"file":true,"title":"파일","text":"파일 내용을 확인해줘"}],
            }),
        );
    };
    for outside in [Value::Null, json!(other)] {
        add(
            &mut store,
            &uuid::Uuid::new_v4().to_string(),
            outside,
            "변경 사항 요약해줘",
        );
    }
    add(
        &mut store,
        &first,
        json!(project_id),
        "변경 사항 요약해줘! 변경 사항 요약해 줘. 항상 한국어로 답해줘",
    );
    add(
        &mut store,
        &first,
        json!(project_id),
        "변경 사항 요약 해 주세요\n항상 한국어로 답해 주세요",
    );
    assert_eq!(
        call(&mut store, "recommend_entries", scope.clone()),
        json!([])
    );
    for _ in 0..3 {
        for q in [
            "계속 진행해줘",
            "password=test-secret-value 확인해줘",
            "/Users/sample/private.txt 분석해줘",
            "파일만요\n```js\nalert(1)\n```",
        ] {
            add(&mut store, &first, json!(project_id), q);
        }
    }
    add(
        &mut store,
        &second,
        json!(project_id),
        "변경 사항 요약해줘\n항상 한국어로 답해줘",
    );
    let latest = json!({"project_id":project_id,"chat_id":second});
    let result = call(&mut store, "recommend_entries", latest.clone());
    assert_eq!(result.as_array().unwrap().len(), 2);
    for kind in ["skill", "rule"] {
        let item = result
            .as_array()
            .unwrap()
            .iter()
            .find(|v| v["kind"] == kind)
            .unwrap();
        assert_eq!(item["count"], 3);
        assert_eq!(
            item["command"],
            if kind == "skill" {
                "변경 사항 요약해줘"
            } else {
                "항상 한국어로 답해줘"
            }
        );
    }
    add(&mut store, &second, json!(project_id), "다른 질문입니다");
    assert_eq!(call(&mut store, "recommend_entries", latest), json!([]));
    assert_eq!(call(&mut store, "recommend_entries", scope.clone()), result);
    assert!(
        store
            .call("recommend_entries", json!({"project_id":null}))
            .is_err()
    );
    call(
        &mut store,
        "save_entry",
        json!({"kind":"rule","title":"언어","body":"항상 한국어로 답해 주세요.","project_id":project_id,"status":"active"}),
    );
    let filtered = call(&mut store, "recommend_entries", scope.clone());
    assert_eq!(filtered.as_array().unwrap().len(), 1);
    assert_eq!(filtered[0]["kind"], "skill");
    call(
        &mut store,
        "delete_ai_chat",
        json!({"project_id":project_id, "id":second, "provider":"codex"}),
    );
    assert_eq!(call(&mut store, "recommend_entries", scope), json!([]));
}

#[test]
fn repeated_short_commands_and_english_rules_are_recognized() {
    let root = tempdir().unwrap();
    let mut store = Store::open(root.path()).unwrap();
    let p = project(&mut store, "/first");
    let id = uuid::Uuid::new_v4().to_string();
    for question in [
        "커밋해줘\nAlways run tests before pushing.",
        "커밋 해 주세요\nplease always run tests before pushing",
        "커밋해 줘\nALWAYS run tests before pushing!",
    ] {
        call(
            &mut store,
            "save_ai_turn",
            json!({"id":id,"project_id":p,"provider":"codex",
            "request":uuid::Uuid::new_v4().to_string(),"question":question,"answer":"ok","excerpts":[]}),
        );
    }
    let scope = json!({"project_id":p});
    let items = call(&mut store, "recommend_entries", scope.clone());
    assert_eq!(items.as_array().unwrap().len(), 2);
    assert!(
        items
            .as_array()
            .unwrap()
            .iter()
            .any(|item| item["kind"] == "skill" && item["command"] == "커밋해 줘")
    );
    call(
        &mut store,
        "save_entry",
        json!({"project_id":p,"kind":"skill","title":"이력 관리","body":"변경 사항을 기록한다.","metadata":{"trigger":"커밋해줘"}}),
    );
    let rules = call(&mut store, "recommend_entries", scope);
    assert_eq!(rules.as_array().unwrap().len(), 1);
    assert_eq!(rules[0]["kind"], "rule");
}

#[test]
fn document_date_filters_include_the_entire_local_day() {
    let root = tempdir().unwrap();
    let mut store = Store::open(root.path()).unwrap();
    let p = project(&mut store, "/local-day");
    let db = rusqlite::Connection::open(root.path().join("knowledge.db")).unwrap();
    for (title, local) in [
        ("before", "2026-12-30 23:59:59"),
        ("start", "2026-12-31 00:00:00"),
        ("end", "2026-12-31 23:59:59"),
        ("after", "2027-01-01 00:00:00"),
    ] {
        let doc = call(
            &mut store,
            "save_document",
            json!({"project_id":p,"title":title,"body":"test"}),
        );
        db.execute(
            "UPDATE documents SET updated_at=strftime('%Y-%m-%dT%H:%M:%fZ', ?1, 'utc') WHERE id=?2",
            [local, id(&doc)],
        )
        .unwrap();
    }
    let found = call(
        &mut store,
        "list_documents",
        json!({
            "project_id":p, "updated_since":"2026-12-31", "updated_until":"2026-12-31"
        }),
    );
    let titles: Vec<_> = found
        .as_array()
        .unwrap()
        .iter()
        .map(|doc| doc["title"].as_str().unwrap())
        .collect();
    assert_eq!(titles, ["end", "start"]);
}

#[test]
fn repeated_requests_keep_literal_case_but_fold_prose() {
    let root = tempdir().unwrap();
    let mut store = Store::open(root.path()).unwrap();
    let p = project(&mut store, "/literal-case");
    let scope = json!({"project_id":p});
    let chat = uuid::Uuid::new_v4().to_string();
    let ask = |store: &mut Store, question: &str| {
        call(
            store,
            "save_ai_turn",
            json!({
                "id":chat, "project_id":p, "provider":"codex", "request":uuid::Uuid::new_v4().to_string(),
                "question":question,"answer":"done","excerpts":[]
            }),
        );
    };
    for label in ["OK", "Ok", "ok"] {
        ask(&mut store, &format!("Set the label to `{label}`"));
    }
    assert_eq!(
        call(&mut store, "recommend_entries", scope.clone()),
        json!([])
    );
    ask(&mut store, "please set the label to `OK`");
    ask(&mut store, "SET THE LABEL TO `OK`!");
    call(
        &mut store,
        "save_entry",
        json!({
            "project_id":p,"kind":"skill","title":"lowercase","body":"Set the label to `ok`"
        }),
    );
    let items = call(&mut store, "recommend_entries", scope);
    assert_eq!(items.as_array().unwrap().len(), 1);
    assert_eq!(items[0]["count"], 3);
    assert_eq!(items[0]["command"], "SET THE LABEL TO `OK`!");
}

#[test]
fn chat_pins_and_message_times_survive_reopen_and_search_is_scoped() {
    let root = tempdir().unwrap();
    let mut store = Store::open(root.path()).unwrap();
    let p = project(&mut store, "/chat-history");
    let id = uuid::Uuid::new_v4().to_string();
    let first = json!({"provider":"codex","project_id":p,"id":id,"question":"원문","answer":"Answer%","excerpts":[],
        "request":uuid::Uuid::new_v4().to_string(),"asked_at":"2026-12-31T01:00:00Z","answered_at":"2026-12-31T01:01:00Z"});
    let initial = call(&mut store, "save_ai_turn", first.clone());
    let mut second = first.clone();
    second["id"] = json!(uuid::Uuid::new_v4().to_string());
    second["request"] = second["id"].clone();
    second["answer"] = json!("다른 답변");
    call(&mut store, "save_ai_turn", second.clone());
    let scope = json!({"project_id":p});
    assert_eq!(
        call(&mut store, "list_ai_chats", scope.clone())[0]["id"],
        second["id"]
    );
    let mut pin = json!({"id":id,"project_id":p,"provider":"codex","pinned":true});
    assert!(
        store
            .call(
                "pin_ai_chat",
                json!({"id":id,"provider":"codex","pinned":true})
            )
            .is_err()
    );
    call(&mut store, "pin_ai_chat", pin.clone());
    drop(store);
    let mut store = Store::open(root.path()).unwrap();
    let list = call(&mut store, "list_ai_chats", scope.clone());
    assert_eq!(list[0]["id"], id);
    assert_eq!(list[0]["pinned"], true);
    assert_eq!(list[0]["updated_at"], initial["updated_at"]);
    let turns = call(&mut store, "get_ai_chat", first.clone());
    assert_eq!(turns[0]["asked_at"], first["asked_at"]);
    assert_eq!(turns[0]["answered_at"], first["answered_at"]);
    assert_eq!(
        call(
            &mut store,
            "list_ai_chats",
            json!({"project_id":p,"query":"answer%"})
        ),
        json!([list[0]])
    );
    pin["pinned"] = json!(false);
    call(&mut store, "pin_ai_chat", pin);
    assert_eq!(
        call(&mut store, "list_ai_chats", scope)[0]["id"],
        second["id"]
    );
}
