use super::{
    ResourceId, check_revision, decode, documents, encode,
    entries::{self, Entry, SaveInput},
    nonempty, require_project,
};
use anyhow::{Context, Result, ensure};
use rusqlite::{Connection, OptionalExtension, TransactionBehavior, params};
use serde::Deserialize;
use serde_json::{Map, Value, json};

pub(super) const TODO_STATUSES: &[&str] = &[
    "not_started",
    "in_progress",
    "in_review",
    "checklist",
    "pending_release",
    "idea",
    "completed",
];

fn ids(value: Option<&Value>) -> impl Iterator<Item = &str> {
    value
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .filter_map(Value::as_str)
}

fn link<'a>(metadata: &'a Map<String, Value>, key: &str) -> Option<&'a str> {
    metadata
        .get(key)
        .and_then(Value::as_str)
        .filter(|id| !id.is_empty())
}

fn require_kind(db: &Connection, project: &str, id: &str, kind: &str) -> Result<Entry> {
    let entry = entries::read(db, project, id)?;
    ensure!(
        entry.kind == kind,
        "연결할 항목 종류가 올바르지 않습니다 / Invalid linked entry kind"
    );
    Ok(entry)
}

fn todos(db: &Connection, project: &str) -> Result<Vec<Entry>> {
    let mut statement = db.prepare(&format!(
        "{} WHERE project_id = ?1 AND kind = 'todo'
         ORDER BY CASE json_extract(metadata, '$.priority') WHEN 'high' THEN 0 WHEN 'low' THEN 2 ELSE 1 END,
         COALESCE(json_extract(metadata, '$.position'), 0), created_at, id", entries::SELECT_ENTRY
    ))?;
    Ok(statement
        .query_map([project], entries::entry)?
        .collect::<rusqlite::Result<_>>()?)
}

pub(super) fn validate(
    db: &Connection,
    project: &str,
    kind: &str,
    id: Option<&str>,
    metadata: &Map<String, Value>,
) -> Result<()> {
    if kind == "issue" {
        if let Some(todo) = link(metadata, "todo_id") {
            require_kind(db, project, todo, "todo")?;
        }
        if let Some(task) = link(metadata, "task_id") {
            require_kind(db, project, task, "task")?;
        }
        if let Some(doc) = link(metadata, "document_id") {
            documents::read(db, project, doc)?;
        }
        if let Some(area) = link(metadata, "area_id") {
            read_area(db, project, area)?;
        }
        if let Some(kind) = link(metadata, "issue_kind") {
            ensure!(matches!(kind, "issue" | "question"), "Invalid issue kind");
        }
    }
    if kind != "todo" {
        return Ok(());
    }
    if let Some(progress) = metadata.get("progress").filter(|value| !value.is_null()) {
        ensure!(
            progress.as_u64().is_some_and(|value| value <= 100),
            "Progress must be an integer from 0 to 100"
        );
    }
    if let Some(priority) = link(metadata, "priority") {
        ensure!(
            matches!(priority, "high" | "medium" | "low"),
            "Invalid priority"
        );
    }
    if let Some(branch) = link(metadata, "branch") {
        ensure!(
            branch.chars().count() <= 200
                && !branch.chars().any(|c| c.is_whitespace() || c.is_control()),
            "Invalid branch"
        );
    }
    let start = link(metadata, "start_date");
    let due = link(metadata, "due_date");
    for date in [start, due].into_iter().flatten() {
        let valid: bool = db.query_row(
            "SELECT length(?1) = 10 AND COALESCE(date(?1, '+0 days') = ?1, 0)",
            [date],
            |r| r.get(0),
        )?;
        ensure!(valid, "Dates must use YYYY-MM-DD");
    }
    if let (Some(start), Some(due)) = (start, due) {
        ensure!(start <= due, "Start date must precede due date");
    }
    if let Some(parent) = link(metadata, "parent_id") {
        let parent = require_kind(db, project, parent, "todo")?;
        ensure!(
            Some(parent.id.as_str()) != id && link(&parent.metadata, "parent_id").is_none(),
            "Subtasks may only be one level deep"
        );
        if let Some(id) = id {
            let children: bool = db.query_row("SELECT EXISTS(SELECT 1 FROM entries WHERE project_id=?1 AND kind='todo' AND json_extract(metadata,'$.parent_id')=?2)",
                params![project, id], |r| r.get(0))?;
            ensure!(!children, "A parent todo cannot become a subtask");
        }
    }
    if let Some(predecessors) = metadata.get("blocked_by").filter(|value| !value.is_null()) {
        ensure!(
            predecessors
                .as_array()
                .is_some_and(|a| a.len() <= 20 && a.iter().all(Value::is_string)),
            "Specify at most 20 predecessor IDs"
        );
        let mut remaining: Vec<String> = ids(Some(predecessors)).map(str::to_owned).collect();
        let mut visited = std::collections::HashSet::new();
        while let Some(next) = remaining.pop() {
            ensure!(
                Some(next.as_str()) != id,
                "Todo predecessors cannot form a cycle"
            );
            if visited.insert(next.clone()) {
                let entry = require_kind(db, project, &next, "todo")?;
                remaining.extend(ids(entry.metadata.get("blocked_by")).map(str::to_owned));
            }
        }
    }
    Ok(())
}

