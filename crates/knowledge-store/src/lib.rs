//! 로컬 지식베이스의 SQLite 저장소.

mod activity;
mod connections;
pub use connections::repository_key;
mod attachments;
mod backup;
mod chats;
mod documents;
mod entries;
mod knowledge;
mod library;
mod portable;
mod projects;
mod quality;
mod repeated_requests;
pub use repeated_requests::RequestSet;
mod retrieval;
mod server_export;
mod similarity;
mod tasks;
mod wiki;
mod workflow;

use anyhow::{Context, Result, bail, ensure};
use rusqlite::{Connection, OpenFlags, OptionalExtension, Row, TransactionBehavior, params};
use serde::{Serialize, de::DeserializeOwned};
use serde_json::{Map, Value, json};
use std::{
    fs,
    path::{Path, PathBuf},
    time::Duration,
};

const APPLICATION_ID: i64 = 0x4b4c4442;
const DATABASE_NAME: &str = "knowledge.db";
const MIGRATIONS: &[&str] = &[
    include_str!("../migrations/001_documents.sql"),
    include_str!("../migrations/002_collaboration.sql"),
    include_str!("../migrations/003_search_quality.sql"),
    include_str!("../migrations/004_wiki_mentions.sql"),
    include_str!("../migrations/005_ai_chats.sql"),
    include_str!("../migrations/006_workflow.sql"),
    include_str!("../migrations/007_knowledge.sql"),
    include_str!("../migrations/008_retrieval.sql"),
    include_str!("../migrations/009_integrations.sql"),
    include_str!("../migrations/010_task_retrieval_feedback.sql"),
    include_str!("../migrations/011_chat_activity.sql"),
    include_str!("../migrations/012_chat_follow_up.sql"),
    include_str!("../migrations/013_chat_interruption.sql"),
    include_str!("../migrations/014_todo_chats.sql"),
    include_str!("../migrations/015_chat_history.sql"),
];

/// 전용 작업 스레드에서 SQLite 연결을 소유한다.
pub struct Store {
    connection: Connection,
    dir: PathBuf,
}

impl Store {
    pub fn open(dir: &Path) -> Result<Self> {
        fs::create_dir_all(dir).context("저장소 폴더를 만들 수 없습니다")?;
        let dir = if cfg!(windows) {
            dir.canonicalize()?
        } else {
            dir.to_path_buf()
        };
        let mut connection = open_database(
            &dir.join(DATABASE_NAME),
            OpenFlags::SQLITE_OPEN_READ_WRITE | OpenFlags::SQLITE_OPEN_CREATE,
        )
        .context("지식베이스 데이터베이스를 열 수 없습니다")?;
        configure(&connection)?;
        let (application, version) = schema(&connection)?;
        validate_schema(&connection, application, version, true)?;
        if version > 0 && version < schema_version() {
            backup::create_backup(&connection, &dir.join("backups"), "migration")?;
        }
        migrate(&mut connection)?;
        tasks::expire_all(&mut connection)?;
        connection.pragma_update(None, "journal_mode", "WAL")?;
        Ok(Self { connection, dir })
    }

