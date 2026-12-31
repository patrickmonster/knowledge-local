use super::{
    ResourceId, check_revision, encode, nonempty, portable, read_json, require_project, workflow,
};
use anyhow::{Context, Result, ensure};
use rusqlite::{Connection, OptionalExtension, Row, TransactionBehavior, params};
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};
use uuid::Uuid;

pub(super) const SELECT_ENTRY: &str = "SELECT id, project_id, kind, title, body, status, metadata, revision, created_at, updated_at FROM entries";

#[derive(Clone, Deserialize, Serialize)]
pub(super) struct Entry {
    pub(super) id: String,
    pub(super) project_id: String,
    pub(super) kind: String,
    pub(super) title: String,
    pub(super) body: String,
    pub(super) status: String,
    pub(super) metadata: Map<String, Value>,
    pub(super) revision: i64,
    created_at: String,
    updated_at: String,
}

pub(super) fn entry(row: &Row<'_>) -> rusqlite::Result<Entry> {
    Ok(Entry {
        id: row.get(0)?,
        project_id: row.get(1)?,
        kind: row.get(2)?,
        title: row.get(3)?,
        body: row.get(4)?,
        status: row.get(5)?,
        metadata: read_json(row, 6)?,
        revision: row.get(7)?,
        created_at: row.get(8)?,
        updated_at: row.get(9)?,
    })
}

fn kind(value: &str) -> Result<&str> {
    ensure!(
        matches!(
            value,
            "rule" | "skill" | "memory" | "prompt" | "todo" | "issue" | "decision" | "task"
        ),
        "항목 종류가 올바르지 않습니다"
    );
    Ok(value)
}

#[derive(Deserialize)]
pub(super) struct ListInput {
    project_id: String,
    kind: String,
    status: Option<String>,
    query: Option<String>,
    category: Option<String>,
    limit: Option<i64>,
    #[serde(default)]
    offset: i64,
}

pub(super) fn list(connection: &Connection, input: ListInput) -> Result<Value> {
    require_project(connection, &input.project_id)?;
    let kind = kind(&input.kind)?;
    let query = input.query.as_deref().unwrap_or_default().trim();
    let mut statement = connection.prepare(&format!(
        "{SELECT_ENTRY} WHERE project_id = ?1 AND kind = ?2 AND (?3 IS NULL OR status = ?3)
         AND (?4 = '' OR instr(lower(title), lower(?4)) > 0 OR instr(lower(body), lower(?4)) > 0)
         AND (?7 IS NULL OR CASE WHEN kind = 'rule' THEN COALESCE(NULLIF(metadata ->> '$.category', ''), 'other') ELSE metadata ->> '$.category' END = ?7)
         ORDER BY updated_at DESC, id LIMIT ?5 OFFSET ?6"
    ))?;
    let rows = statement
        .query_map(
            params![
                input.project_id,
                kind,
                input.status,
                query,
                input.limit.unwrap_or(200).clamp(1, 1000),
                input.offset.max(0),
                input.category,
            ],
            entry,
        )?
        .collect::<rusqlite::Result<Vec<_>>>()?;
    encode(rows)
}

pub(super) fn read(connection: &Connection, project_id: &str, id: &str) -> Result<Entry> {
    connection
        .query_row(
            &format!("{SELECT_ENTRY} WHERE project_id = ?1 AND id = ?2"),
            params![project_id, id],
            entry,
        )
        .optional()?
        .context("항목을 찾을 수 없습니다")
}

pub(super) fn get(connection: &Connection, input: ResourceId) -> Result<Value> {
    encode(read(connection, &input.project_id, &input.id)?)
}

#[derive(Deserialize)]
pub(super) struct SaveInput {
    pub(super) project_id: String,
    pub(super) kind: String,
    pub(super) id: Option<String>,
    pub(super) title: String,
    pub(super) body: String,
    pub(super) status: Option<String>,
    #[serde(default)]
    pub(super) metadata: Map<String, Value>,
    #[serde(flatten)]
    pub(super) details: Map<String, Value>,
    #[serde(alias = "expected_revision")]
    pub(super) revision: Option<i64>,
}

fn default_status(kind: &str) -> &str {
    match kind {
        "issue" => "open",
        "todo" => "not_started",
        "task" => "in_progress",
        _ => "active",
    }
}