pub(super) fn patch(
    db: &Connection,
    entry: Entry,
    status: Option<String>,
    metadata: Map<String, Value>,
) -> Result<Entry> {
    entries::write(
        db,
        SaveInput {
            id: Some(entry.id),
            project_id: entry.project_id,
            kind: entry.kind,
            title: entry.title,
            body: entry.body,
            status,
            metadata,
            details: Map::new(),
            revision: Some(entry.revision),
        },
    )
}

pub(super) fn next_position(
    db: &Connection,
    project: &str,
    status: &str,
    priority: &str,
) -> Result<i64> {
    Ok(db.query_row(
        "SELECT CAST(COALESCE(MAX(json_extract(metadata, '$.position')), 0) AS INTEGER) + 1 FROM entries
         WHERE project_id=?1 AND kind='todo' AND status=?2 AND COALESCE(json_extract(metadata,'$.priority'),'medium')=?3",
        params![project, status, priority], |r| r.get(0),
    )?)
}

pub(super) fn todo_fields(
    db: &Connection,
    project: &str,
    status: &str,
    previous: Option<&Entry>,
    changes: &Map<String, Value>,
    metadata: &mut Map<String, Value>,
) -> Result<()> {
    ensure!(TODO_STATUSES.contains(&status), "Invalid todo status");
    let priority = link(metadata, "priority").unwrap_or("medium");
    if !changes.contains_key("position")
        && previous.is_none_or(|entry| {
            entry.status != status
                || link(&entry.metadata, "priority").unwrap_or("medium") != priority
        })
    {
        metadata.insert(
            "position".into(),
            json!(next_position(db, project, status, priority)?),
        );
    }
    if status == "completed" {
        let resolution = link(metadata, "resolution").unwrap_or("done");
        ensure!(
            matches!(resolution, "done" | "dropped"),
            "Invalid todo resolution"
        );
        if resolution == "dropped" {
            let reason = link(metadata, "resolution_note").unwrap_or_default();
            ensure!(
                !reason.trim().is_empty() && reason.chars().count() <= 500,
                "A discard reason of 1–500 characters is required"
            );
        } else {
            metadata.insert("resolution".into(), json!("done"));
            metadata.remove("resolution_note");
            if previous.is_none_or(|entry| {
                entry.status != "completed"
                    || link(&entry.metadata, "resolution") == Some("dropped")
            }) && metadata
                .get("progress")
                .is_some_and(|value| !value.is_null())
            {
                metadata.insert("progress".into(), json!(100));
            }
        }
        if previous.is_none_or(|entry| entry.status != "completed") {
            let now: String =
                db.query_row("SELECT strftime('%Y-%m-%dT%H:%M:%fZ','now')", [], |r| {
                    r.get(0)
                })?;
            metadata.insert("completed_at".into(), json!(now));
        }
    } else {
        metadata.remove("resolution");
        metadata.remove("resolution_note");
        metadata.remove("completed_at");
    }
    if status != "pending_release" {
        metadata.remove("release_task_id");
        metadata.remove("release_session_id");
        metadata.remove("release_auto");
    } else if link(metadata, "branch").is_none()
        && let Some(entry) = previous
    {
        let branch: Option<String> = db.query_row(
            "SELECT branch FROM task_runs WHERE todo_id=?1 AND branch IS NOT NULL AND branch<>''
             ORDER BY started_at DESC,rowid DESC LIMIT 1",
            [&entry.id], |row| row.get(0),
        ).optional()?;
        if let Some(branch) = branch
            && branch.chars().count() <= 200
            && !branch.chars().any(|c| c.is_whitespace() || c.is_control())
        {
            metadata.insert("branch".into(), json!(branch));
        }
    }
    Ok(())
}