    pub fn call(&mut self, op: &str, args: Value) -> Result<Value> {
        ensure!(args.is_object(), "연산 인자는 JSON 객체여야 합니다");
        if matches!(
            op,
            "refresh_task_context"
                | "start_task"
                | "get_task_run"
                | "get_task_context"
                | "resume_task"
                | "finish_task"
        ) {
            return self.task_call(op, args);
        }
        match op {
            "ai_tool_output" => chats::tool_output(&self.connection, &self.dir, args),
            "ai_clean" => chats::clean(&self.connection, &self.dir, args),
            "ai_context" => chats::context(&self.connection, &self.dir, args),
            "recommend_entries" | "request_candidates" => {
                let items = repeated_requests::collect(&self.connection, &self.dir, decode(args)?)?;
                if op == "request_candidates" {
                    encode(items)
                } else {
                    Ok(items.recommend(&[]))
                }
            }
            "search_ai_chats" => chats::search(&self.connection, &args),
            "list_todo_chats" => chats::todo_chats(&self.connection, decode(args)?),
            "set_todo_chat" => chats::set_todo_chat(&self.connection, decode(args)?),
            "list_ai_chats" => chats::list(&self.connection, decode(args)?),
            "get_ai_chat" => chats::get(&self.connection, decode(args)?),
            "save_ai_turn" => chats::append(&mut self.connection, decode(args)?),
            "pin_ai_chat" => chats::pin(&self.connection, decode(args)?),
            "delete_ai_chat" => chats::delete(&self.connection, decode(args)?),
            "record_activity" => activity::record(&self.connection, args),
            "get_usage_stats" => activity::stats(&self.connection, args),
            "add_project_repository"
            | "remove_project_repository"
            | "list_project_upstreams"
            | "request_project_upstream"
            | "remove_project_upstream"
            | "create_upstream_issue" => connections::manage(&mut self.connection, op, args),
            "ingest_github_issues" => connections::import_issues(&mut self.connection, args),
            "list_projects" => projects::list(&self.connection),
            "register_project" => projects::register(&mut self.connection, decode(args)?),
            "update_project" => projects::update(&mut self.connection, decode(args)?),
            "get_project" | "get_project_status" | "get_project_overview" => {
                projects::get(&self.connection, &decode::<ProjectId>(args)?.project_id)
            }
            "register_project_path" => projects::register_path(&mut self.connection, decode(args)?),
            "get_document_templates" => Ok(knowledge::templates()),
            "create_templated_document" => knowledge::create_template(&mut self.connection, args),
            "count_pending_reviews" => knowledge::review_count(&self.connection, decode(args)?),
            "attachment_storage" => attachments::storage(&self.connection, decode(args)?),
            "review_document" => knowledge::review(&mut self.connection, decode(args)?),
            "get_document_reviews" => knowledge::reviews(&self.connection, decode(args)?),
            "assign_recheck_owner" | "confirm_recheck" | "get_recheck" => {
                knowledge::recheck(&mut self.connection, decode(args)?, op)
            }
            "list_due_rechecks" => knowledge::due(&self.connection, decode(args)?),
            "save_wiki_section" => knowledge::save_section(&mut self.connection, args),
            "upload_attachment"
            | "list_attachments"
            | "download_attachment"
            | "delete_attachment"
            | "reextract_attachment" => attachments::run(&self.connection, op, decode(args)?),
            "get_design_css" => attachments::css(&self.connection, decode(args)?),
            "list_active_rules" => library::active_rules(&self.connection, decode(args)?),
            "list_callable_triggers" => library::callable(&self.connection, decode(args)?),
            "get_task_prompt" => library::prompt(&self.connection, decode(args)?),
            "copy_rules" => library::copy_rules(&mut self.connection, decode(args)?),
            "list_documents" => documents::list(&self.connection, decode(args)?),
            "search_documents" => documents::list(&self.connection, decode(args)?),
            "grep_documents"
            | "retrieval_glossary"
            | "retrieval_graph_data"
            | "retrieval_revisions"
            | "retrieval_superseded"
            | "list_concept_queue"
            | "get_document_concepts"
            | "save_document_concepts"
            | "retrieval_dataset"
            | "list_benchmark_runs"
            | "retrieval_save_run"
            | "get_search_thresholds"
            | "set_search_thresholds"
            | "get_benchmark_monitor"
            | "retrieval_save_monitor"
            | "retrieval_monitor_state" => retrieval::call(&mut self.connection, op, args),
            "save_document" | "create_document" | "update_document" => {
                documents::save(&mut self.connection, decode(args)?)
            }
            "get_document" => documents::get(&self.connection, decode(args)?),
            "delete_document" | "restore_document" => {
                documents::set_deleted(&mut self.connection, decode(args)?, op == "delete_document")
            }
            "archive_document" => documents::archive(&mut self.connection, decode(args)?),
            "purge_document" => documents::purge(&mut self.connection, decode(args)?),
            "delete_project" => {
                let id = decode::<ProjectId>(args)?.project_id;
                require_project(&self.connection, &id)?;
                // 되돌릴 수 있도록 삭제 전 데이터베이스를 남긴다.
                backup::create_backup(&self.connection, &self.dir.join("backups"), "delete")?;
                self.connection
                    .execute("DELETE FROM projects WHERE id = ?1", [&id])?;
                Ok(json!({"deleted": true}))
            }
            "document_history" | "get_document_history" => {
                documents::history(&self.connection, decode(args)?)
            }
            "restore_version" => documents::restore_version(&mut self.connection, decode(args)?),
            "diff_document_versions" => documents::diff(&self.connection, decode(args)?),
            "list_tags" => documents::list_tags(&self.connection, decode(args)?),
            "get_document_links" => documents::links(&self.connection, decode(args)?),
            "link_documents" | "unlink_documents" => {
                documents::set_link(&mut self.connection, decode(args)?, op == "link_documents")
            }
            "list_entries" => entries::list(&self.connection, decode(args)?),
            "save_entry" => entries::save(&mut self.connection, decode(args)?),
            "get_entry" => entries::get(&self.connection, decode(args)?),
            "delete_entry" => entries::delete(&mut self.connection, decode(args)?),
            "entry_history" => entries::history(&self.connection, decode(args)?),
            "get_todo" => workflow::get_todo(&self.connection, decode(args)?),
            "list_todos" => workflow::list_todos(&self.connection, decode(args)?, false),
            "list_stale_todos" => workflow::list_todos(&self.connection, decode(args)?, true),
            "save_todo" => workflow::save_todo(&mut self.connection, args),
            "move_todo" => workflow::move_todo(&mut self.connection, decode(args)?),
            "list_work_areas" => workflow::list_areas(&self.connection, decode(args)?),
            "set_work_area" => workflow::set_area(&self.connection, decode(args)?),
            "delete_work_area" => workflow::delete_area(&mut self.connection, decode(args)?),
            "list_issues" => workflow::list_issues(&self.connection, decode(args)?),
            "get_issue" => workflow::get_issue(&self.connection, decode(args)?),
            "comment_issue" => {
                workflow::issue_message(&mut self.connection, decode(args)?, "comment")
            }
            "answer_issue" => {
                workflow::issue_message(&mut self.connection, decode(args)?, "answer")
            }
            "follow_up_issue" => {
                workflow::issue_message(&mut self.connection, decode(args)?, "follow_up")
            }
            "edit_issue_message" => {
                workflow::issue_message(&mut self.connection, decode(args)?, "edit")
            }
            "publish_issue_answer" => workflow::publish_issue(&mut self.connection, decode(args)?),
            "link_issue_todo" => workflow::link_issue(&mut self.connection, decode(args)?),
            "heartbeat_task" => tasks::heartbeat(&mut self.connection, decode(args)?),
            "link_task_todo" => tasks::link_todo(&mut self.connection, decode(args)?),
            "close_task_run" => tasks::close(&mut self.connection, decode(args)?),
            "list_task_runs" => tasks::list_runs(&mut self.connection, decode(args)?),
            "cleanup_stale_task_runs" => tasks::cleanup(&mut self.connection, decode(args)?),
            "record_context_feedback" => tasks::feedback(&mut self.connection, decode(args)?),
            "list_tracked_prs" => tasks::list_prs(&self.connection, decode(args)?),
            "reconcile_pr_releases" => {
                tasks::reconcile_releases(&mut self.connection, decode(args)?)
            }
            "record_pr_status" => tasks::record_pr(&mut self.connection, decode(args)?),
            "record_search" => quality::record(&self.connection, &self.dir, decode(args)?),
            "submit_feedback" => quality::feedback(&self.connection, &self.dir, decode(args)?),
            "get_search_stats" => quality::stats(&self.connection, decode(args)?),
            "quality_report" => quality::report(&self.connection, decode(args)?),
            "get_settings" => setting(&self.connection, "global"),
            "save_settings" => {
                let tx = self
                    .connection
                    .transaction_with_behavior(TransactionBehavior::Immediate)?;
                let mut data: Map<String, Value> = decode(setting(&tx, "global")?)?;
                data.extend(decode::<Map<String, Value>>(args)?);
                tx.execute(
                    "INSERT INTO settings (name, data) VALUES ('global', ?1)
                     ON CONFLICT (name) DO UPDATE SET data = excluded.data",
                    [serde_json::to_string(&data)?],
                )?;
                if data.get("search_log_queries") != Some(&Value::Bool(true)) {
                    retrieval::purge_query_data(&tx)?;
                }
                tx.commit()?;
                encode(data)
            }
            "backup" => backup::backup(&self.connection, &self.dir),
            "export_project" => portable::export(&mut self.connection, &self.dir, decode(args)?),
            "import_project" => portable::import(&mut self.connection, &self.dir, decode(args)?),
            "list_backups" => backup::list(&self.connection, &self.dir),
            "expire_todo_leases" => tasks::expire_all(&mut self.connection),
            "backup_if_due" => backup::automatic(&self.connection, &self.dir),
            "restore_backup" => backup::restore(&mut self.connection, &self.dir, decode(args)?),
            _ => bail!("지원하지 않는 저장소 연산입니다: {op}"),
        }
    }
    fn task_call(&mut self, op: &str, mut args: Value) -> Result<Value> {
        let object = args.as_object_mut().context("작업 인자 누락")?;
        let scoped = object.remove("_scoped") == Some(Value::Bool(true));
        let include_start_projects = op == "get_task_run"
            && object.remove("include_start_projects") == Some(Value::Bool(true));
        let related = object.remove("related_project_ids").unwrap_or(json!([]));
        ensure!(
            related.as_array().is_some_and(|ids| ids.len() <= 20),
            "관련 프로젝트는 최대 20개입니다"
        );
        for id in related.as_array().into_iter().flatten() {
            require_project(&self.connection, id.as_str().context("프로젝트 ID 누락")?)?;
        }
        if op == "start_task" {
            args["related_project_ids"] = related.clone();
        }
        let mut source_args = json!({"project_id":args["project_id"],"id":args.get("id").unwrap_or(&args["task_id"]),"related_project_ids":related,"include_start_projects":include_start_projects});
        let mut response = match op {
            "refresh_task_context" => tasks::refresh(&mut self.connection, decode(args)?),
            "start_task" => tasks::start(&mut self.connection, &self.dir, decode(args)?),
            "finish_task" => tasks::finish(&mut self.connection, decode(args)?),
            "resume_task" => tasks::resume(&mut self.connection, decode(args)?),
            "get_task_run" => tasks::get(&self.connection, decode(args)?),
            "get_task_context" => tasks::get_context(&self.connection, decode(args)?),
            _ => unreachable!(),
        }?;
        if !scoped && op != "finish_task" {
            if let Some(id) = response.get("id") {
                source_args["id"] = id.clone();
            }
            if let Some(context) = response["context"].as_object_mut() {
                connections::attach_sources(&self.connection, source_args, context)?;
            }
        }
        Ok(response)
    }
}

