use super::{
    ResourceId, check_revision, decode, documents, encode,
    entries::{self, Entry, SaveInput},
    nonempty, projects, read_json, require_project,
};
use anyhow::{Context, Result, bail, ensure};
use rusqlite::{Connection, OptionalExtension, Row, TransactionBehavior, params};
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value, json};
use std::collections::BTreeMap;
use uuid::Uuid;

#[derive(Deserialize)]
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
    })
}

fn read_run(connection: &Connection, project_id: &str, id: &str) -> Result<Run> {
    connection.query_row(
        "SELECT request_key, branch, worktree, session_id, paths, graph_nodes, todo_id, started_at, finished_at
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

fn snapshot(connection: &Connection, id: &str) -> Result<TaskContext> {
    connection
        .query_row(
            "SELECT detail FROM task_events WHERE task_id = ?1 AND action IN ('start', 'resume')
         ORDER BY sequence DESC LIMIT 1",
            [id],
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
    let context = snapshot(connection, id)?;
    let mut result: Map<String, Value> = decode(encode(entry)?)?;
    result.extend(decode::<Map<String, Value>>(encode(run)?)?);
    result.extend(decode::<Map<String, Value>>(encode(context)?)?);
    if include_events {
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

pub(super) fn start(connection: &mut Connection, input: StartInput) -> Result<Value> {
    let tx = connection.transaction_with_behavior(TransactionBehavior::Immediate)?;
    require_project(&tx, &input.project_id)?;
    if let Some(ref key) = input.request_key {
        nonempty(key, "요청 키")?;
        if let Some(id) = tx
            .query_row(
                "SELECT id FROM task_runs WHERE project_id = ?1 AND request_key = ?2",
                params![input.project_id, key],
                |row| row.get::<_, String>(0),
            )
            .optional()?
        {
            return task_response(&tx, &id, &input.project_id, false);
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
        "INSERT INTO task_runs (id, project_id, request_key, branch, worktree, session_id, paths, graph_nodes, todo_id)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9)",
        params![entry.id, entry.project_id, input.request_key, input.branch, input.worktree,
                input.session_id.unwrap_or_else(|| Uuid::new_v4().to_string()),
                serde_json::to_string(&input.paths)?, serde_json::to_string(&input.graph_nodes)?, input.todo_id],
    )?;
    let info = read_run(&tx, &entry.project_id, &entry.id)?;
    let context = build_context(&tx, &entry, &info, mode, budget)?;
    set_run_status(&tx, &entry, &info, &context)?;
    append_event(&tx, &entry.id, "start", &context)?;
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
        entries::set_status(connection, &task.project_id, todo, "in_progress")?;
    }
    Ok(())
}

pub(super) fn resume(connection: &mut Connection, input: ResourceId) -> Result<Value> {
    let tx = connection.transaction_with_behavior(TransactionBehavior::Immediate)?;
    let entry = entries::read(&tx, &input.project_id, &input.id)?;
    check_revision(input.revision, entry.revision)?;
    let mut info = read_run(&tx, &input.project_id, &input.id)?;
    info.session_id = Uuid::new_v4().to_string();
    tx.execute(
        "UPDATE task_runs SET session_id = ?2, finished_at = NULL WHERE id = ?1",
        params![input.id, info.session_id],
    )?;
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
    status: Option<String>,
    #[serde(default)]
    metadata: Map<String, Value>,
}

pub(super) fn finish(connection: &mut Connection, mut input: FinishInput) -> Result<Value> {
    let tx = connection.transaction_with_behavior(TransactionBehavior::Immediate)?;
    let entry = entries::read(&tx, &input.resource.project_id, &input.resource.id)?;
    let info = read_run(&tx, &entry.project_id, &entry.id)?;
    let status = input.status.unwrap_or_else(|| "completed".into());
    ensure!(
        matches!(
            status.as_str(),
            "completed" | "partial" | "blocked" | "cancelled"
        ),
        "작업 완료 상태가 올바르지 않습니다"
    );
    if info.finished_at.is_some() {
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
    let previous_history_id = entry
        .metadata
        .get("history_document_id")
        .and_then(Value::as_str);
    let history_id = documents::write_task_history(
        &tx,
        &entry.project_id,
        &entry.id,
        &entry.title,
        &input.body,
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
        "UPDATE task_runs SET finished_at = strftime('%Y-%m-%dT%H:%M:%fZ', 'now') WHERE id = ?1",
        [&entry.id],
    )?;
    if let Some(ref todo) = info.todo_id {
        if status == "completed" {
            entries::set_status(&tx, &entry.project_id, todo, "completed")?;
        } else {
            let has_active_run: bool = tx.query_row(
                "SELECT EXISTS (SELECT 1 FROM task_runs WHERE project_id = ?1 AND todo_id = ?2
                                AND finished_at IS NULL)",
                params![entry.project_id, todo],
                |row| row.get(0),
            )?;
            if !has_active_run
                && entries::read(&tx, &entry.project_id, todo)?.status == "in_progress"
            {
                entries::set_status(&tx, &entry.project_id, todo, "not_started")?;
            }
        }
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
    encode(snapshot(connection, &input.id)?)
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
        if matches!(entry.kind.as_str(), "skill" | "prompt")
            && !matches_trigger(&entry, &task.title, task_objective)
        {
            continue;
        }
        let instruction = matches!(entry.kind.as_str(), "rule" | "skill" | "prompt");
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
        let query = format!("{} {}", task.title, task_objective);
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
                        "estimation": "utf8_bytes", "sources": sources, "session_id": run.session_id}),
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
