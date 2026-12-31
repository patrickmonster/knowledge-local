use super::*;
use serde::Deserialize;

#[derive(Deserialize)]
pub(super) struct Scope {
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
}

#[derive(Deserialize)]
pub(super) struct Turn {
    #[serde(flatten)]
    chat: Chat,
    request: String,
    question: String,
    excerpts: Vec<Excerpt>,
    answer: String,
}

pub(super) fn list(db: &Connection, scope: Scope) -> Result<Value> {
    let mut stmt = db.prepare(
        "SELECT id, project_id, provider, title, updated_at FROM ai_chats
         WHERE project_id IS ?1 ORDER BY updated_at DESC, rowid DESC",
    )?;
    let rows = stmt.query_map([scope.project_id], |row| {
        Ok(json!({
            "id":row.get::<_, String>(0)?, "project_id":row.get::<_, Option<String>>(1)?,
            "provider":row.get::<_, String>(2)?, "title":row.get::<_, String>(3)?,
            "updated_at":row.get::<_, String>(4)?
        }))
    })?;
    Ok(Value::Array(rows.collect::<rusqlite::Result<_>>()?))
}

pub(super) fn get(db: &Connection, chat: Chat) -> Result<Value> {
    let mut stmt = db.prepare(
        "SELECT question, excerpts, answer FROM ai_turns JOIN ai_chats ON id = chat_id
         WHERE id = ?1 AND project_id IS ?2 AND provider = ?3 ORDER BY seq",
    )?;
    let rows = stmt.query_map(params![chat.id, chat.project_id, chat.provider], |row| {
        Ok(json!({
            "question":row.get::<_, String>(0)?, "excerpts":read_json::<Vec<Excerpt>>(row, 1)?,
            "answer":row.get::<_, String>(2)?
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
            && turn.excerpts.len() <= 4
            && (chat.project_id.is_some() || turn.excerpts.is_empty())
            && turn
                .excerpts
                .iter()
                .all(|e| e.title.len() <= 800 && e.text.len() <= 8000),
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
         RETURNING title, updated_at",
            params![chat.id, chat.project_id, chat.provider, title],
            |row| {
                Ok(
                    json!({"id":chat.id, "project_id":chat.project_id, "provider":chat.provider,
            "title":row.get::<_, String>(0)?, "updated_at":row.get::<_, String>(1)?}),
                )
            },
        )
        .optional()?
        .context("대화의 프로젝트 또는 AI가 다릅니다")?;
    // IPC 응답이 유실되어 같은 저장 요청을 다시 보내도 한 번만 기록한다.
    let excerpts = serde_json::to_string(&turn.excerpts)?;
    let changed = tx.execute(
        "INSERT INTO ai_turns(chat_id, request, question, excerpts, answer)
         VALUES (?1, ?2, ?3, ?4, ?5)
         ON CONFLICT(request) DO UPDATE SET request = excluded.request
         WHERE chat_id = excluded.chat_id AND question = excluded.question
           AND excerpts = excluded.excerpts AND answer = excluded.answer",
        params![chat.id, turn.request, question, excerpts, turn.answer],
    )?;
    ensure!(changed == 1, "이미 사용한 요청입니다");
    tx.commit()?;
    Ok(summary)
}

pub(super) fn delete(db: &Connection, chat: Chat) -> Result<Value> {
    let removed = db.execute(
        "DELETE FROM ai_chats WHERE id = ?1 AND project_id IS ?2 AND provider = ?3",
        params![chat.id, chat.project_id, chat.provider],
    )?;
    ensure!(removed == 1, "대화를 찾을 수 없습니다");
    Ok(Value::Null)
}