#[derive(Deserialize)]
pub(super) struct MoveTodo {
    #[serde(flatten)]
    resource: ResourceId,
    status: Option<String>,
    before_id: Option<String>,
    priority: Option<String>,
    branch: Option<String>,
    resolution: Option<String>,
    resolution_note: Option<String>,
}

pub(super) fn move_todo(db: &mut Connection, input: MoveTodo) -> Result<Value> {
    let tx = db.transaction_with_behavior(TransactionBehavior::Immediate)?;
    let entry = require_kind(&tx, &input.resource.project_id, &input.resource.id, "todo")?;
    check_revision(input.resource.revision, entry.revision)?;
    let status = input.status.as_deref().unwrap_or(&entry.status);
    let priority = input
        .priority
        .as_deref()
        .unwrap_or_else(|| link(&entry.metadata, "priority").unwrap_or("medium"));
    let mut lane: Vec<_> = todos(&tx, &entry.project_id)?
        .into_iter()
        .filter(|item| {
            item.id != entry.id
                && item.status == status
                && link(&item.metadata, "priority").unwrap_or("medium") == priority
        })
        .collect();
    let index = input
        .before_id
        .as_deref()
        .filter(|id| !id.is_empty())
        .map(|id| {
            lane.iter()
                .position(|item| item.id == id)
                .context("Drop target is outside the destination lane")
        })
        .transpose()?
        .unwrap_or(lane.len());
    lane.insert(index, entry.clone());
    let mut result = entry.clone();
    for (position, item) in lane.into_iter().enumerate() {
        let mut metadata = Map::from_iter([("position".into(), json!(position + 1))]);
        if item.id == entry.id {
            metadata.extend(Map::from_iter([("priority".into(), json!(priority))]));
            if status != entry.status || (input.status.is_some() && input.before_id.is_none()) {
                metadata.extend(Map::from_iter([
                    ("release_auto".into(), json!(false)),
                    ("release_task_id".into(), Value::Null),
                    ("release_session_id".into(), Value::Null),
                ]));
            }
            for (key, value) in [
                ("branch", input.branch.as_ref()),
                ("resolution", input.resolution.as_ref()),
                ("resolution_note", input.resolution_note.as_ref()),
            ] {
                if let Some(value) = value {
                    metadata.insert(key.into(), json!(value));
                }
            }
            result = patch(&tx, item, Some(status.to_owned()), metadata)?;
        } else {
            patch(&tx, item, None, metadata)?;
        }
    }
    let value = todo_view(&tx, &result, 14)?;
    tx.commit()?;
    Ok(value)
}

pub(super) fn get_todo(db: &Connection, input: ResourceId) -> Result<Value> {
    todo_view(
        db,
        &require_kind(db, &input.project_id, &input.id, "todo")?,
        14,
    )
}