#[derive(serde::Deserialize)]
struct ProjectId {
    project_id: String,
}

#[derive(serde::Deserialize)]
struct ResourceId {
    project_id: String,
    #[serde(
        alias = "document_id",
        alias = "task_id",
        alias = "entry_id",
        alias = "issue_id"
    )]
    id: String,
    #[serde(default, alias = "expected_revision")]
    revision: Option<i64>,
}

fn encode(value: impl Serialize) -> Result<Value> {
    Ok(serde_json::to_value(value)?)
}

fn decode<T: DeserializeOwned>(value: Value) -> Result<T> {
    serde_json::from_value(value).context("연산 인자가 올바르지 않습니다")
}

fn read_json<T: DeserializeOwned>(row: &Row<'_>, column: usize) -> rusqlite::Result<T> {
    let stored: String = row.get(column)?;
    serde_json::from_str(&stored).map_err(|error| {
        rusqlite::Error::FromSqlConversionFailure(
            column,
            rusqlite::types::Type::Text,
            Box::new(error),
        )
    })
}

fn setting(connection: &Connection, name: &str) -> Result<Value> {
    Ok(connection
        .query_row("SELECT data FROM settings WHERE name = ?1", [name], |row| {
            read_json(row, 0)
        })
        .optional()?
        .unwrap_or_else(|| json!({})))
}

