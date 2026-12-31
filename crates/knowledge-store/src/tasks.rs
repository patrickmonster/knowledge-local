use super::{
    ResourceId, check_revision, decode, documents, encode,
    entries::{self, Entry, SaveInput},
    nonempty, projects, read_json, require_project, workflow,
};
use anyhow::{Context, Result, bail, ensure};
use rusqlite::{Connection, OptionalExtension, Row, TransactionBehavior, params};
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value, json};
use std::collections::BTreeMap;
use uuid::Uuid;

#[derive(Deserialize, Serialize)]
pub(super) struct StartInput {
    project_id: String,
    title: String,
    #[serde(default, alias = "task")]
    body: String,
    request_key: Option<String>,
    branch: Option<String>,
    worktree: Option<String>,
    session_id: Option<String>,
    agent: Option<String>,
    #[serde(default)]
    paths: Vec<String>,
    #[serde(default)]
    graph_nodes: Vec<String>,
    todo_id: Option<String>,
    context_mode: Option<String>,
    token_budget: Option<usize>,
    #[serde(default)]
    related_project_ids: std::collections::BTreeSet<String>,
}

#[derive(Serialize)]
struct Run {
    request_key: Option<String>,
    branch: Option<String>,
    worktree: Option<String>,
    session_id: String,
    paths: Vec<String>,
    graph_nodes: Vec<String>,
    todo_id: Option<String>,
    started_at: String,
    finished_at: Option<String>,
    heartbeat_at: Option<String>,
    #[serde(skip)]
    session_required: bool,
}

fn run(row: &Row<'_>) -> rusqlite::Result<Run> {
    Ok(Run {
        request_key: row.get(0)?,
        branch: row.get(1)?,
        worktree: row.get(2)?,
        session_id: row.get(3)?,
        paths: read_json(row, 4)?,
        graph_nodes: read_json(row, 5)?,
        todo_id: row.get(6)?,
        started_at: row.get(7)?,
        finished_at: row.get(8)?,
        heartbeat_at: row.get(9)?,
        session_required: row.get(10)?,
    })
}

fn read_run(connection: &Connection, project_id: &str, id: &str) -> Result<Run> {
    connection.query_row(
        "SELECT request_key, branch, worktree, session_id, paths, graph_nodes, todo_id, started_at, finished_at, heartbeat_at, session_required
         FROM task_runs WHERE project_id = ?1 AND id = ?2",
        params![project_id, id], run,
    ).optional()?.context("실행한 작업을 찾을 수 없습니다")
}

#[derive(Deserialize, Serialize)]
struct TaskContext {
    context: Value,
    warnings: Vec<Value>,
    blockers: Vec<Value>,
}

fn append_event(
    connection: &Connection,
    id: &str,
    action: &str,
    detail: &impl Serialize,
) -> Result<()> {
    connection.execute(
        "INSERT INTO task_events (task_id, action, detail) VALUES (?1, ?2, ?3)",
        params![id, action, serde_json::to_string(detail)?],
    )?;
    Ok(())
}

fn snapshot(connection: &Connection, id: &str, latest: bool) -> Result<TaskContext> {
    connection
        .query_row(
            "SELECT detail FROM task_events WHERE task_id = ?1 AND action IN ('start', 'resume', 'refresh_context', 'link_todo')
         AND (?2 OR action = 'start')
         ORDER BY sequence DESC LIMIT 1",
            params![id, latest],
            |row| read_json(row, 0),
        )
        .optional()?
        .context("작업 맥락을 찾을 수 없습니다")
}

fn task_response(
    connection: &Connection,
    id: &str,
    project_id: &str,
    include_events: bool,
) -> Result<Value> {
    let entry = entries::read(connection, project_id, id)?;
    let run = read_run(connection, project_id, id)?;
    let context = snapshot(connection, id, true)?;
    let mut result: Map<String, Value> = decode(encode(entry)?)?;
    result.extend(decode::<Map<String, Value>>(encode(&run)?)?);
    result.extend(decode::<Map<String, Value>>(encode(context)?)?);
    result.insert(
        "pull_requests".into(),
        json!(read_prs(
            connection,
            project_id,
            Some(id),
            Some(&run.session_id)
        )?),
    );
    if let Some(feedback) = latest_feedback(connection, id)? {
        result.insert("context_feedback".into(), feedback);
    }
    if let Some(candidates) = result["metadata"].get("decision_candidates").cloned() {
        result.insert("decision_candidates".into(), candidates);
    }
    if include_events {
        result.insert(
            "start_snapshot".into(),
            encode(snapshot(connection, id, false)?)?,
        );
        let mut statement = connection.prepare(
            "SELECT action, detail, created_at FROM task_events WHERE task_id = ?1 ORDER BY sequence",
        )?;
        let events = statement.query_map([id], |row| {
            Ok(json!({"action": row.get::<_, String>(0)?, "detail": read_json::<Value>(row, 1)?,
                      "created_at": row.get::<_, String>(2)?}))
        })?.collect::<rusqlite::Result<Vec<_>>>()?;
        result.insert("events".into(), json!(events));
    }
    encode(result)
}

pub(super) fn start(
    connection: &mut Connection,
    dir: &std::path::Path,
    input: StartInput,
) -> Result<Value> {
    expire(connection, &input.project_id)?;
    let fingerprint = serde_json::to_string(&input)?;
    if let Some(session) = &input.session_id {
        nonempty(session, "Session ID")?;
    }
    let tx = connection.transaction_with_behavior(TransactionBehavior::Immediate)?;
    require_project(&tx, &input.project_id)?;
    if let Some(ref key) = input.request_key {
        nonempty(key, "요청 키")?;
        if let Some((id, previous)) = tx
            .query_row(
                "SELECT id, start_input FROM task_runs WHERE project_id = ?1 AND request_key = ?2",
                params![input.project_id, key],
                |row| Ok((row.get::<_, String>(0)?, row.get::<_, Option<String>>(1)?)),
            )
            .optional()?
        {
            ensure!(
                previous.as_ref().is_none_or(|value| value == &fingerprint),
                "request_key already used with different input"
            );
            let mut result = task_response(&tx, &id, &input.project_id, false)?;
            let initial = snapshot(&tx, &id, false)?;
            ensure!(
                initial.context["session_id"] == result["session_id"],
                "The original task session has been replaced"
            );
            result
                .as_object_mut()
                .unwrap()
                .extend(decode::<Map<String, Value>>(encode(initial)?)?);
            return Ok(result);
        }
    }
    if let Some(ref todo_id) = input.todo_id {
        let todo = entries::read(&tx, &input.project_id, todo_id)?;
        ensure!(todo.kind == "todo", "작업에 연결할 할 일을 선택하세요");
    }
    let mode = input.context_mode.as_deref().unwrap_or("standard");
    let budget = context_budget(mode, input.token_budget)?;
    let mut metadata = Map::new();
    metadata.insert("objective".into(), json!(input.body));
    metadata.insert("context_mode".into(), json!(mode));
    metadata.insert("token_budget".into(), json!(budget));
    if let Some(agent) = input.agent {
        metadata.insert("agent".into(), json!(agent));
    }
    let entry = entries::write(
        &tx,
        SaveInput {
            id: None,
            project_id: input.project_id,
            kind: "task".into(),
            title: input.title,
            body: input.body,
            status: Some("in_progress".into()),
            metadata,
            details: Map::new(),
            revision: None,
        },
    )?;
    tx.execute(
        "INSERT INTO task_runs (id, project_id, request_key, branch, worktree, session_id, paths, graph_nodes, todo_id, start_input)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10)",
        params![entry.id, entry.project_id, input.request_key, input.branch, input.worktree,
                input.session_id.unwrap_or_else(|| Uuid::new_v4().to_string()),
                serde_json::to_string(&input.paths)?, serde_json::to_string(&input.graph_nodes)?, input.todo_id, fingerprint],
    )?;
    let info = read_run(&tx, &entry.project_id, &entry.id)?;
    acquire(&tx, &entry, &info)?;
    let context = build_context(&tx, &entry, &info, mode, budget)?;
    set_run_status(&tx, &entry, &info, &context)?;
    append_event(&tx, &entry.id, "start", &context)?;
    if context.context["sources"]
        .as_array()
        .is_some_and(|sources| sources.iter().any(|source| source["kind"] == "document"))
        && let Some(query) = super::quality::consented_query(
            &tx,
            dir,
            &entry.project_id,
            &document_context_query(&entry),
        )?
    {
        tx.execute(
            "INSERT INTO retrieval_task_queries VALUES (?1,?2)",
            params![entry.id, query],
        )?;
    }
    let result = task_response(&tx, &entry.id, &entry.project_id, false)?;
    tx.commit()?;
    Ok(result)
}