pub(super) fn todo_view(db: &Connection, todo: &Entry, stale_days: i64) -> Result<Value> {
    let mut result = encode(todo)?;
    for (key, value) in &todo.metadata {
        if result.get(key).is_none() {
            result[key] = value.clone();
        }
    }
    let (total, open, blocking, subtask_count, subtasks_completed, idle_days, activity): (i64, i64, i64, i64, i64, i64, String) = db.query_row(
        "SELECT count(*), coalesce(sum(status IN ('open','in_progress','blocked','answered')),0),
         coalesce(sum(CASE WHEN status IN ('open','in_progress','blocked','answered') AND json_extract(metadata,'$.blocking')=1 THEN 1 ELSE 0 END),0),
         (SELECT count(*) FROM entries WHERE kind='todo' AND project_id=?1 AND json_extract(metadata,'$.parent_id')=?2),
         (SELECT count(*) FROM entries WHERE kind='todo' AND project_id=?1 AND status='completed' AND json_extract(metadata,'$.parent_id')=?2),
         CAST(julianday('now')-julianday(max(?3, coalesce(max(updated_at),''), coalesce(
             (SELECT max(coalesce(finished_at,heartbeat_at,started_at)) FROM task_runs WHERE todo_id=?2),''))) AS INTEGER),
         max(?3, coalesce(max(updated_at),''),coalesce((SELECT max(coalesce(finished_at,heartbeat_at,started_at)) FROM task_runs WHERE todo_id=?2),''))
         FROM entries WHERE project_id=?1 AND kind='issue' AND json_extract(metadata,'$.todo_id')=?2",
        params![todo.project_id, todo.id, result["updated_at"].as_str()],
        |r| Ok((r.get(0)?,r.get(1)?,r.get(2)?,r.get(3)?,r.get(4)?,r.get(5)?,r.get(6)?)),
    )?;
    result["issue_count"] = json!(total);
    result["open_issues"] = json!(open);
    result["blocking_issues"] = json!(blocking);
    result["subtask_count"] = json!(subtask_count);
    result["subtasks_completed"] = json!(subtasks_completed);
    result["idle_days"] = json!(idle_days);
    result["last_activity_at"] = json!(activity);
    result["session_id"] = json!(
        db.query_row(
            "SELECT session_id FROM todo_leases WHERE todo_id=?1 AND expires_at>unixepoch()",
            [&todo.id],
            |row| row.get::<_, String>(0),
        )
        .optional()?
    );
    result["stale"] = json!(
        idle_days >= stale_days
            && !matches!(todo.status.as_str(), "completed" | "idea")
            && result["session_id"].is_null()
    );
    let mut predecessors = Vec::new();
    for id in ids(todo.metadata.get("blocked_by")) {
        let Ok(item) = require_kind(db, &todo.project_id, id, "todo") else {
            continue;
        };
        predecessors.push(json!({"id": item.id, "title": item.title, "status": item.status}));
    }
    result["open_blocker_count"] = json!(
        predecessors
            .iter()
            .filter(|item| item["status"] != "completed")
            .count()
    );
    result["predecessors"] = json!(predecessors);
    if let Some(parent) = link(&todo.metadata, "parent_id")
        && let Ok(parent) = require_kind(db, &todo.project_id, parent, "todo")
    {
        result["parent_title"] = json!(parent.title);
    }
    Ok(result)
}

#[derive(Deserialize)]
pub(super) struct TodoList {
    project_id: String,
    status: Option<String>,
    resolution: Option<String>,
    priority: Option<String>,
    category: Option<String>,
    query: Option<String>,
    older_than_days: Option<i64>,
    limit: Option<usize>,
}

pub(super) fn list_todos(db: &Connection, input: TodoList, stale: bool) -> Result<Value> {
    require_project(db, &input.project_id)?;
    if let Some(resolution) = input.resolution.as_deref() {
        ensure!(
            matches!(resolution, "done" | "dropped"),
            "Invalid todo resolution"
        );
    }
    let query = input.query.unwrap_or_default().to_lowercase();
    let mut result = Vec::new();
    for todo in todos(db, &input.project_id)? {
        let category = link(&todo.metadata, "category").unwrap_or_default();
        let priority = link(&todo.metadata, "priority").unwrap_or("medium");
        if input
            .status
            .as_ref()
            .is_some_and(|status| match status.as_str() {
                "all" => false,
                "active" => todo.status == "completed",
                _ => *status != todo.status,
            })
            || input.resolution.as_deref().is_some_and(|resolution| {
                todo.status != "completed"
                    || link(&todo.metadata, "resolution").unwrap_or("done") != resolution
            })
            || input
                .priority
                .as_ref()
                .is_some_and(|value| value != priority)
            || input
                .category
                .as_ref()
                .is_some_and(|value| value != category)
            || !query.split_whitespace().all(|word| {
                let reason = link(&todo.metadata, "resolution_note").unwrap_or_default();
                format!("{} {} {category} {reason}", todo.title, todo.body)
                    .to_lowercase()
                    .contains(word)
            })
        {
            continue;
        }
        let view = todo_view(db, &todo, input.older_than_days.unwrap_or(14).clamp(1, 365))?;
        if !stale || view["stale"] == true {
            result.push(view);
        }
    }
    if stale {
        result.sort_by(|a, b| {
            a["last_activity_at"]
                .as_str()
                .cmp(&b["last_activity_at"].as_str())
        });
        let total = result.len();
        result.truncate(input.limit.unwrap_or(50).clamp(1, 200));
        return Ok(json!({"todos": result, "total": total}));
    }
    if input.status.as_deref() == Some("completed") || input.resolution.is_some() {
        let completed_at = |item: &Value| {
            item["completed_at"]
                .as_str()
                .or(item["updated_at"].as_str())
                .unwrap_or_default()
                .to_owned()
        };
        result.sort_by_cached_key(|item| std::cmp::Reverse(completed_at(item)));
    }
    result.truncate(input.limit.unwrap_or(500).clamp(1, 1000));
    Ok(json!(result))
}

