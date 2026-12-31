use super::*;
use serde::Deserialize;

#[derive(Deserialize)]
pub(super) struct Scope {
    query: Option<String>,
    project_id: Option<String>,
}

#[derive(Deserialize)]
pub(super) struct Chat {
    project_id: Option<String>,
    id: String,
    provider: String,
}

#[derive(Deserialize, Serialize)]
struct Excerpt {
    title: String,
    text: String,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    file: bool,
}

#[derive(Deserialize)]
pub(super) struct Turn {
    #[serde(flatten)]
    chat: Chat,
    asked_at: Option<String>,
    answered_at: Option<String>,
    request: String,
    question: String,
    excerpts: Vec<Excerpt>,
    answer: String,
    follow_up: Option<String>,
    interruption: Option<String>,
    #[serde(default)]
    activities: Vec<Value>,
}

#[derive(Deserialize)]
pub(super) struct Pin {
    #[serde(flatten)]
    chat: Chat,
    pinned: bool,
}

pub(super) fn pin(db: &Connection, pin: Pin) -> Result<Value> {
    let chat = pin.chat;
    let changed = db.execute(
        "UPDATE ai_chats SET pinned=?4 WHERE id=?1 AND project_id IS ?2 AND provider=?3",
        params![chat.id, chat.project_id, chat.provider, pin.pinned],
    )?;
    ensure!(changed == 1, "대화를 찾을 수 없습니다");
    Ok(Value::Null)
}

pub(super) fn list(db: &Connection, scope: Scope) -> Result<Value> {
    let mut stmt = db.prepare(
        "SELECT id, project_id, provider, title, updated_at, pinned FROM ai_chats
         WHERE project_id IS ?1 AND (?2='' OR instr(lower(title),lower(?2)) OR EXISTS (
           SELECT 1 FROM ai_turns WHERE chat_id=ai_chats.id AND
           (instr(lower(question),lower(?2)) OR instr(lower(answer),lower(?2)))))
         ORDER BY pinned DESC, updated_at DESC, (SELECT max(seq) FROM ai_turns WHERE chat_id=ai_chats.id) DESC",
    )?;
    let rows = stmt.query_map(
        params![scope.project_id, scope.query.unwrap_or_default().trim()],
        |row| {
            Ok(json!({
                "id":row.get::<_, String>(0)?, "project_id":row.get::<_, Option<String>>(1)?,
                "provider":row.get::<_, String>(2)?, "title":row.get::<_, String>(3)?,
                "updated_at":row.get::<_, String>(4)?, "pinned":row.get::<_, bool>(5)?
            }))
        },
    )?;
    Ok(Value::Array(rows.collect::<rusqlite::Result<_>>()?))
}

// Keep private messages out of project indexes, embeddings and MCP search.
pub(super) fn search(db: &Connection, args: &Value) -> Result<Value> {
    let matcher = retrieval::search_pattern(args)?;
    let projects = args["project_ids"]
        .as_array()
        .context("프로젝트 범위 누락")?;
    ensure!(projects.iter().all(Value::is_string), "잘못된 검색 범위");
    let mut stmt = db.prepare(
        "SELECT c.id, c.project_id, c.provider, c.title, c.updated_at, t.seq, t.question, t.answer
         FROM ai_turns t JOIN ai_chats c ON c.id=t.chat_id
         WHERE (c.project_id IS NULL AND ?1) OR c.project_id IN (SELECT value FROM json_each(?2))
         ORDER BY t.seq DESC",
    )?;
    let mut rows = stmt.query(params![
        args["include_general"] == true,
        args["project_ids"].to_string()
    ])?;
    let mut position = db.prepare("SELECT count(*) FROM ai_turns WHERE chat_id=?1 AND seq<?2")?;
    let limit = args["limit"].as_u64().unwrap_or(100).clamp(1, 100) as usize;
    let mut skip = args["offset"].as_u64().unwrap_or(0);
    let mut hits = Vec::new();
    while let Some(row) = rows.next()? {
        let id: String = row.get(0)?;
        let seq: i64 = row.get(5)?;
        for (column, field) in [(6, "question"), (7, "answer"), (3, "title")] {
            let text = row.get_ref(column)?.as_str()?;
            let Some(found) = matcher.find(text) else {
                continue;
            };
            let index: i64 = position.query_row(params![id, seq], |row| row.get(0))?;
            // A title is derived from the first question, so return it only once.
            if field == "title" && index != 0 {
                break;
            }
            if skip > 0 {
                skip -= 1;
                break;
            }
            let start = text[..found.start()]
                .char_indices()
                .rev()
                .nth(31)
                .map_or(0, |(i, _)| i);
            let snippet: String = text[start..].chars().take(180).collect();
            hits.push(json!({
                "id":id, "project_id":row.get::<_,Option<String>>(1)?,
                "provider":row.get::<_,String>(2)?, "title":row.get::<_,String>(3)?,
                "updated_at":row.get::<_,String>(4)?, "turn":index, "field":field, "snippet":snippet
            }));
            break;
        }
        if hits.len() == limit {
            break;
        }
    }
    Ok(Value::Array(hits))
}