fn context_budget(mode: &str, budget: Option<usize>) -> Result<usize> {
    let default = match mode {
        "minimal" => 2_000,
        "standard" => 6_000,
        "deep" => 16_000,
        "custom" => 6_000,
        _ => bail!("맥락 모드가 올바르지 않습니다"),
    };
    Ok(budget.unwrap_or(default).clamp(256, 64_000))
}

fn set_run_status(
    connection: &Connection,
    task: &Entry,
    info: &Run,
    context: &TaskContext,
) -> Result<()> {
    let status = if context.blockers.is_empty() {
        "in_progress"
    } else {
        "blocked"
    };
    entries::set_status(connection, &task.project_id, &task.id, status)?;
    if context.blockers.is_empty()
        && let Some(ref todo) = info.todo_id
    {
        let todo = entries::read(connection, &task.project_id, todo)?;
        if matches!(todo.status.as_str(), "not_started" | "idea") {
            workflow::patch(connection, todo, Some("in_progress".into()), Map::new())?;
        }
    }
    Ok(())
}

#[derive(Deserialize)]
pub(super) struct ResumeInput {
    #[serde(flatten)]
    resource: ResourceId,
    takeover_session_id: Option<String>,
}

pub(super) fn resume(connection: &mut Connection, request: ResumeInput) -> Result<Value> {
    let input = request.resource;
    expire(connection, &input.project_id)?;
    let tx = connection.transaction_with_behavior(TransactionBehavior::Immediate)?;
    let entry = entries::read(&tx, &input.project_id, &input.id)?;
    check_revision(input.revision, entry.revision)?;
    let mut info = read_run(&tx, &input.project_id, &input.id)?;
    ensure!(
        entry.status != "abandoned",
        "Start a new run after abandonment"
    );
    if info.finished_at.is_none() {
        ensure!(
            request.takeover_session_id.as_deref() == Some(info.session_id.as_str()),
            "Active task takeover requires its current session ID"
        );
        info.session_required = true;
    } else {
        ensure!(
            request.takeover_session_id.is_none(),
            "Task is no longer active"
        );
    }
    tx.execute("DELETE FROM todo_leases WHERE task_id=?1", [&entry.id])?;
    info.session_id = Uuid::new_v4().to_string();
    tx.execute(
        "UPDATE task_runs SET session_id = ?2, finished_at = NULL, finish_input = NULL, session_required = ?3 WHERE id = ?1",
        params![input.id, info.session_id, info.session_required],
    )?;
    acquire(&tx, &entry, &info)?;
    let mode = entry
        .metadata
        .get("context_mode")
        .and_then(Value::as_str)
        .unwrap_or("standard");
    let budget = entry
        .metadata
        .get("token_budget")
        .and_then(Value::as_u64)
        .map(|value| value as usize);
    let context = build_context(&tx, &entry, &info, mode, context_budget(mode, budget)?)?;
    set_run_status(&tx, &entry, &info, &context)?;
    append_event(&tx, &entry.id, "resume", &context)?;
    let result = task_response(&tx, &entry.id, &entry.project_id, false)?;
    tx.commit()?;
    Ok(result)
}

#[derive(Deserialize)]
pub(super) struct FinishInput {
    #[serde(flatten)]
    resource: ResourceId,
    #[serde(alias = "summary", alias = "result")]
    body: String,
    #[serde(alias = "outcome")]
    status: Option<String>,
    #[serde(default)]
    metadata: Map<String, Value>,
    session_id: Option<String>,
    #[serde(default)]
    documents: Vec<Value>,
    #[serde(default)]
    pull_requests: Vec<String>,
    #[serde(default)]
    decisions: String,
    #[serde(flatten)]
    feedback: Feedback,
}