pub(super) fn suggest(db: &Connection, task: &Entry, linked: Option<&str>) -> Result<Value> {
    let objective = task
        .metadata
        .get("objective")
        .and_then(Value::as_str)
        .unwrap_or(&task.body);
    let query = format!("{} {objective}", task.title).to_lowercase();
    let mut candidates = Vec::new();
    let mut current = Value::Null;
    for todo in todos(db, &task.project_id)? {
        if Some(todo.id.as_str()) == linked {
            current = todo_view(db, &todo, 14)?;
        } else if todo.status != "completed" {
            let text = format!("{} {}", todo.title, todo.body).to_lowercase();
            let score = query
                .split(|c: char| !c.is_alphanumeric())
                .filter(|word| word.chars().count() >= 2 && text.contains(word))
                .count();
            if score > 0 {
                let view = todo_view(db, &todo, 14)?;
                if view["session_id"].is_null() {
                    candidates.push((score, view));
                }
            }
        }
    }
    candidates.sort_by_key(|(score, _)| std::cmp::Reverse(*score));
    let stale = list_todos(
        db,
        TodoList {
            project_id: task.project_id.clone(),
            status: None,
            resolution: None,
            priority: None,
            category: None,
            query: None,
            older_than_days: None,
            limit: Some(5),
        },
        true,
    )?;
    Ok(
        json!({"linked": current, "candidates": candidates.into_iter().take(5).map(|(_,item)|item).collect::<Vec<_>>(), "stale": stale}),
    )
}

fn read_area(db: &Connection, project: &str, id: &str) -> Result<Value> {
    db.query_row("SELECT name,description,assignee_label,
        (SELECT count(*) FROM entries WHERE project_id=?1 AND kind='issue' AND json_extract(metadata,'$.area_id')=?2
         AND status IN ('open','in_progress','blocked','answered'))
        FROM work_areas WHERE project_id=?1 AND id=?2",
        params![project,id], |r| Ok(json!({"id": id, "name": r.get::<_,String>(0)?, "description": r.get::<_,String>(1)?,
            "assignee_label": r.get::<_,String>(2)?, "open_issues":r.get::<_,i64>(3)?})))
        .optional()?.context("Work area not found")
}

#[derive(Deserialize)]
pub(super) struct AreaInput {
    project_id: String,
    #[serde(alias = "area_id")]
    id: Option<String>,
    name: String,
    #[serde(default)]
    description: String,
    #[serde(default)]
    assignee_label: String,
}

pub(super) fn set_area(db: &Connection, input: AreaInput) -> Result<Value> {
    require_project(db, &input.project_id)?;
    let name = nonempty(&input.name, "Work area name")?;
    let id = match input.id {
        Some(id) => {
            read_area(db, &input.project_id, &id)?;
            id
        }
        None => uuid::Uuid::new_v4().to_string(),
    };
    db.execute("INSERT INTO work_areas(id,project_id,name,name_key,description,assignee_label) VALUES (?1,?2,?3,?4,?5,?6)
        ON CONFLICT(id) DO UPDATE SET name=excluded.name, name_key=excluded.name_key, description=excluded.description, assignee_label=excluded.assignee_label",
        params![id,input.project_id,name,name.to_lowercase(),input.description,input.assignee_label])?;
    read_area(db, &input.project_id, &id)
}

#[derive(Deserialize)]
pub(super) struct ProjectInput {
    pub(super) project_id: String,
}

pub(super) fn list_areas(db: &Connection, input: ProjectInput) -> Result<Value> {
    require_project(db, &input.project_id)?;
    let mut stmt = db.prepare("SELECT id FROM work_areas WHERE project_id=?1 ORDER BY name_key")?;
    let areas = stmt
        .query_map([&input.project_id], |r| r.get::<_, String>(0))?
        .map(|id| read_area(db, &input.project_id, &id?))
        .collect::<Result<Vec<_>>>()?;
    encode(areas)
}

#[derive(Deserialize)]
pub(super) struct AreaDelete {
    project_id: String,
    #[serde(alias = "area_id")]
    id: String,
    move_to_area_id: Option<String>,
}