pub(super) fn save(connection: &mut Connection, mut input: SaveInput) -> Result<Value> {
    let tx = connection.transaction_with_behavior(TransactionBehavior::Immediate)?;
    // A file can be imported again from chat history or another open tab.
    if input.details.remove("require_unique_title") == Some(Value::Bool(true))
        && input.kind == "skill"
        && input.id.is_none()
    {
        let exists: bool = tx.query_row(
            "SELECT EXISTS(SELECT 1 FROM entries WHERE project_id = ?1 AND kind = 'skill'
             AND title = ?2 COLLATE NOCASE)",
            params![input.project_id, input.title.trim()],
            |row| row.get(0),
        )?;
        ensure!(!exists, "skillTitleExists");
    }
    if input.kind == "task"
        && let Some(id) = input.id.as_deref()
        && is_run(&tx, id)?
    {
        let current = read(&tx, &input.project_id, id)?;
        ensure!(
            input.status.as_ref().is_none_or(|s| *s == current.status),
            "작업 실행의 상태는 시작, 완료 또는 재개 연산에서 바꿀 수 있습니다"
        );
    }
    if input.kind == "todo" && input.status.is_some() {
        input
            .metadata
            .insert("release_auto".into(), Value::Bool(false));
        input.metadata.insert("release_task_id".into(), Value::Null);
        input
            .metadata
            .insert("release_session_id".into(), Value::Null);
    }
    let saved = write(&tx, input)?;
    let mut response = encode(&saved)?;
    if saved.kind == "decision" {
        response["similar_decisions"] = super::knowledge::similar_decisions(
            &tx,
            &saved.project_id,
            &saved.id,
            &saved.title,
            &saved.body,
            &saved.metadata,
        )?;
    }
    tx.commit()?;
    Ok(response)
}

pub(super) fn write(connection: &Connection, mut input: SaveInput) -> Result<Entry> {
    require_project(connection, &input.project_id)?;
    let kind = kind(&input.kind)?;
    let title = nonempty(&input.title, "항목 제목")?;
    let existing = input
        .id
        .as_deref()
        .map(|id| read(connection, &input.project_id, id))
        .transpose()?;
    if let Some(ref entry) = existing {
        ensure!(entry.kind == kind, "기존 항목의 종류는 변경할 수 없습니다");
        check_revision(input.revision, entry.revision)?;
    }
    let status = nonempty(
        input
            .status
            .as_deref()
            .or(existing.as_ref().map(|entry| entry.status.as_str()))
            .unwrap_or_else(|| default_status(kind)),
        "항목 상태",
    )?;
    input.metadata.append(&mut input.details);
    let mut metadata = existing
        .as_ref()
        .map(|entry| entry.metadata.clone())
        .unwrap_or_default();
    metadata.extend(input.metadata.clone());
    if kind == "todo" {
        workflow::todo_fields(
            connection,
            &input.project_id,
            status,
            existing.as_ref(),
            &input.metadata,
            &mut metadata,
        )?;
    }
    if kind == "issue"
        && !metadata.contains_key("todo_id")
        && let Some(task) = metadata.get("task_id").and_then(Value::as_str)
    {
        let todo: Option<String> = connection
            .query_row(
                "SELECT todo_id FROM task_runs WHERE project_id=?1 AND id=?2",
                params![input.project_id, task],
                |row| row.get(0),
            )
            .optional()?
            .flatten();
        if let Some(todo) = todo {
            metadata.insert("todo_id".into(), Value::String(todo));
        }
    }
    if kind == "issue"
        && !metadata.contains_key("assignee_label")
        && let Some(area) = metadata
            .get("area_id")
            .and_then(Value::as_str)
            .filter(|id| !id.is_empty())
    {
        let label: Option<String> = connection
            .query_row(
                "SELECT assignee_label FROM work_areas WHERE project_id=?1 AND id=?2",
                params![input.project_id, area],
                |row| row.get(0),
            )
            .optional()?;
        if let Some(label) = label {
            metadata.insert("assignee_label".into(), Value::String(label));
        }
    }
    workflow::validate(
        connection,
        &input.project_id,
        kind,
        input.id.as_deref(),
        &metadata,
    )?;
    if kind == "prompt" {
        if metadata.contains_key("name") {
            ensure!(
                title.chars().count() <= 200,
                "Use up to 200 characters for the prompt title"
            );
        }
        super::library::validate(
            connection,
            &input.project_id,
            input.id.as_deref(),
            &input.body,
            &mut metadata,
        )?;
    }
    if kind == "rule"
        && metadata.get("category").is_none_or(|category| {
            category.is_null()
                || category
                    .as_str()
                    .is_some_and(|value| value.trim().is_empty())
        })
    {
        metadata.insert("category".into(), Value::String("other".into()));
    }
    if kind == "memory" {
        ensure!(
            ![title, &input.body, &serde_json::to_string(&metadata)?]
                .iter()
                .any(|value| portable::contains_credentials(value)),
            "인증 정보는 기억에 저장할 수 없습니다"
        );
    }

    let sync_question = kind == "issue"
        && status == "resolved"
        && metadata.get("issue_kind").and_then(Value::as_str) == Some("question")
        && metadata
            .get("answer")
            .and_then(|answer| answer["body"].as_str())
            .is_some()
        && existing.as_ref().is_none_or(|entry| {
            entry.status != status
                || entry.title != title
                || entry.body != input.body
                || ["answer", "tags", "issue_kind"]
                    .iter()
                    .any(|key| entry.metadata.get(*key) != metadata.get(*key))
                || !metadata.contains_key("knowledge_document_id")
        });
    if let Some(ref entry) = existing {
        if !sync_question
            && entry.title == title
            && entry.body == input.body
            && entry.status == status
            && entry.metadata == metadata
        {
            return read(connection, &input.project_id, &entry.id);
        }
        connection.execute(
            "UPDATE entries SET title = ?2, body = ?3, status = ?4, metadata = ?5,
                    revision = revision + 1, updated_at = strftime('%Y-%m-%dT%H:%M:%fZ', 'now')
             WHERE id = ?1",
            params![
                entry.id,
                title,
                input.body,
                status,
                serde_json::to_string(&metadata)?
            ],
        )?;
        return finish_write(connection, &input.project_id, &entry.id, sync_question);
    }
    let id = Uuid::new_v4().to_string();
    connection.execute(
        "INSERT INTO entries (id, project_id, kind, title, body, status, metadata)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)",
        params![
            id,
            input.project_id,
            kind,
            title,
            input.body,
            status,
            serde_json::to_string(&metadata)?
        ],
    )?;
    finish_write(connection, &input.project_id, &id, sync_question)
}