pub(super) fn finish(connection: &mut Connection, mut input: FinishInput) -> Result<Value> {
    expire(connection, &input.resource.project_id)?;
    let tx = connection.transaction_with_behavior(TransactionBehavior::Immediate)?;
    let entry = entries::read(&tx, &input.resource.project_id, &input.resource.id)?;
    let info = read_run(&tx, &entry.project_id, &entry.id)?;
    let status = input.status.take().unwrap_or_else(|| "completed".into());
    let prs = normalize_prs(&input.pull_requests)?;
    let fingerprint = serde_json::to_string(&json!({
        "body":input.body,"status":status,"metadata":input.metadata,"documents":input.documents,
        "pull_requests":prs,"decisions":input.decisions,"feedback":input.feedback
    }))?;
    ensure!(
        entry.status != "abandoned",
        "Abandoned tasks cannot be finished"
    );
    verify_session(&tx, &entry.id, &info, input.session_id.as_deref())?;
    ensure!(
        matches!(
            status.as_str(),
            "completed" | "partial" | "blocked" | "cancelled"
        ),
        "작업 완료 상태가 올바르지 않습니다"
    );
    if info.finished_at.is_some() {
        let previous: Option<String> = tx.query_row(
            "SELECT finish_input FROM task_runs WHERE id=?1",
            [&entry.id],
            |row| row.get(0),
        )?;
        ensure!(
            previous.as_ref().is_none_or(|value| value == &fingerprint),
            "Finish request differs from the saved result"
        );
        ensure!(
            entry.body == input.body
                && entry.status == status
                && input
                    .metadata
                    .iter()
                    .all(|(key, value)| entry.metadata.get(key) == Some(value)),
            "결과를 바꾸려면 작업을 먼저 재개하세요"
        );
        return task_response(&tx, &entry.id, &entry.project_id, false);
    }
    check_revision(input.resource.revision, entry.revision)?;
    if status == "completed" {
        ensure!(
            blockers(&tx, &entry.project_id, info.todo_id.as_deref())?.is_empty(),
            "차단 이슈를 해결한 뒤 작업을 완료하세요"
        );
    }
    ensure!(
        input.documents.len() <= 10,
        "Save at most 10 structured documents"
    );
    let mut document_ids = Vec::new();
    let candidates = decision_candidates(&input.decisions, &input.body, &input.documents);
    for mut document in input.documents {
        ensure!(document.is_object(), "Structured documents must be objects");
        ensure!(
            document["id"].is_null()
                && document["project_id"]
                    .as_str()
                    .is_none_or(|p| p == entry.project_id),
            "Finish documents must be new documents in this project"
        );
        if document["body"].is_null() {
            let sections = document["sections"]
                .as_object()
                .context("Provide document body or sections")?;
            ensure!(
                !sections.is_empty(),
                "Provide at least one document section"
            );
            let mut body = String::new();
            for (heading, text) in sections {
                let text = text.as_str().context("Document sections must be strings")?;
                body.push_str(&format!(
                    "## {}\n\n{}\n\n",
                    nonempty(heading, "Section title")?,
                    nonempty(text, "Section body")?
                ));
            }
            document["body"] = json!(body.trim_end());
        }
        if document["status"].is_null() {
            document["status"] = json!("draft");
        }
        document["project_id"] = json!(entry.project_id);
        document_ids.push(documents::write(&tx, decode(document)?)?.id);
    }
    for url in &prs {
        tx.execute(
            "INSERT INTO task_pull_requests(task_id,session_id,url) VALUES (?1,?2,?3) ON CONFLICT DO NOTHING",
            params![entry.id, info.session_id, url],
        )?;
    }
    input
        .metadata
        .insert("document_ids".into(), json!(document_ids));
    input
        .metadata
        .insert("decision_candidates".into(), candidates);
    let previous_history_id = entry
        .metadata
        .get("history_document_id")
        .and_then(Value::as_str);
    let history_id = documents::write_task_history(
        &tx,
        &entry.project_id,
        &entry.id,
        &info.session_id,
        &entry.title,
        &format!(
            "{}{}",
            input.body,
            pr_section(&read_prs(
                &tx,
                &entry.project_id,
                Some(&entry.id),
                Some(&info.session_id)
            )?)?
        ),
        previous_history_id,
    )?;
    input
        .metadata
        .insert("history_document_id".into(), json!(history_id));
    entries::write(
        &tx,
        SaveInput {
            id: Some(entry.id.clone()),
            project_id: entry.project_id.clone(),
            kind: "task".into(),
            title: entry.title,
            body: input.body,
            status: Some(status.clone()),
            metadata: input.metadata,
            details: Map::new(),
            revision: Some(entry.revision),
        },
    )?;
    tx.execute(
        "UPDATE task_runs SET finished_at = strftime('%Y-%m-%dT%H:%M:%fZ', 'now'), finish_input=?2 WHERE id = ?1",
        params![entry.id, fingerprint],
    )?;
    if let Some(todo) = &info.todo_id
        && (status == "completed" || (status == "partial" && !prs.is_empty()))
    {
        let todo = entries::read(&tx, &entry.project_id, todo)?;
        if !matches!(todo.status.as_str(), "checklist" | "completed")
            && (todo.status != "pending_release"
                || (todo.metadata.get("release_auto") == Some(&Value::Bool(true))
                    && todo
                        .metadata
                        .get("release_task_id")
                        .is_none_or(Value::is_null)))
        {
            let next = if prs.is_empty() {
                "completed"
            } else {
                "pending_release"
            };
            let mut changes = Map::new();
            if !prs.is_empty() {
                changes.insert("release_task_id".into(), json!(entry.id));
                changes.insert("release_auto".into(), json!(true));
                changes.insert("release_session_id".into(), json!(info.session_id));
                if todo
                    .metadata
                    .get("branch")
                    .and_then(Value::as_str)
                    .is_none_or(str::is_empty)
                {
                    changes.insert("branch".into(), json!(info.branch));
                }
            }
            workflow::patch(&tx, todo, Some(next.into()), changes)?;
        }
    }
    tx.execute("DELETE FROM todo_leases WHERE task_id=?1", [&entry.id])?;
    if input.feedback.provided() {
        save_feedback(&tx, &entry.id, input.feedback)?;
    }
    append_event(
        &tx,
        &entry.id,
        "finish",
        &json!({"status": status, "history_document_id": history_id, "session_id": info.session_id}),
    )?;
    let result = task_response(&tx, &entry.id, &entry.project_id, false)?;
    tx.commit()?;
    Ok(result)
}

pub(super) fn get(connection: &Connection, input: ResourceId) -> Result<Value> {
    task_response(connection, &input.id, &input.project_id, true)
}

pub(super) fn get_context(connection: &Connection, input: ResourceId) -> Result<Value> {
    read_run(connection, &input.project_id, &input.id)?;
    encode(snapshot(connection, &input.id, true)?)
}

fn normalized_path(path: &str) -> String {
    let path = path.replace('\\', "/");
    let drive = path
        .as_bytes()
        .get(0..2)
        .is_some_and(|head| head[0].is_ascii_alphabetic() && head[1] == b':');
    let windows = cfg!(windows) || drive || path.starts_with("//");
    let path = if windows { path.to_lowercase() } else { path };
    let path = if let Some(network) = path.strip_prefix("//?/unc/") {
        format!("//{network}")
    } else if let Some(local) = path.strip_prefix("//?/") {
        local.to_owned()
    } else {
        path
    };
    let prefix = if path.starts_with("//") {
        "//"
    } else if path.starts_with('/') {
        "/"
    } else {
        ""
    };
    let parts: Vec<_> = path
        .split('/')
        .filter(|part| !part.is_empty() && *part != ".")
        .collect();
    format!("{prefix}{}", parts.join("/"))
}

fn overlaps(left: &str, right: &str) -> bool {
    let left = normalized_path(left);
    let right = normalized_path(right);
    let below = |path: &str, prefix: &str| {
        path.strip_prefix(prefix).is_some_and(|suffix| {
            suffix.starts_with('/') || prefix.ends_with('/') || prefix.is_empty()
        })
    };
    left == right || below(&left, &right) || below(&right, &left)
}