pub(super) fn delete_area(db: &mut Connection, input: AreaDelete) -> Result<Value> {
    let tx = db.transaction_with_behavior(TransactionBehavior::Immediate)?;
    read_area(&tx, &input.project_id, &input.id)?;
    if let Some(target) = &input.move_to_area_id {
        ensure!(target != &input.id, "Choose a different work area");
        read_area(&tx, &input.project_id, target)?;
    }
    for issue in linked_issues(&tx, &input.project_id, "$.area_id", &input.id)? {
        patch(
            &tx,
            issue,
            None,
            Map::from_iter([("area_id".into(), json!(input.move_to_area_id))]),
        )?;
    }
    tx.execute(
        "DELETE FROM work_areas WHERE project_id=?1 AND id=?2",
        params![input.project_id, input.id],
    )?;
    tx.commit()?;
    Ok(json!({"deleted": true}))
}

fn linked_issues(db: &Connection, project: &str, key: &str, id: &str) -> Result<Vec<Entry>> {
    let mut stmt = db.prepare(&format!(
        "{} WHERE project_id=?1 AND kind='issue' AND json_extract(metadata,?2)=?3",
        entries::SELECT_ENTRY
    ))?;
    Ok(stmt
        .query_map(params![project, key, id], entries::entry)?
        .collect::<rusqlite::Result<_>>()?)
}

pub(super) fn clear_release_owner(db: &Connection, todo: Entry, owner: Option<&str>) -> Result<()> {
    let current = link(&todo.metadata, "release_task_id");
    if current.is_some() && owner.is_none_or(|id| current == Some(id)) {
        patch(
            db,
            todo,
            None,
            Map::from_iter([
                ("release_task_id".into(), Value::Null),
                ("release_session_id".into(), Value::Null),
                ("release_auto".into(), json!(false)),
            ]),
        )?;
    }
    Ok(())
}

pub(super) fn unlink_deleted(db: &Connection, item: &Entry) -> Result<()> {
    if item.kind == "todo" {
        for todo in todos(db, &item.project_id)?
            .into_iter()
            .filter(|todo| todo.id != item.id)
        {
            let mut updates = Map::new();
            if link(&todo.metadata, "parent_id") == Some(&item.id) {
                updates.insert("parent_id".into(), Value::Null);
            }
            let blocked_by: Vec<_> = ids(todo.metadata.get("blocked_by")).collect();
            if blocked_by.contains(&item.id.as_str()) {
                updates.insert(
                    "blocked_by".into(),
                    json!(
                        blocked_by
                            .into_iter()
                            .filter(|id| *id != item.id)
                            .collect::<Vec<_>>()
                    ),
                );
            }
            if !updates.is_empty() {
                patch(db, todo, None, updates)?;
            }
        }
    }
    if item.kind == "task" {
        let todo_id: Option<String> = db
            .query_row(
                "SELECT todo_id FROM task_runs WHERE id=?1",
                [&item.id],
                |row| row.get(0),
            )
            .optional()?
            .flatten();
        if let Some(id) = todo_id {
            clear_release_owner(
                db,
                entries::read(db, &item.project_id, &id)?,
                Some(&item.id),
            )?;
        }
    }
    if matches!(item.kind.as_str(), "task" | "todo") {
        let key = format!("{}_id", item.kind);
        for issue in linked_issues(db, &item.project_id, &format!("$.{key}"), &item.id)? {
            patch(
                db,
                issue,
                None,
                Map::from_iter([(key.clone(), Value::Null)]),
            )?;
        }
    }
    Ok(())
}

pub(super) fn issue_view(issue: Entry) -> Result<Value> {
    ensure!(issue.kind == "issue", "Expected an issue or question");
    let mut value = encode(&issue)?;
    for (key, detail) in issue.metadata {
        if value.get(&key).is_none() {
            value[key] = detail;
        }
    }
    Ok(value)
}

#[derive(Deserialize)]
pub(super) struct IssueList {
    project_id: String,
    status: Option<String>,
    #[serde(alias = "kind")]
    issue_kind: Option<String>,
    area_id: Option<String>,
    todo_id: Option<String>,
    task_id: Option<String>,
    document_id: Option<String>,
    tag: Option<String>,
    assignee_label: Option<String>,
    query: Option<String>,
    limit: Option<usize>,
}