fn finish_write(
    connection: &Connection,
    project_id: &str,
    id: &str,
    sync_question: bool,
) -> Result<Entry> {
    if sync_question {
        let issue = read(connection, project_id, id)?;
        let document_id = workflow::write_issue_document(connection, &issue)?;
        connection.execute(
            "UPDATE entries SET metadata = json_set(metadata, '$.knowledge_document_id', ?2) WHERE id = ?1",
            params![id, document_id],
        )?;
    }
    save_snapshot(connection, project_id, id)
}

fn save_snapshot(connection: &Connection, project_id: &str, id: &str) -> Result<Entry> {
    let saved = read(connection, project_id, id)?;
    connection.execute(
        "INSERT INTO entry_versions (entry_id, revision, snapshot) VALUES (?1, ?2, ?3)",
        params![id, saved.revision, serde_json::to_string(&saved)?],
    )?;
    Ok(saved)
}

pub(super) fn is_run(connection: &Connection, id: &str) -> Result<bool> {
    Ok(connection.query_row(
        "SELECT EXISTS (SELECT 1 FROM task_runs WHERE id = ?1)",
        [id],
        |row| row.get(0),
    )?)
}

pub(super) fn set_status(
    connection: &Connection,
    project_id: &str,
    id: &str,
    status: &str,
) -> Result<()> {
    let changed = connection.execute(
        "UPDATE entries SET status = ?3, revision = revision + 1,
                updated_at = strftime('%Y-%m-%dT%H:%M:%fZ', 'now')
         WHERE id = ?1 AND project_id = ?2 AND status <> ?3",
        params![id, project_id, status],
    )?;
    if changed > 0 {
        save_snapshot(connection, project_id, id)?;
    }
    Ok(())
}

pub(super) fn delete(connection: &mut Connection, input: ResourceId) -> Result<Value> {
    let tx = connection.transaction_with_behavior(TransactionBehavior::Immediate)?;
    let current = read(&tx, &input.project_id, &input.id)?;
    check_revision(input.revision, current.revision)?;
    // 끝나지 않은 작업을 지우면 연결한 할 일을 대기 상태로 돌린다.
    let todo: Option<String> = tx
        .query_row(
            "SELECT todo_id FROM task_runs WHERE id = ?1 AND finished_at IS NULL",
            [&input.id],
            |row| row.get(0),
        )
        .optional()?
        .flatten();
    workflow::unlink_deleted(&tx, &current)?;
    tx.execute("DELETE FROM entries WHERE id = ?1", [&input.id])?;
    if let Some(todo) = todo {
        let busy: bool = tx.query_row(
            "SELECT EXISTS (SELECT 1 FROM task_runs WHERE todo_id = ?1 AND finished_at IS NULL)",
            [&todo],
            |row| row.get(0),
        )?;
        if !busy && read(&tx, &input.project_id, &todo)?.status == "in_progress" {
            set_status(&tx, &input.project_id, &todo, "not_started")?;
        }
    }
    tx.commit()?;
    Ok(serde_json::json!({"deleted": true}))
}

pub(super) fn history(connection: &Connection, input: ResourceId) -> Result<Value> {
    let mut statement = connection.prepare(
        "SELECT v.snapshot FROM entry_versions v JOIN entries e ON e.id = v.entry_id
         WHERE e.project_id = ?1 AND e.id = ?2 ORDER BY v.revision DESC",
    )?;
    let versions = statement
        .query_map(params![input.project_id, input.id], |row| {
            read_json::<Entry>(row, 0)
        })?
        .collect::<rusqlite::Result<Vec<_>>>()?;
    ensure!(!versions.is_empty(), "항목을 찾을 수 없습니다");
    encode(versions)
}