pub(super) fn get(db: &Connection, chat: Chat) -> Result<Value> {
    let mut stmt = db.prepare(
        "SELECT question, excerpts, answer, activities, follow_up, interruption, asked_at, answered_at FROM ai_turns JOIN ai_chats ON id = chat_id
         WHERE id = ?1 AND project_id IS ?2 AND provider = ?3 ORDER BY seq",
    )?;
    let rows = stmt.query_map(params![chat.id, chat.project_id, chat.provider], |row| {
        Ok(json!({
            "question":row.get::<_, String>(0)?, "excerpts":read_json::<Vec<Excerpt>>(row, 1)?,
            "answer":row.get::<_, String>(2)?, "activities":read_json::<Vec<Value>>(row, 3)?,
            "follow_up":row.get::<_, Option<String>>(4)?, "interruption":row.get::<_, Option<String>>(5)?,
            "asked_at":row.get::<_,Option<String>>(6)?, "answered_at":row.get::<_,Option<String>>(7)?
        }))
    })?;
    let turns = rows.collect::<rusqlite::Result<Vec<_>>>()?;
    ensure!(!turns.is_empty(), "대화를 찾을 수 없습니다");
    Ok(Value::Array(turns))
}

pub(super) fn append(db: &mut Connection, turn: Turn) -> Result<Value> {
    let chat = turn.chat;
    let question = nonempty(&turn.question, "질문")?;
    nonempty(&turn.answer, "답변")?;
    ensure!(
        matches!(
            chat.provider.as_str(),
            "codex" | "claude" | "gemini" | "agy"
        ) && uuid::Uuid::parse_str(&chat.id).is_ok()
            && uuid::Uuid::parse_str(&turn.request).is_ok()
            && question.len() <= 40_000
            && turn.answer.len() <= 2 * 1024 * 1024
            && turn.activities.len() <= 128
            && turn
                .activities
                .iter()
                .all(|item| item.is_object() && item.to_string().len() <= 4096)
            && (chat.project_id.is_some() || turn.excerpts.iter().all(|e| e.file))
            && turn.excerpts.iter().all(|e| !e.title.trim().is_empty()),
        "대화 형식이 올바르지 않습니다"
    );
    let tx = db.transaction_with_behavior(TransactionBehavior::Immediate)?;
    let title: String = question
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
        .chars()
        .take(64)
        .collect();
    let summary = tx
        .query_row(
            "INSERT INTO ai_chats(id, project_id, provider, title, updated_at)
         VALUES (?1, ?2, ?3, ?4, strftime('%Y-%m-%dT%H:%M:%fZ', 'now'))
         ON CONFLICT(id) DO UPDATE SET updated_at = excluded.updated_at
         WHERE ai_chats.project_id IS excluded.project_id AND ai_chats.provider = excluded.provider
         RETURNING title, updated_at, pinned",
            params![chat.id, chat.project_id, chat.provider, title],
            |row| {
                Ok(
                    json!({"id":chat.id, "project_id":chat.project_id, "provider":chat.provider,
            "title":row.get::<_, String>(0)?, "updated_at":row.get::<_, String>(1)?, "pinned":row.get::<_,bool>(2)?}),
                )
            },
        )
        .optional()?
        .context("대화의 프로젝트 또는 AI가 다릅니다")?;
    // IPC 응답이 유실되어 같은 저장 요청을 다시 보내도 한 번만 기록한다.
    let excerpts = serde_json::to_string(&turn.excerpts)?;
    // Retrying a saved turn must not undo a later manual unlink.
    let replay: bool = tx.query_row(
        "SELECT EXISTS(SELECT 1 FROM ai_turns WHERE request=?1)",
        [&turn.request],
        |row| row.get(0),
    )?;
    let changed = tx.execute(
        "INSERT INTO ai_turns(chat_id, request, question, excerpts, answer, activities, follow_up, interruption, asked_at, answered_at)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, coalesce(?10, strftime('%Y-%m-%dT%H:%M:%fZ','now')))
         ON CONFLICT(request) DO UPDATE SET request = excluded.request
         WHERE chat_id = excluded.chat_id AND question = excluded.question
           AND excerpts = excluded.excerpts AND answer = excluded.answer AND activities = excluded.activities
           AND follow_up IS excluded.follow_up AND interruption IS excluded.interruption",
        params![chat.id, turn.request, question, excerpts, turn.answer, serde_json::to_string(&turn.activities)?,turn.follow_up,turn.interruption,turn.asked_at,turn.answered_at],
    )?;
    ensure!(changed == 1, "이미 사용한 요청입니다");
    if !replay && let Some(project) = &chat.project_id {
        for step in &turn.activities {
            if step["status"] == "done"
                && matches!(
                    step["tool"].as_str(),
                    Some("create_todo" | "update_todo" | "move_todo")
                )
                && let Some(todo) = step["todo_id"].as_str()
            {
                // A to-do may have been deleted before the answer was saved.
                link(&tx, project, todo, &chat.id, Some(&turn.request))?;
            }
        }
    }
    tx.commit()?;
    Ok(summary)
}