fn warnings(connection: &Connection, task: &Entry, active: &Run) -> Result<Vec<Value>> {
    let mut statement = connection.prepare(
        "SELECT e.id, e.title, r.branch, r.worktree, r.paths, r.graph_nodes
         FROM task_runs r JOIN entries e ON e.id = r.id
         WHERE r.project_id = ?1 AND r.id <> ?2 AND r.finished_at IS NULL AND e.status = 'in_progress'
         AND NOT EXISTS (SELECT 1 FROM todo_leases l WHERE l.task_id=r.id AND l.expires_at<=unixepoch())
         ORDER BY r.started_at DESC, r.id",
    )?;
    let mut rows = statement.query(params![task.project_id, task.id])?;
    let mut warnings = Vec::new();
    while let Some(row) = rows.next()? {
        let branch: Option<String> = row.get(2)?;
        let worktree: Option<String> = row.get(3)?;
        let paths: Vec<String> = read_json(row, 4)?;
        let nodes: Vec<String> = read_json(row, 5)?;
        let mut reasons = Vec::new();
        if active.branch.is_some() && active.branch == branch {
            reasons.push("branch");
        }
        if let (Some(ours), Some(theirs)) = (&active.worktree, &worktree)
            && normalized_path(ours) == normalized_path(theirs)
        {
            reasons.push("worktree");
        }
        if active
            .paths
            .iter()
            .any(|left| paths.iter().any(|right| overlaps(left, right)))
        {
            reasons.push("paths");
        }
        if active.graph_nodes.iter().any(|node| nodes.contains(node)) {
            reasons.push("graph_nodes");
        }
        if !reasons.is_empty() {
            warnings.push(
                json!({"kind": "concurrent_task", "task_id": row.get::<_, String>(0)?,
                                 "title": row.get::<_, String>(1)?, "reasons": reasons}),
            );
        }
    }
    Ok(warnings)
}

fn blockers(connection: &Connection, project_id: &str, todo: Option<&str>) -> Result<Vec<Value>> {
    let mut statement = connection.prepare(
        "SELECT id, title FROM entries WHERE project_id = ?1 AND kind = 'issue'
         AND status IN ('open', 'in_progress', 'blocked', 'answered') AND json_extract(metadata, '$.blocking') = 1
         AND (json_extract(metadata, '$.todo_id') IS NULL OR json_extract(metadata, '$.todo_id') = ?2)
         ORDER BY updated_at DESC, id",
    )?;
    let blockers = statement.query_map(params![project_id, todo], |row| {
        Ok(json!({"kind": "blocking_issue", "issue_id": row.get::<_, String>(0)?, "title": row.get::<_, String>(1)?}))
    })?.collect::<rusqlite::Result<Vec<_>>>()?;
    Ok(blockers)
}

fn document_context_query(task: &Entry) -> String {
    let objective = task.metadata["objective"].as_str().unwrap_or(&task.body);
    format!("{} {}", task.title, objective)
}

fn build_context(
    connection: &Connection,
    task: &Entry,
    run: &Run,
    mode: &str,
    budget: usize,
) -> Result<TaskContext> {
    let mut warnings = warnings(connection, task, run)?;
    let blockers = blockers(connection, &task.project_id, run.todo_id.as_deref())?;
    let project = projects::get(connection, &task.project_id)?;
    let task_objective = task
        .metadata
        .get("objective")
        .and_then(Value::as_str)
        .unwrap_or(&task.body);
    let mut sources = Vec::new();
    let mut remaining = budget.saturating_sub(160);
    let mut rules: BTreeMap<String, (String, String)> = BTreeMap::new();
    if let Some(name) = project["name"].as_str() {
        push_source(
            &mut sources,
            &mut remaining,
            "project",
            &task.project_id,
            name,
            0,
            project["metadata"]["description"]
                .as_str()
                .unwrap_or_default(),
            false,
        )?;
    }

    let mut statement = connection.prepare(&format!(
        "{} WHERE project_id = ?1 AND id <> ?2
         AND ((kind IN ('rule', 'skill', 'prompt') AND status = 'active')
              OR (kind IN ('memory', 'decision') AND status NOT IN ('archived', 'deprecated'))
              OR (kind = 'issue' AND status IN ('open', 'blocked', 'in_progress', 'answered'))
              OR (kind = 'task' AND status IN ('completed', 'partial', 'blocked')))
         ORDER BY CASE kind WHEN 'rule' THEN 0 WHEN 'issue' THEN 1 WHEN 'skill' THEN 2
                            WHEN 'prompt' THEN 3 WHEN 'decision' THEN 4 ELSE 5 END,
                  COALESCE(json_extract(metadata, '$.priority'), 0) DESC, updated_at DESC, id
         LIMIT 80",
        entries::SELECT_ENTRY,
    ))?;
    let mut prompts = Vec::new();
    let rows = statement.query_map(params![task.project_id, task.id], entries::entry)?;
    for row in rows {
        let entry = row?;
        if mode == "minimal" && !matches!(entry.kind.as_str(), "rule" | "issue") {
            continue;
        }
        if entry.metadata.get("enabled") == Some(&Value::Bool(false)) || !applies(&entry, run) {
            continue;
        }
        if entry.kind == "rule" {
            let key = entry
                .metadata
                .get("key")
                .and_then(Value::as_str)
                .unwrap_or(&entry.title)
                .to_lowercase();
            if let Some((id, body)) = rules.get(&key) {
                if *body != entry.body {
                    warnings.push(json!({"kind": "rule_conflict", "title": entry.title, "rule_ids": [id, entry.id]}));
                }
            } else {
                rules.insert(key, (entry.id.clone(), entry.body.clone()));
            }
        }
        if entry.kind == "prompt" {
            let summary = super::library::summary(&entry);
            let cost = summary.to_string().len() + 1;
            if cost <= remaining {
                remaining -= cost;
                prompts.push(summary);
            }
            continue;
        }
        if entry.kind == "skill" && !matches_trigger(&entry, &task.title, task_objective) {
            continue;
        }
        let instruction = matches!(entry.kind.as_str(), "rule" | "skill");
        push_source(
            &mut sources,
            &mut remaining,
            &entry.kind,
            &entry.id,
            &entry.title,
            entry.revision,
            &entry.body,
            instruction,
        )?;
    }
    if mode != "minimal" && remaining > 160 {
        let query = document_context_query(task);
        let document_limit = if mode == "deep" { 12 } else { 6 };
        for doc in
            documents::related_for_task(connection, &task.project_id, &query, document_limit)?
        {
            if doc.status != "active" {
                continue;
            }
            let body = doc
                .metadata
                .get("summary")
                .and_then(Value::as_str)
                .unwrap_or(&doc.body);
            push_source(
                &mut sources,
                &mut remaining,
                "document",
                &doc.id,
                &doc.title,
                doc.revision,
                body,
                false,
            )?;
        }
    }
    Ok(TaskContext {
        context: json!({"mode": mode, "token_budget": budget, "estimated_tokens": budget - remaining,
                        "estimation": "utf8_bytes", "task_prompts": prompts, "sources": sources, "session_id": run.session_id,
                        "todos": workflow::suggest(connection, task, run.todo_id.as_deref())?}),
        warnings,
        blockers,
    })
}