fn require_project(connection: &Connection, project_id: &str) -> Result<()> {
    let exists: bool = connection.query_row(
        "SELECT EXISTS (SELECT 1 FROM projects WHERE id = ?1)",
        [project_id],
        |row| row.get(0),
    )?;
    ensure!(exists, "프로젝트를 찾을 수 없습니다");
    Ok(())
}

fn nonempty<'a>(value: &'a str, label: &str) -> Result<&'a str> {
    let value = value.trim();
    ensure!(!value.is_empty(), "{label}을 입력하세요");
    Ok(value)
}

fn check_revision(expected: Option<i64>, actual: i64) -> Result<()> {
    if let Some(expected) = expected {
        ensure!(
            expected == actual,
            "수정 충돌이 발생했습니다. 요청 버전은 {expected}, 현재 버전은 {actual}입니다"
        );
    }
    Ok(())
}

fn schema_version() -> i64 {
    MIGRATIONS.len() as i64
}

fn schema_tables() -> &'static [&'static str] {
    &[
        "projects",
        "project_paths",
        "documents",
        "document_versions",
        "document_tags",
        "document_links",
        "document_mentions",
        "document_search",
        "settings",
        "schema_migrations",
    ]
}

fn open_database(path: &Path, flags: OpenFlags) -> rusqlite::Result<Connection> {
    let flags = flags | OpenFlags::SQLITE_OPEN_NO_MUTEX;
    #[cfg(windows)]
    {
        Connection::open_with_flags_and_vfs(path, flags, "win32-longpath")
    }
    #[cfg(not(windows))]
    {
        Connection::open_with_flags(path, flags)
    }
}