pub(super) fn list_issues(db: &Connection, input: IssueList) -> Result<Value> {
    require_project(db, &input.project_id)?;
    let query = input.query.unwrap_or_default().to_lowercase();
    let mut stmt = db.prepare(&format!(
        "{} WHERE project_id=?1 AND kind='issue' ORDER BY updated_at DESC,id",
        entries::SELECT_ENTRY
    ))?;
    let entries = stmt.query_map([&input.project_id], entries::entry)?;
    let mut result = Vec::new();
    for issue in entries {
        let issue = issue?;
        let visible = match input.status.as_deref() {
            Some("all") => true,
            None | Some("active") => matches!(
                issue.status.as_str(),
                "open" | "answered" | "in_progress" | "blocked"
            ),
            Some(status) => status == issue.status,
        };
        if !visible
            || input
                .issue_kind
                .as_deref()
                .is_some_and(|kind| link(&issue.metadata, "issue_kind").unwrap_or("issue") != kind)
            || [
                ("area_id", &input.area_id),
                ("todo_id", &input.todo_id),
                ("task_id", &input.task_id),
                ("document_id", &input.document_id),
                ("assignee_label", &input.assignee_label),
            ]
            .into_iter()
            .any(|(key, value)| {
                value
                    .as_deref()
                    .is_some_and(|value| link(&issue.metadata, key) != Some(value))
            })
            || input.tag.as_deref().is_some_and(|tag| {
                let tag = tag.trim().to_lowercase();
                !ids(issue.metadata.get("tags")).any(|value| value.to_lowercase() == tag)
            })
            || !query.split_whitespace().all(|word| {
                format!(
                    "{} {} {}",
                    issue.title,
                    issue.body,
                    json!(issue.metadata.get("tags"))
                )
                .to_lowercase()
                .contains(word)
            })
        {
            continue;
        }
        result.push(issue_view(issue)?);
        if result.len() >= input.limit.unwrap_or(200).clamp(1, 1000) {
            break;
        }
    }
    encode(result)
}

pub(super) fn get_issue(db: &Connection, input: ResourceId) -> Result<Value> {
    issue_view(require_kind(db, &input.project_id, &input.id, "issue")?)
}

#[derive(Deserialize)]
pub(super) struct IssueMessage {
    #[serde(flatten)]
    resource: ResourceId,
    #[serde(alias = "answer")]
    body: String,
    assignee_label: Option<String>,
    message_id: Option<String>,
}

pub(super) fn issue_message(
    db: &mut Connection,
    input: IssueMessage,
    action: &str,
) -> Result<Value> {
    let tx = db.transaction_with_behavior(TransactionBehavior::Immediate)?;
    let issue = require_kind(&tx, &input.resource.project_id, &input.resource.id, "issue")?;
    check_revision(input.resource.revision, issue.revision)?;
    let mut updates = Map::new();
    let mut comments = issue
        .metadata
        .get("comments")
        .and_then(Value::as_array)
        .cloned()
        .unwrap_or_default();
    let now: String = tx.query_row("SELECT strftime('%Y-%m-%dT%H:%M:%fZ','now')", [], |r| {
        r.get(0)
    })?;
    let body = nonempty(&input.body, "Message")?;
    let mut status = None;
    let mut created_comment_id = None;
    if action == "edit" {
        let id = input
            .message_id
            .as_deref()
            .context("Message ID is required")?;
        let mut answer = issue.metadata.get("answer").cloned().unwrap_or_default();
        let is_answer = answer["id"].as_str() == Some(id);
        let message = if is_answer {
            &mut answer
        } else {
            comments
                .iter_mut()
                .find(|comment| comment["id"].as_str() == Some(id))
                .context("Message not found")?
        };
        if message["body"].as_str() != Some(body) {
            let mut history = message["history"].as_array().cloned().unwrap_or_default();
            history.push(json!({"body": message["body"], "replaced_at": now}));
            message["history"] = json!(history);
            message["body"] = json!(body);
            message["edited_at"] = json!(now);
        }
        if is_answer {
            updates.insert("answer".into(), answer);
        }
    } else {
        let id = uuid::Uuid::new_v4().to_string();
        let message = json!({"id": id, "kind": action, "body": body, "author_label": input.assignee_label, "created_at": now});
        if action == "answer" {
            ensure!(
                issue.status != "closed"
                    && (issue.status != "resolved"
                        || link(&issue.metadata, "issue_kind") == Some("question")),
                "Reopen the issue before answering"
            );
            if let Some(previous) = issue.metadata.get("answer").filter(|a| a.is_object()) {
                comments.push(previous.clone());
            }
            updates.insert("answer".into(), message);
            if issue.status != "resolved" {
                status = Some("answered".into());
            }
        } else {
            comments.push(message);
            created_comment_id = Some(id);
        }
    }
    updates.insert("comments".into(), json!(comments));
    let mut result = issue_view(patch(&tx, issue, status, updates)?)?;
    if let Some(id) = created_comment_id {
        result["created_comment_id"] = json!(id);
    }
    tx.commit()?;
    Ok(result)
}