fn applies(entry: &Entry, run: &Run) -> bool {
    let Some(scope) = entry.metadata.get("scope").and_then(Value::as_object) else {
        return true;
    };
    if let Some(branch) = scope.get("branch").and_then(Value::as_str)
        && run.branch.as_deref() != Some(branch)
    {
        return false;
    }
    if let Some(paths) = scope.get("paths").and_then(Value::as_array)
        && !paths
            .iter()
            .filter_map(Value::as_str)
            .any(|path| run.paths.iter().any(|candidate| overlaps(path, candidate)))
    {
        return false;
    }
    true
}

fn matches_trigger(entry: &Entry, title: &str, objective: &str) -> bool {
    let Some(trigger) = entry.metadata.get("trigger").and_then(Value::as_str) else {
        return true;
    };
    let trigger = trigger.to_lowercase();
    title.to_lowercase().contains(&trigger) || objective.to_lowercase().contains(&trigger)
}

#[allow(clippy::too_many_arguments)]
fn push_source(
    sources: &mut Vec<Value>,
    remaining: &mut usize,
    kind: &str,
    id: &str,
    title: &str,
    revision: i64,
    body: &str,
    instruction: bool,
) -> Result<()> {
    let mut source = json!({"kind": kind, "id": id, "title": title.chars().take(150).collect::<String>(),
                           "revision": revision, "instruction": instruction, "excerpt": "", "truncated": true});
    let header = serde_json::to_vec(&source)?.len() + 1;
    if header > *remaining {
        return Ok(());
    }
    let limit = (*remaining - header).min(2_400);
    let mut excerpt = String::new();
    let mut bytes = 0;
    for character in body.chars() {
        let width = match character {
            '"' | '\\' | '\n' | '\r' | '\t' | '\u{0008}' | '\u{000c}' => 2,
            '\u{0000}'..='\u{001f}' => 6,
            _ => character.len_utf8(),
        };
        if bytes + width > limit {
            break;
        }
        excerpt.push(character);
        bytes += width;
    }
    source["truncated"] = json!(excerpt.len() < body.len());
    source["excerpt"] = json!(excerpt);
    *remaining = remaining.saturating_sub(serde_json::to_vec(&source)?.len() + 1);
    sources.push(source);
    Ok(())
}

pub(super) fn seed_import(
    connection: &Connection,
    project_id: &str,
    id: &str,
    todo_id: Option<&str>,
    started_at: &str,
    finished_at: Option<&str>,
) -> Result<()> {
    let session_id = Uuid::new_v4().to_string();
    connection.execute(
        "INSERT INTO task_runs (id, project_id, session_id, todo_id, started_at, finished_at)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
        params![id, project_id, session_id, todo_id, started_at, finished_at],
    )?;
    let context = TaskContext {
        context: json!({"imported": true, "sources": [], "session_id": session_id}),
        warnings: Vec::new(),
        blockers: Vec::new(),
    };
    append_event(connection, id, "start", &context)
}

fn verify_session(db: &Connection, task: &str, run: &Run, session: Option<&str>) -> Result<()> {
    ensure!(
        session.map_or(!run.session_required, |id| id == run.session_id),
        "The current task session ID is required"
    );
    if run.finished_at.is_none() && run.todo_id.is_some() {
        ensure!(owns_todo(db, run, task)?, "Task no longer owns the todo");
    }
    Ok(())
}

fn owns_todo(db: &Connection, run: &Run, task: &str) -> Result<bool> {
    Ok(db.query_row(
        "SELECT EXISTS(SELECT 1 FROM todo_leases WHERE task_id=?1 AND session_id=?2 AND todo_id=?3 AND expires_at>unixepoch())",
        params![task, run.session_id, run.todo_id], |r| r.get(0),
    )?)
}

fn acquire(db: &Connection, task: &Entry, run: &Run) -> Result<()> {
    let Some(id) = &run.todo_id else {
        return Ok(());
    };
    let todo = entries::read(db, &task.project_id, id)?;
    ensure!(todo.kind == "todo", "Expected a todo");
    let changed = db.execute(
        "INSERT INTO todo_leases(todo_id,task_id,session_id,expires_at)
         VALUES (?1,?2,?3,unixepoch()+3600) ON CONFLICT(todo_id) DO NOTHING",
        params![id, task.id, run.session_id],
    )?;
    ensure!(
        changed == 1,
        "Todo is already leased by another task session"
    );
    db.execute(
        "UPDATE task_runs SET session_required=1, heartbeat_at=strftime('%Y-%m-%dT%H:%M:%fZ','now') WHERE id=?1",
        [&task.id],
    )?;
    // Leave an automatic release eligible for reassignment when the new session finishes.
    if todo.metadata.get("release_auto") == Some(&Value::Bool(true))
        && todo
            .metadata
            .get("release_task_id")
            .is_some_and(Value::is_string)
    {
        workflow::patch(
            db,
            todo,
            None,
            Map::from_iter([
                ("release_task_id".into(), Value::Null),
                ("release_session_id".into(), Value::Null),
            ]),
        )?;
    }
    Ok(())
}

fn abandon(db: &Connection, project: &str, task: &str, reason: &str) -> Result<()> {
    db.execute("DELETE FROM todo_leases WHERE task_id=?1", [task])?;
    db.execute(
        "UPDATE task_runs SET finished_at=strftime('%Y-%m-%dT%H:%M:%fZ','now') WHERE id=?1",
        [task],
    )?;
    let entry = entries::read(db, project, task)?;
    workflow::patch(
        db,
        entry,
        Some("abandoned".into()),
        Map::from_iter([("close_reason".into(), json!(reason))]),
    )?;
    append_event(db, task, "abandon", &json!({"reason":reason}))
}

fn expire_leases(db: &mut Connection, project: Option<&str>) -> Result<usize> {
    let tx = db.transaction_with_behavior(TransactionBehavior::Immediate)?;
    let expired = {
        let mut stmt = tx.prepare(
            "SELECT r.project_id,r.id FROM todo_leases l JOIN task_runs r ON r.id=l.task_id
            WHERE (?1 IS NULL OR r.project_id=?1) AND l.expires_at<=unixepoch()",
        )?;
        stmt.query_map([project], |r| {
            Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?))
        })?
        .collect::<rusqlite::Result<Vec<_>>>()?
    };
    for (project, id) in &expired {
        abandon(&tx, project, id, "lease_expired")?;
    }
    tx.commit()?;
    Ok(expired.len())
}

pub(super) fn expire(db: &mut Connection, project: &str) -> Result<()> {
    expire_leases(db, Some(project)).map(|_| ())
}

pub(super) fn expire_all(db: &mut Connection) -> Result<Value> {
    encode(expire_leases(db, None)?)
}

#[derive(Deserialize)]
pub(super) struct SessionInput {
    #[serde(flatten)]
    resource: ResourceId,
    session_id: Option<String>,
}