fn link(
    db: &Connection,
    project: &str,
    todo: &str,
    chat: &str,
    request: Option<&str>,
) -> Result<usize> {
    Ok(db.execute(
        "INSERT INTO todo_chats(todo_id, chat_id, turn_seq)
         SELECT e.id, c.id, t.seq FROM entries e JOIN ai_chats c ON c.project_id=e.project_id
         JOIN ai_turns t ON t.chat_id=c.id
         WHERE e.project_id=?1 AND e.kind='todo' AND e.id=?2 AND c.id=?3
           AND (?4 IS NULL OR t.request=?4) ORDER BY t.seq DESC LIMIT 1
         ON CONFLICT(todo_id, chat_id) DO UPDATE SET turn_seq=max(turn_seq, excluded.turn_seq)",
        params![project, todo, chat, request],
    )?)
}

#[derive(Deserialize)]
pub(super) struct TodoChat {
    project_id: String,
    todo_id: String,
    chat_id: String,
    linked: bool,
}

pub(super) fn set_todo_chat(db: &Connection, args: TodoChat) -> Result<Value> {
    let changed = if args.linked {
        link(db, &args.project_id, &args.todo_id, &args.chat_id, None)?
    } else {
        db.execute(
            "DELETE FROM todo_chats WHERE todo_id=?2 AND chat_id=?3
             AND EXISTS(SELECT 1 FROM entries WHERE id=?2 AND kind='todo' AND project_id=?1)
             AND EXISTS(SELECT 1 FROM ai_chats WHERE id=?3 AND project_id=?1)",
            params![args.project_id, args.todo_id, args.chat_id],
        )?
    };
    ensure!(
        changed == 1,
        "프로젝트의 할 일 또는 채팅을 찾을 수 없습니다"
    );
    Ok(Value::Null)
}

pub(super) fn todo_chats(db: &Connection, scope: ProjectId) -> Result<Value> {
    let mut stmt = db.prepare(
        "SELECT l.todo_id, c.id, c.title, c.provider,
            (SELECT count(*) FROM ai_turns WHERE chat_id=c.id AND seq<l.turn_seq)
         FROM ai_chats c JOIN todo_chats l ON l.chat_id=c.id
         JOIN entries e ON e.id=l.todo_id AND e.project_id=c.project_id
         WHERE c.project_id=?1 AND e.kind='todo' ORDER BY l.turn_seq DESC",
    )?;
    let rows = stmt.query_map([&scope.project_id], |row| {
        Ok(
            json!({"todo_id": row.get::<_, String>(0)?, "id": row.get::<_, String>(1)?,
            "title": row.get::<_, String>(2)?, "provider": row.get::<_, String>(3)?,
            "turn": row.get::<_, i64>(4)?, "project_id":scope.project_id}),
        )
    })?;
    Ok(Value::Array(rows.collect::<rusqlite::Result<_>>()?))
}

pub(super) fn delete(db: &Connection, chat: Chat) -> Result<Value> {
    let removed = db.execute(
        "DELETE FROM ai_chats WHERE id = ?1 AND project_id IS ?2 AND provider = ?3",
        params![chat.id, chat.project_id, chat.provider],
    )?;
    ensure!(removed == 1, "대화를 찾을 수 없습니다");
    Ok(Value::Null)
}