fn configure(connection: &Connection) -> Result<()> {
    connection.busy_timeout(Duration::from_secs(5))?;
    connection.pragma_update(None, "foreign_keys", true)?;
    Ok(())
}

fn schema(connection: &Connection) -> Result<(i64, i64)> {
    Ok(connection.query_row(
        "SELECT application_id, user_version FROM pragma_application_id(), pragma_user_version()",
        [],
        |row| Ok((row.get(0)?, row.get(1)?)),
    )?)
}

fn validate_schema(
    connection: &Connection,
    application: i64,
    version: i64,
    allow_empty: bool,
) -> Result<()> {
    ensure!(
        (0..=schema_version()).contains(&version),
        "지원하지 않는 데이터베이스 버전입니다: {version}"
    );
    if allow_empty && application == 0 && version == 0 {
        let has_objects: bool = connection.query_row(
            "SELECT EXISTS (SELECT 1 FROM sqlite_master WHERE name NOT LIKE 'sqlite_%')",
            [],
            |row| row.get(0),
        )?;
        ensure!(
            !has_objects,
            "지식베이스에서 생성한 데이터베이스가 아닙니다"
        );
        return Ok(());
    }
    ensure!(
        application == APPLICATION_ID && version > 0,
        "지식베이스에서 생성한 데이터베이스가 아닙니다"
    );
    for table in schema_tables()
        .iter()
        .copied()
        .chain(
            ["entries", "entry_versions", "task_runs", "task_events"]
                .into_iter()
                .filter(|_| version >= 2),
        )
        .chain(
            ["search_events", "search_feedback"]
                .into_iter()
                .filter(|_| version >= 3),
        )
        .chain(
            ["ai_chats", "ai_turns"]
                .into_iter()
                .filter(|_| version >= 5),
        )
        .chain(
            ["todo_leases", "task_pull_requests", "work_areas"]
                .into_iter()
                .filter(|_| version >= 6),
        )
        .chain(
            [
                "document_reviews",
                "document_rechecks",
                "document_confirmations",
                "attachments",
            ]
            .into_iter()
            .filter(|_| version >= 7),
        )
        .chain(
            [
                "retrieval_concepts",
                "retrieval_runs",
                "retrieval_settings",
                "retrieval_feedback_documents",
            ]
            .into_iter()
            .filter(|_| version >= 8),
        )
        .chain(
            [
                "project_repositories",
                "upstreams",
                "activity",
                "imported_records",
                "github_issues",
            ]
            .into_iter()
            .filter(|_| version >= 9),
        )
        .chain(
            ["retrieval_task_queries"]
                .into_iter()
                .filter(|_| version >= 10),
        )
        .chain(["todo_chats"].into_iter().filter(|_| version >= 14))
    {
        let exists: bool = connection.query_row(
            "SELECT EXISTS (SELECT 1 FROM sqlite_master WHERE type = 'table' AND name = ?1)",
            [table],
            |row| row.get(0),
        )?;
        ensure!(exists, "데이터베이스에 {table} 테이블이 없습니다");
    }
    let applied: i64 = connection.query_row(
        "SELECT count(*) FROM schema_migrations WHERE version BETWEEN 1 AND ?1",
        [version],
        |row| row.get(0),
    )?;
    ensure!(
        applied == version,
        "데이터베이스 마이그레이션 기록이 일치하지 않습니다"
    );
    let quick_check: String =
        connection.query_row("PRAGMA quick_check(1)", [], |row| row.get(0))?;
    ensure!(
        quick_check == "ok",
        "데이터베이스 무결성 검사 실패: {quick_check}"
    );
    Ok(())
}