pub(super) fn heartbeat(db: &mut Connection, input: SessionInput) -> Result<Value> {
    let project = &input.resource.project_id;
    let id = &input.resource.id;
    expire(db, project)?;
    let tx = db.transaction_with_behavior(TransactionBehavior::Immediate)?;
    let run = read_run(&tx, project, id)?;
    verify_session(&tx, id, &run, input.session_id.as_deref())?;
    ensure!(run.finished_at.is_none(), "Task is closed");
    if run.todo_id.is_some() {
        tx.execute(
            "UPDATE todo_leases SET expires_at=unixepoch()+3600 WHERE task_id=?1",
            [id],
        )?;
    }
    tx.execute(
        "UPDATE task_runs SET heartbeat_at=strftime('%Y-%m-%dT%H:%M:%fZ','now') WHERE id=?1",
        [id],
    )?;
    let result = task_response(&tx, id, project, false)?;
    tx.commit()?;
    Ok(result)
}

#[derive(Deserialize)]
pub(super) struct LinkInput {
    #[serde(flatten)]
    task: SessionInput,
    todo_id: Option<String>,
}

fn rebuild(db: &Connection, task: &Entry, run: &Run) -> Result<TaskContext> {
    let mode = task
        .metadata
        .get("context_mode")
        .and_then(Value::as_str)
        .unwrap_or("standard");
    let budget = task
        .metadata
        .get("token_budget")
        .and_then(Value::as_u64)
        .map(|n| n as usize);
    build_context(db, task, run, mode, context_budget(mode, budget)?)
}

pub(super) fn link_todo(db: &mut Connection, input: LinkInput) -> Result<Value> {
    let project = &input.task.resource.project_id;
    let id = &input.task.resource.id;
    expire(db, project)?;
    let tx = db.transaction_with_behavior(TransactionBehavior::Immediate)?;
    let mut info = read_run(&tx, project, id)?;
    verify_session(&tx, id, &info, input.task.session_id.as_deref())?;
    let task = entries::read(&tx, project, id)?;
    check_revision(input.task.resource.revision, task.revision)?;
    let todo = input.todo_id.filter(|id| !id.is_empty());
    if info.todo_id != todo {
        ensure!(
            todo.is_none() || info.finished_at.is_none(),
            "Closed tasks cannot attach a todo"
        );
        if let Some(previous) = &info.todo_id {
            workflow::clear_release_owner(&tx, entries::read(&tx, project, previous)?, Some(id))?;
        }
        tx.execute("DELETE FROM todo_leases WHERE task_id=?1", [id])?;
        tx.execute(
            "UPDATE task_runs SET todo_id=?2 WHERE id=?1",
            params![id, todo],
        )?;
        info.todo_id = todo;
        acquire(&tx, &task, &info)?;
        let context = rebuild(&tx, &task, &info)?;
        if info.finished_at.is_none() {
            set_run_status(&tx, &task, &info, &context)?;
        }
        append_event(&tx, id, "link_todo", &context)?;
    }
    let result = task_response(&tx, id, project, false)?;
    tx.commit()?;
    Ok(result)
}

pub(super) fn refresh(db: &mut Connection, input: SessionInput) -> Result<Value> {
    let project = &input.resource.project_id;
    let id = &input.resource.id;
    expire(db, project)?;
    let tx = db.transaction_with_behavior(TransactionBehavior::Immediate)?;
    let info = read_run(&tx, project, id)?;
    verify_session(&tx, id, &info, input.session_id.as_deref())?;
    ensure!(info.finished_at.is_none(), "Task is closed");
    let task = entries::read(&tx, project, id)?;
    check_revision(input.resource.revision, task.revision)?;
    let context = rebuild(&tx, &task, &info)?;
    set_run_status(&tx, &task, &info, &context)?;
    append_event(&tx, id, "refresh_context", &context)?;
    let result = task_response(&tx, id, project, false)?;
    tx.commit()?;
    Ok(result)
}

#[derive(Deserialize)]
pub(super) struct CloseInput {
    #[serde(flatten)]
    task: SessionInput,
    reason: String,
}

pub(super) fn close(db: &mut Connection, input: CloseInput) -> Result<Value> {
    let project = &input.task.resource.project_id;
    let id = &input.task.resource.id;
    expire(db, project)?;
    let tx = db.transaction_with_behavior(TransactionBehavior::Immediate)?;
    let info = read_run(&tx, project, id)?;
    verify_session(&tx, id, &info, input.task.session_id.as_deref())?;
    ensure!(info.finished_at.is_none(), "Task is closed");
    check_revision(
        input.task.resource.revision,
        entries::read(&tx, project, id)?.revision,
    )?;
    abandon(&tx, project, id, nonempty(&input.reason, "Close reason")?)?;
    let result = task_response(&tx, id, project, false)?;
    tx.commit()?;
    Ok(result)
}

#[derive(Deserialize)]
pub(super) struct TaskList {
    project_id: String,
    status: Option<String>,
    todo_id: Option<String>,
    query: Option<String>,
    limit: Option<i64>,
    older_than_days: Option<i64>,
    #[serde(default)]
    apply: bool,
    reason: Option<String>,
    expected_task_ids: Option<Vec<String>>,
}

fn list_ids(db: &Connection, input: &TaskList) -> Result<Vec<(String, i64)>> {
    require_project(db, &input.project_id)?;
    let mut stmt = db.prepare(
        "SELECT r.id, CAST(julianday('now')-julianday(r.started_at) AS INTEGER)
        FROM task_runs r JOIN entries e ON e.id=r.id WHERE r.project_id=?1
          AND (?2 IS NULL OR ?2='all' OR (?2='open' AND r.finished_at IS NULL) OR e.status=?2)
          AND (?3 IS NULL OR r.todo_id=?3)
          AND (?4 IS NULL OR instr(lower(e.title || ' ' || e.body),lower(?4))>0)
          AND (?5 IS NULL OR julianday('now')-julianday(r.started_at)>=?5)
        ORDER BY r.started_at DESC,r.rowid DESC LIMIT ?6",
    )?;
    Ok(stmt
        .query_map(
            params![
                input.project_id,
                input.status,
                input.todo_id,
                input.query,
                input.older_than_days,
                input.limit.unwrap_or(200).clamp(1, 200)
            ],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )?
        .collect::<rusqlite::Result<_>>()?)
}

pub(super) fn list_runs(db: &mut Connection, input: TaskList) -> Result<Value> {
    expire(db, &input.project_id)?;
    let result = list_ids(db, &input)?
        .into_iter()
        .map(|(id, age)| {
            let mut task = task_response(db, &id, &input.project_id, false)?;
            task["age_days"] = json!(age);
            Ok(task)
        })
        .collect::<Result<Vec<_>>>()?;
    encode(result)
}

pub(super) fn cleanup(db: &mut Connection, mut input: TaskList) -> Result<Value> {
    expire(db, &input.project_id)?;
    input.status = Some("open".into());
    input.older_than_days = Some(input.older_than_days.unwrap_or(7).clamp(1, 365));
    let tx = db.transaction_with_behavior(TransactionBehavior::Immediate)?;
    let candidates = list_ids(&tx, &input)?;
    if input.apply
        && let Some(expected) = &input.expected_task_ids
    {
        ensure!(
            candidates.iter().map(|(id, _)| id).eq(expected.iter()),
            "The cleanup preview has changed. Preview the current runs again."
        );
    }
    let mut result = Vec::new();
    let reason = if input.apply {
        Some(nonempty(
            input.reason.as_deref().unwrap_or_default(),
            "Close reason",
        )?)
    } else {
        None
    };
    for (id, age) in candidates {
        if let Some(reason) = reason {
            abandon(&tx, &input.project_id, &id, reason)?;
        }
        let mut task = task_response(&tx, &id, &input.project_id, false)?;
        task["age_days"] = json!(age);
        result.push(task);
    }
    tx.commit()?;
    Ok(json!({"applied":input.apply,"tasks":result}))
}

