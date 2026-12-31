use anyhow::Result;
use knowledge_store::Store;
use rusqlite::Connection;
use serde_json::json;

// Exercise the schema actually shipped before the expansion, not a newer DB with a changed version flag.
#[test]
fn upgrades_and_restores_v5_links_runs_and_private_chat() -> Result<()> {
    let root = tempfile::tempdir()?;
    let db = Connection::open(root.path().join("knowledge.db"))?;
    db.execute_batch(
        "PRAGMA application_id=0x4b4c4442;
        CREATE TABLE schema_migrations(version INTEGER PRIMARY KEY, applied_at TEXT NOT NULL);",
    )?;
    for (index, sql) in [
        include_str!("../migrations/001_documents.sql"),
        include_str!("../migrations/002_collaboration.sql"),
        include_str!("../migrations/003_search_quality.sql"),
        include_str!("../migrations/004_wiki_mentions.sql"),
        include_str!("../migrations/005_ai_chats.sql"),
    ]
    .into_iter()
    .enumerate()
    {
        db.execute_batch(sql)?;
        db.execute(
            "INSERT INTO schema_migrations VALUES (?1,datetime('now'))",
            [index as i64 + 1],
        )?;
    }
    db.execute_batch("PRAGMA user_version=5;
        INSERT INTO projects(id,name,path) VALUES('existing','사용 중','/current');
        INSERT INTO project_paths(project_id,path) VALUES('existing','/current');
        INSERT INTO documents(id,project_id,title,title_key,body,kind,status,favorite,metadata,tags_text,revision) VALUES
            ('a','existing','Alpha','alpha','A','note','active',0,'{}','',1),
            ('b','existing','Beta','beta','B','note','active',0,'{}','',1);
        INSERT INTO document_links VALUES('a','b');
        INSERT INTO entries(id,project_id,kind,title,body,status) VALUES
            ('todo','existing','todo','테스트','test','in_progress'),
            ('task','existing','task','실행','test','in_progress');
        INSERT INTO task_runs(id,project_id,session_id,todo_id) VALUES('task','existing','previous','todo');
        INSERT INTO task_events(task_id,action,detail) VALUES('task','start','{\"context\":{},\"warnings\":[],\"blockers\":[]}');
        INSERT INTO ai_chats VALUES('conversation','existing','claude','보관',datetime('now'));
        INSERT INTO ai_turns(chat_id,request,question,excerpts,answer) VALUES('conversation','q','test','[]','보존된 답변');")?;
    drop(db);
    let mut store = Store::open(root.path())?;
    let migration = store.call("list_backups", json!({}))?[0]["name"].clone();
    assert!(
        migration
            .as_str()
            .unwrap()
            .starts_with("knowledge-migration-")
    );
    for round in 0..2 {
        let links = store.call(
            "get_document_links",
            json!({"project_id":"existing","id":"a"}),
        )?;
        assert_eq!(links["links"][0]["title"], "Beta");
        let task = store.call("get_task_run", json!({"project_id":"existing","id":"task"}))?;
        assert_eq!(task["todo_id"], "todo");
        let chats = store.call(
            "get_ai_chat",
            json!({"project_id":"existing","provider":"claude","id":"conversation"}),
        )?;
        assert_eq!(chats[0]["answer"], "보존된 답변");
        assert_eq!(chats[0]["interruption"], serde_json::Value::Null);
        if round == 0 {
            store.call(
                "unlink_documents",
                json!({"project_id":"existing","id":"a","target_id":"b"}),
            )?;
            store.call("restore_backup", json!({"name":migration}))?;
        }
    }
    Ok(())
}