/// Build live project context separately from persisted conversation data.
pub(super) fn context(db: &Connection, dir: &Path, args: Value) -> Result<Value> {
    let id = args["project_id"].as_str().context("프로젝트 누락")?;
    let project = projects::get(db, id)?;
    let text = portable::PortableText::new(db, dir, id)?;
    let clip = |s: &str, n: usize| text.clean(s).chars().take(n).collect::<String>();
    let question = args["question"].as_str().unwrap_or_default();
    let mut docs = documents::related_for_task(db, id, question, 4)?;
    if docs.is_empty() {
        docs = documents::query(
            db,
            decode(json!({"project_id":id,"status":"active","limit":3}))?,
        )?;
    }
    let documents=docs.iter().map(|doc|json!({"title":clip(&doc.title,140),"kind":doc.kind,"excerpt":clip(&doc.body,900)})).collect::<Vec<_>>();
    let outline = args["outline"]
        .as_array()
        .map(Vec::as_slice)
        .unwrap_or_default();
    let safe_path = |row: &Value| {
        row["path"]
            .as_str()
            .filter(|s| {
                let file = s.rsplit('/').next().unwrap_or("").to_ascii_lowercase();
                !file.starts_with('.')
                    && !["secret", "credential", ".pem", ".key", ".env"]
                        .iter()
                        .any(|marker| file.contains(marker))
            })
            .map(|s| clip(s, 160))
    };
    let files: Vec<_> = outline.iter().filter_map(safe_path).take(60).collect();
    let mut snippets = vec![];
    let mut seen = std::collections::BTreeSet::new();
    for row in args["matches"]
        .as_array()
        .into_iter()
        .flatten()
        .chain(outline)
    {
        let Some(path) = safe_path(row) else { continue };
        let Some(body) = row["body"].as_str().filter(|s| !s.trim().is_empty()) else {
            continue;
        };
        if seen.insert(path.clone()) {
            snippets.push(json!({"path":path,"line":row["line"],"excerpt":clip(body,1200)}));
        }
        if snippets.len() == 5 {
            break;
        }
    }
    Ok(
        json!({"name":clip(project["name"].as_str().unwrap_or_default(),200),
        "description":clip(project["description"].as_str().unwrap_or_default(),700),
        "document_count":project["document_count"],"documents":documents,"indexed_files":files,"snippets":snippets}),
    )
}

/// 도구 결과의 모든 문자열에서 인증 정보와 로컬 경로를 가린다.
pub(super) fn clean(db: &Connection, dir: &Path, mut args: Value) -> Result<Value> {
    fn walk(text: &portable::PortableText, value: &mut Value) {
        match value {
            Value::String(s) => *s = text.clean(s),
            Value::Array(items) => items.iter_mut().for_each(|item| walk(text, item)),
            Value::Object(map) => map.values_mut().for_each(|item| walk(text, item)),
            _ => {}
        }
    }
    let project = args["project_id"].as_str().context("프로젝트 누락")?;
    let text = portable::PortableText::new(db, dir, project)?;
    let mut value = args["value"].take();
    walk(&text, &mut value);
    Ok(value)
}

// Use the same redaction as the project snapshot before any text reaches a provider.
pub(super) fn tool_output(db: &Connection, dir: &Path, args: Value) -> Result<Value> {
    let project = args["project_id"].as_str().context("프로젝트 누락")?;
    let clean = portable::PortableText::new(db, dir, project)?;
    let clip = |s: &Value, max| {
        clean
            .clean(s.as_str().unwrap_or_default())
            .chars()
            .take(max)
            .collect::<String>()
    };
    let tool = args["tool"].as_str().context("도구 누락")?;
    let mut output = Vec::new();
    let mut budget = if tool == "get_skill" {
        usize::MAX
    } else {
        48_000
    };
    for entry in args["items"].as_array().context("도구 응답 오류")? {
        let title = clip(&entry["title"], 100);
        let row = match tool {
            "search_knowledge" => {
                json!({"title":title, "path":clip(&entry["path"],180), "body":clip(&entry["body"],1000)})
            }
            "list_rules" | "list_skills" | "get_skill" => {
                // Chat has a project scope, but no verified branch or working paths.
                if entry["project_id"] != project
                    || entry["status"] != "active"
                    || entry["metadata"]["enabled"] == false
                    || entry["metadata"]["enabled"] == 0
                    || entry["metadata"]["scope"]["branch"].is_string()
                    || entry["metadata"]["scope"]["paths"].is_array()
                {
                    continue;
                }
                let max = match tool {
                    "list_skills" => 160,
                    "list_rules" => 48_000,
                    _ => usize::MAX,
                };
                let source =
                    if tool == "list_skills" && entry["metadata"]["description"].is_string() {
                        &entry["metadata"]["description"]
                    } else {
                        &entry["body"]
                    };
                let mut item = json!({"title":title,"body":clip(source,max)});
                if tool == "list_rules"
                    && entry["body"]
                        .as_str()
                        .is_some_and(|s| s.chars().count() > max)
                {
                    item["truncated"] = json!(true);
                }
                if tool == "list_skills" {
                    item["id"] = entry["id"].clone();
                    item["trigger"] = json!(clip(&entry["metadata"]["trigger"], 100));
                }
                item
            }
            _ => bail!("허용되지 않은 도구"),
        };
        let bytes = row.to_string().len();
        if bytes > budget {
            ensure!(
                tool != "list_rules",
                "규칙의 전체 길이가 제한을 초과했습니다"
            );
            break;
        }
        budget -= bytes;
        output.push(row);
    }
    Ok(json!(output))
}