#[derive(Default, Deserialize, Serialize)]
struct Feedback {
    used_sources: Option<Vec<String>>,
    misleading_sources: Option<Vec<String>>,
    missing_knowledge: Option<Vec<String>>,
}

impl Feedback {
    fn provided(&self) -> bool {
        self.used_sources.is_some()
            || self.misleading_sources.is_some()
            || self.missing_knowledge.is_some()
    }
}

#[derive(Deserialize)]
pub(super) struct FeedbackInput {
    #[serde(flatten)]
    task: SessionInput,
    #[serde(flatten)]
    feedback: Feedback,
}

fn latest_feedback(db: &Connection, id: &str) -> Result<Option<Value>> {
    Ok(db.query_row(
        "SELECT detail FROM task_events WHERE task_id=?1 AND action='context_feedback' ORDER BY sequence DESC LIMIT 1",
        [id], |row| read_json(row,0),
    ).optional()?)
}

fn save_feedback(db: &Connection, id: &str, feedback: Feedback) -> Result<Value> {
    let used = feedback.used_sources.unwrap_or_default();
    let misleading = feedback.misleading_sources.unwrap_or_default();
    let missing = feedback.missing_knowledge.unwrap_or_default();
    ensure!(
        [used.len(), misleading.len(), missing.len()]
            .into_iter()
            .all(|n| n <= 50),
        "Use at most 50 items per feedback field"
    );
    let mut statement = db.prepare(
        "SELECT detail FROM task_events WHERE task_id=?1
        AND action IN ('start','resume','refresh_context','link_todo') ORDER BY sequence",
    )?;
    let mut offered = Vec::new();
    for context in statement.query_map([id], |row| read_json::<TaskContext>(row, 0))? {
        let context = context?;
        for source in context.context["sources"].as_array().into_iter().flatten() {
            if let Some(id) = source["id"].as_str()
                && !offered.iter().any(|value| value == id)
            {
                offered.push(id.to_owned());
            }
        }
    }
    let unused = offered
        .iter()
        .filter(|id| !used.contains(id) && !misleading.contains(id))
        .collect::<Vec<_>>();
    let result = json!({"used_sources":used,"misleading_sources":misleading,"missing_knowledge":missing,
        "offered_sources":offered,"unused_sources":unused});
    if latest_feedback(db, id)?.as_ref() != Some(&result) {
        append_event(db, id, "context_feedback", &result)?;
    }
    Ok(result)
}

pub(super) fn feedback(db: &mut Connection, input: FeedbackInput) -> Result<Value> {
    let tx = db.transaction_with_behavior(TransactionBehavior::Immediate)?;
    let id = &input.task.resource.id;
    let info = read_run(&tx, &input.task.resource.project_id, id)?;
    verify_session(&tx, id, &info, input.task.session_id.as_deref())?;
    let result = save_feedback(&tx, id, input.feedback)?;
    tx.commit()?;
    Ok(result)
}

fn decision_candidates(decisions: &str, body: &str, documents: &[Value]) -> Value {
    let mut candidates = Vec::new();
    let mut seen = std::collections::HashSet::new();
    for line in decisions
        .lines()
        .chain(body.lines())
        .flat_map(|line| line.split(". "))
    {
        let line = line.trim().trim_start_matches(['-', '*', ' ']);
        let lower = line.to_lowercase();
        if line.starts_with(['#', '`'])
            || ![
                "결정",
                "하기로",
                "채택",
                "도입",
                "유지",
                "대신",
                "decide",
                "adopt",
                "choose",
                "chose",
                "selected",
                "agreed",
            ]
            .iter()
            .any(|marker| lower.contains(marker))
        {
            continue;
        }
        let (choice, reason) = [" because ", " 이유:", " — "]
            .into_iter()
            .find_map(|separator| line.split_once(separator))
            .unwrap_or((line, "Unconfirmed / 미확인"));
        let title: String = choice.chars().take(120).collect();
        if !seen.insert(choice.trim_end_matches('.').to_lowercase())
            || documents.iter().any(|doc| {
                doc["kind"] == "decision"
                    && (doc["title"]
                        .as_str()
                        .is_some_and(|existing| existing.eq_ignore_ascii_case(&title))
                        || doc["body"]
                            .as_str()
                            .is_some_and(|body| body.contains(choice))
                        || doc["sections"].as_object().is_some_and(|sections| {
                            sections.values().any(|value| {
                                value.as_str().is_some_and(|body| body.contains(choice))
                            })
                        }))
            })
        {
            continue;
        }
        candidates.push(
            json!({"text":line,"draft":{"kind":"decision","status":"draft","title":title,
            "body":format!("## Decision / 결정\n\n{choice}\n\n## Rationale / 이유\n\n{reason}")}}),
        );
        if candidates.len() == 5 {
            break;
        }
    }
    json!(candidates)
}

fn normalize_prs(values: &[String]) -> Result<Vec<String>> {
    ensure!(values.len() <= 10, "Track at most 10 pull requests");
    let mut urls = Vec::new();
    for value in values {
        let value = value.trim().trim_end_matches('/');
        let url = if let Some((repo, number)) = value.split_once('#') {
            format!("https://github.com/{repo}/pull/{number}")
        } else {
            value.to_owned()
        };
        let parts: Vec<_> = url
            .strip_prefix("https://github.com/")
            .unwrap_or_default()
            .split('/')
            .collect();
        ensure!(
            parts.len() == 4
                && parts[2] == "pull"
                && parts[3].parse::<u64>().is_ok_and(|n| n > 0)
                && parts[..2].iter().all(|part| !part.is_empty()
                    && part
                        .bytes()
                        .all(|b| b.is_ascii_alphanumeric() || b"_.-".contains(&b))),
            "Invalid GitHub pull request"
        );
        let normalized = format!(
            "https://github.com/{}/{}/pull/{}",
            parts[0].to_ascii_lowercase(),
            parts[1].to_ascii_lowercase(),
            parts[3].parse::<u64>()?
        );
        if !urls.contains(&normalized) {
            urls.push(normalized);
        }
    }
    urls.sort_unstable();
    Ok(urls)
}