pub(super) fn publish_issue(db: &mut Connection, input: ResourceId) -> Result<Value> {
    let tx = db.transaction_with_behavior(TransactionBehavior::Immediate)?;
    let issue = require_kind(&tx, &input.project_id, &input.id, "issue")?;
    check_revision(input.revision, issue.revision)?;
    ensure!(
        issue.status == "resolved",
        "Resolve the question before publishing"
    );
    let id = write_issue_document(&tx, &issue)?;
    let result = issue_view(patch(
        &tx,
        issue,
        None,
        Map::from_iter([("knowledge_document_id".into(), json!(id))]),
    )?)?;
    tx.commit()?;
    Ok(result)
}

pub(super) fn write_issue_document(db: &Connection, issue: &Entry) -> Result<String> {
    let answer = issue
        .metadata
        .get("answer")
        .and_then(|a| a["body"].as_str())
        .context("An answer is required")?;
    let title = format!("Q&A · {}", issue.title);
    let body = format!(
        "## Question / 질문\n\n{}\n\n## Answer / 답변\n\n{answer}",
        issue.body
    );
    let id = link(&issue.metadata, "knowledge_document_id").filter(|id| {
        documents::read(db, &issue.project_id, id).is_ok_and(|doc| {
            doc.deleted_at.is_none()
                && doc.metadata.get("issue_id").and_then(Value::as_str) == Some(issue.id.as_str())
        })
    });
    let metadata = id
        .map(|id| documents::read(db, &issue.project_id, id))
        .transpose()?
        .map(|doc| doc.metadata)
        .unwrap_or_else(|| Map::from_iter([("issue_id".into(), json!(issue.id))]));
    let mut tags = vec!["Q&A".to_owned()];
    tags.extend(ids(issue.metadata.get("tags")).map(str::to_owned));
    let doc = documents::write(
        db,
        decode(
            json!({"project_id":issue.project_id,"id":id,"kind":"reference","status":"active",
        "title":title,"body":body,"tags":tags,"metadata":metadata}),
        )?,
    )?;
    Ok(doc.id)
}

#[derive(Deserialize)]
pub(super) struct IssueLink {
    #[serde(flatten)]
    resource: ResourceId,
    todo_id: String,
}

pub(super) fn link_issue(db: &mut Connection, input: IssueLink) -> Result<Value> {
    let tx = db.transaction_with_behavior(TransactionBehavior::Immediate)?;
    let issue = require_kind(&tx, &input.resource.project_id, &input.resource.id, "issue")?;
    check_revision(input.resource.revision, issue.revision)?;
    let result = issue_view(patch(
        &tx,
        issue,
        None,
        Map::from_iter([("todo_id".into(), json!(input.todo_id))]),
    )?)?;
    tx.commit()?;
    Ok(result)
}

pub(super) fn save_todo(db: &mut Connection, mut args: Value) -> Result<Value> {
    let tx = db.transaction_with_behavior(TransactionBehavior::Immediate)?;
    let project = args["project_id"]
        .as_str()
        .context("Project ID is required")?
        .to_owned();
    let id = args["id"]
        .as_str()
        .or_else(|| args["todo_id"].as_str())
        .filter(|id| !id.is_empty())
        .map(str::to_owned);
    let existing = id
        .as_deref()
        .map(|id| require_kind(&tx, &project, id, "todo"))
        .transpose()?;
    let object = args.as_object_mut().context("Expected object arguments")?;
    object.remove("todo_id");
    object.insert("id".into(), json!(id));
    object.insert("kind".into(), json!("todo"));
    if let Some(entry) = &existing {
        object.entry("title").or_insert_with(|| json!(entry.title));
        object.entry("body").or_insert_with(|| json!(entry.body));
    } else {
        object.entry("body").or_insert_with(|| json!(""));
    }
    let mut input: SaveInput = decode(args)?;
    if input.status.is_some() {
        input.metadata.insert("release_auto".into(), json!(false));
        input.metadata.insert("release_task_id".into(), Value::Null);
        input
            .metadata
            .insert("release_session_id".into(), Value::Null);
    }
    let saved = entries::write(&tx, input)?;
    let value = todo_view(&tx, &saved, 14)?;
    tx.commit()?;
    Ok(value)
}