fn migrate(connection: &mut Connection) -> Result<()> {
    let tx = connection.transaction_with_behavior(TransactionBehavior::Immediate)?;
    let (_, version) = schema(&tx)?;
    if version < schema_version() {
        tx.execute_batch(
            "CREATE TABLE IF NOT EXISTS schema_migrations (
                 version INTEGER PRIMARY KEY,
                 applied_at TEXT NOT NULL DEFAULT (strftime('%Y-%m-%dT%H:%M:%fZ', 'now'))
             ) STRICT;",
        )?;
        for (index, sql) in MIGRATIONS.iter().enumerate().skip(version as usize) {
            let next = (index + 1) as i64;
            tx.execute_batch(sql)
                .with_context(|| format!("데이터베이스 마이그레이션 {next} 실패"))?;
            if next == 4 {
                documents::rebuild_mentions(&tx)?;
            }

            tx.execute(
                "INSERT INTO schema_migrations (version, applied_at)
                 VALUES (?1, strftime('%Y-%m-%dT%H:%M:%fZ', 'now'))",
                params![next],
            )?;
            tx.pragma_update(None, "user_version", next)?;
        }
        tx.pragma_update(None, "application_id", APPLICATION_ID)?;
    }
    tx.commit()?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn v9_upgrade_honors_query_consent_and_preserves_anonymous_counts() -> Result<()> {
        for enabled in [false, true] {
            let root = tempfile::tempdir()?;
            let old = Connection::open(root.path().join(DATABASE_NAME))?;
            configure(&old)?;
            old.execute_batch("CREATE TABLE schema_migrations(version INTEGER PRIMARY KEY, applied_at TEXT NOT NULL);")?;
            for (i, sql) in MIGRATIONS[..9].iter().enumerate() {
                old.execute_batch(sql)?;
                old.execute(
                    "INSERT INTO schema_migrations VALUES(?1,datetime('now'))",
                    [i as i64 + 1],
                )?;
            }
            old.pragma_update(None, "application_id", APPLICATION_ID)?;
            old.pragma_update(None, "user_version", 9)?;
            old.execute_batch(
                "INSERT INTO projects(id,name,path) VALUES('p','Project','/project');
                INSERT INTO project_paths(project_id,path) VALUES('p','/project');
                INSERT INTO search_events(id,project_id,mode,query,result_count,elapsed_ms)
                    VALUES('s','p','keyword','old query',0,1.0);
                INSERT INTO retrieval_runs(id,project_id,result) VALUES('r','p','{}');
                INSERT INTO retrieval_settings VALUES('p','monitor','{}');",
            )?;
            old.execute(
                "INSERT INTO settings VALUES ('global',?1)",
                [json!({"search_log_queries":enabled}).to_string()],
            )?;
            drop(old);
            let store = Store::open(root.path())?;
            let counts = store.connection.query_row(
                "SELECT count(*),count(query),(SELECT count(*) FROM retrieval_runs),
                 (SELECT count(*) FROM retrieval_settings WHERE kind='monitor'),
                 (SELECT count(*) FROM retrieval_task_queries) FROM search_events",
                [],
                |row| {
                    Ok((
                        row.get::<_, i64>(0)?,
                        row.get::<_, i64>(1)?,
                        row.get::<_, i64>(2)?,
                        row.get::<_, i64>(3)?,
                        row.get::<_, i64>(4)?,
                    ))
                },
            )?;
            let kept = i64::from(enabled);
            assert_eq!(counts, (1, kept, kept, kept, 0));
        }
        Ok(())
    }

    #[test]
    fn migration_and_restore_preserve_existing_document_data() -> Result<()> {
        let root = tempfile::tempdir()?;
        let mut old = Connection::open(root.path().join(DATABASE_NAME))?;
        configure(&old)?;
        old.execute_batch(
            "CREATE TABLE schema_migrations (version INTEGER PRIMARY KEY, applied_at TEXT NOT NULL);
             INSERT INTO schema_migrations VALUES (1, '2026-12-30T00:00:00.000Z');",
        )?;
        old.execute_batch(MIGRATIONS[0])?;
        old.pragma_update(None, "application_id", APPLICATION_ID)?;
        old.pragma_update(None, "user_version", 1)?;
        old.execute(
            "INSERT INTO projects (id, name, path) VALUES ('original', '이전 프로젝트', '/기존 경로')",
            [],
        )?;
        old.execute(
            "INSERT INTO project_paths (project_id, path) VALUES ('original', '/기존 경로')",
            [],
        )?;
        documents::save(
            &mut old,
            decode(
                json!({"project_id": "original", "title": "이전 문서", "body": "마이그레이션 원본"}),
            )?,
        )?;
        drop(old);

        let mut store = Store::open(root.path())?;
        assert_eq!(
            schema(&store.connection)?,
            (APPLICATION_ID, schema_version())
        );
        let listed = store.call("list_backups", json!({}))?;
        let migration = listed[0]["name"].as_str().unwrap();
        assert!(migration.starts_with("knowledge-migration-"));
        let old_snapshot = Connection::open(root.path().join("backups").join(migration))?;
        assert_eq!(schema(&old_snapshot)?, (APPLICATION_ID, 1));
        drop(old_snapshot);
        let documents = store.call(
            "search_documents",
            json!({"project_id": "original", "query": "원본"}),
        )?;
        assert_eq!(documents[0]["title"], "이전 문서");

        store.call(
            "save_entry",
            json!({"project_id": "original", "kind": "memory", "title": "이후 메모", "body": ""}),
        )?;
        store.call("restore_backup", json!({"name": migration}))?;
        assert_eq!(
            schema(&store.connection)?,
            (APPLICATION_ID, schema_version())
        );
        assert_eq!(
            store.call(
                "list_entries",
                json!({"project_id": "original", "kind": "memory"})
            )?,
            json!([])
        );
        assert_eq!(
            store.call("list_documents", json!({"project_id": "original"}))?[0]["title"],
            "이전 문서"
        );
        Ok(())
    }
}