fn read_prs(
    db: &Connection,
    project: &str,
    task: Option<&str>,
    session: Option<&str>,
) -> Result<Vec<Value>> {
    let mut stmt = db.prepare(
        "SELECT p.task_id,p.session_id,p.url,p.state FROM task_pull_requests p
        JOIN task_runs r ON r.id=p.task_id
        WHERE r.project_id=?1 AND (?2 IS NULL OR r.id=?2) AND (?3 IS NULL OR p.session_id=?3)
        ORDER BY p.task_id,p.session_id,p.url",
    )?;
    Ok(stmt
        .query_map(params![project, task, session], |r| {
            Ok(
                json!({"task_id":r.get::<_,String>(0)?, "session_id":r.get::<_,String>(1)?,
        "url":r.get::<_,String>(2)?,"state":r.get::<_,String>(3)?}),
            )
        })?
        .collect::<rusqlite::Result<_>>()?)
}

pub(super) fn list_prs(db: &Connection, input: workflow::ProjectInput) -> Result<Value> {
    require_project(db, &input.project_id)?;
    encode(read_prs(db, &input.project_id, None, None)?)
}

fn pr_section(prs: &[Value]) -> Result<String> {
    if prs.is_empty() {
        return Ok(String::new());
    }
    let mut section = "\n\n<!-- task-prs:start -->\n## Pull requests\n".to_owned();
    for pr in prs {
        let url = pr["url"].as_str().context("PR URL missing")?;
        let state = pr["state"].as_str().context("PR state missing")?;
        section.push_str(&format!("\n- [{url}]({url}) · {state}"));
    }
    section.push_str("\n<!-- task-prs:end -->");
    Ok(section)
}

fn complete_release(db: &Connection, project: &str, task: &str, run: &Run) -> Result<bool> {
    let Some(id) = &run.todo_id else {
        return Ok(false);
    };
    let todo = entries::read(db, project, id)?;
    if run.finished_at.is_none()
        || todo.status != "pending_release"
        || todo.metadata.get("release_auto") != Some(&Value::Bool(true))
        || todo.metadata.get("release_task_id").and_then(Value::as_str) != Some(task)
        || todo
            .metadata
            .get("release_session_id")
            .and_then(Value::as_str)
            != Some(run.session_id.as_str())
    {
        return Ok(false);
    }
    let prs = read_prs(db, project, Some(task), Some(&run.session_id))?;
    if prs.iter().all(|pr| pr["state"] != "open")
        && prs
            .iter()
            .any(|pr| pr["state"] == "merged" || pr["state"] == "deployed")
        && blockers(db, project, Some(id))?.is_empty()
    {
        workflow::patch(db, todo, Some("completed".into()), Map::new())?;
        return Ok(true);
    }
    Ok(false)
}

pub(super) fn reconcile_releases(
    db: &mut Connection,
    input: workflow::ProjectInput,
) -> Result<Value> {
    let tx = db.transaction_with_behavior(TransactionBehavior::Immediate)?;
    require_project(&tx, &input.project_id)?;
    let tasks = {
        let mut stmt = tx.prepare(
            "SELECT r.id FROM task_runs r JOIN entries t ON t.id=r.todo_id
             WHERE r.project_id=?1 AND r.finished_at IS NOT NULL AND t.status='pending_release'
             AND json_extract(t.metadata,'$.release_auto')=1
             AND json_extract(t.metadata,'$.release_task_id')=r.id
             AND json_extract(t.metadata,'$.release_session_id')=r.session_id",
        )?;
        stmt.query_map([&input.project_id], |r| r.get::<_, String>(0))?
            .collect::<rusqlite::Result<Vec<_>>>()?
    };
    let mut completed = 0;
    for task in tasks {
        let run = read_run(&tx, &input.project_id, &task)?;
        completed += usize::from(complete_release(&tx, &input.project_id, &task, &run)?);
    }
    tx.commit()?;
    encode(completed)
}

#[derive(Deserialize)]
pub(super) struct PrInput {
    project_id: String,
    task_id: String,
    session_id: String,
    url: String,
    state: String,
}

pub(super) fn record_pr(db: &mut Connection, input: PrInput) -> Result<Value> {
    ensure!(
        matches!(
            input.state.as_str(),
            "open" | "merged" | "closed" | "deployed"
        ),
        "Invalid PR state"
    );
    let url = normalize_prs(&[input.url])?.remove(0);
    let tx = db.transaction_with_behavior(TransactionBehavior::Immediate)?;
    let task = entries::read(&tx, &input.project_id, &input.task_id)?;
    let run = read_run(&tx, &input.project_id, &input.task_id)?;
    let mut prs = read_prs(
        &tx,
        &task.project_id,
        Some(&task.id),
        Some(&input.session_id),
    )?;
    let index = prs
        .iter()
        .position(|pr| pr["url"] == url)
        .context("Pull request is not tracked by this task session")?;
    let previous = prs[index]["state"].as_str().context("PR state missing")?;
    let state = match (previous, input.state.as_str()) {
        ("deployed", _) | ("merged", "open" | "closed") => previous,
        (_, state) => state,
    };
    let current = input.session_id == run.session_id && run.finished_at.is_some();
    if state != previous {
        tx.execute(
            "UPDATE task_pull_requests SET state=?4 WHERE task_id=?1 AND session_id=?2 AND url=?3",
            params![task.id, input.session_id, url, state],
        )?;
        append_event(
            &tx,
            &task.id,
            "pr_status",
            &json!({"session_id":input.session_id,"url":url,"state":state}),
        )?;
        if current
            && let Some(history) = task
                .metadata
                .get("history_document_id")
                .and_then(Value::as_str)
            && let Ok(document) = documents::read(&tx, &task.project_id, history)
            && document.deleted_at.is_none()
            && document.metadata.get("task_id").and_then(Value::as_str) == Some(task.id.as_str())
            && document
                .metadata
                .get("task_session_id")
                .and_then(Value::as_str)
                == Some(input.session_id.as_str())
        {
            // Replace only the exact generated section. A manual edit to it takes precedence.
            let old = pr_section(&prs)?;
            if document.body.match_indices(&old).count() == 1 {
                prs[index]["state"] = json!(state);
                let body = document.body.replacen(&old, &pr_section(&prs)?, 1);
                documents::write(
                    &tx,
                    decode(json!({
                        "project_id": task.project_id, "id": document.id, "title": document.title,
                        "body": body, "revision": document.revision,
                    }))?,
                )?;
            }
        }
    }
    if current {
        complete_release(&tx, &task.project_id, &task.id, &run)?;
    }
    let result = task_response(&tx, &task.id, &task.project_id, false)?;
    tx.commit()?;
    Ok(result)
}

#[cfg(test)]
mod tests {
    use super::{normalized_path, overlaps};

    #[test]
    fn windows_worktree_aliases_and_file_boundaries_match() {
        assert_eq!(
            normalized_path(r"\\?\C:\작업 폴더\Source"),
            normalized_path(r"c:/작업 폴더/source")
        );
        assert_eq!(
            normalized_path(r"\\?\UNC\서버\Shared\작업"),
            normalized_path(r"\\서버\shared\작업")
        );
        assert!(overlaps(
            r"\\?\C:\작업 폴더\SRC",
            r"c:\작업 폴더\src\file.rs"
        ));
        assert!(!overlaps(
            r"\\srv\share\src",
            r"\\srv\share\src-old\file.rs"
        ));
    }
}
