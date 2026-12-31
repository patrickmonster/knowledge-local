use super::{ProjectId, encode, portable::PortableText, require_project, setting};
use anyhow::{Result, ensure};
use rusqlite::{Connection, OptionalExtension, Row, params};
use serde::Deserialize;
use serde_json::{Value, json};
use std::path::Path;
use uuid::Uuid;

pub(super) fn consented_query(
    db: &Connection,
    dir: &Path,
    project: &str,
    raw: &str,
) -> Result<Option<String>> {
    if setting(db, "global")?["search_log_queries"] != true {
        return Ok(None);
    }
    let raw = raw.trim();
    let text = PortableText::new(db, dir, project)?;
    // Drop the entire query when it contains a recognized secret or local path.
    Ok((!raw.is_empty() && text.clean(raw) == raw).then(|| raw.chars().take(512).collect()))
}

#[derive(Deserialize)]
pub(super) struct SearchInput {
    project_id: String,
    mode: String,
    query: String,
    result_count: i64,
    elapsed_ms: f64,
}

pub(super) fn record(connection: &Connection, dir: &Path, input: SearchInput) -> Result<Value> {
    ensure!(
        matches!(
            input.mode.as_str(),
            "keyword" | "semantic" | "hybrid" | "graph"
        ),
        "검색 방식이 올바르지 않습니다"
    );
    ensure!(
        input.result_count >= 0 && input.elapsed_ms.is_finite() && input.elapsed_ms >= 0.0,
        "검색 건수와 응답 시간이 올바르지 않습니다"
    );
    let query = consented_query(connection, dir, &input.project_id, &input.query)?;
    let id = Uuid::new_v4().to_string();
    let inserted = connection.execute(
        "INSERT INTO search_events (id, project_id, mode, query, result_count, elapsed_ms)
         SELECT ?1, id, ?3, ?4, ?5, ?6 FROM projects WHERE id = ?2",
        params![
            id,
            input.project_id,
            input.mode,
            query,
            input.result_count,
            input.elapsed_ms
        ],
    )?;
    ensure!(inserted == 1, "프로젝트를 찾을 수 없습니다");
    Ok(json!({"id": id}))
}

#[derive(Deserialize)]
pub(super) struct FeedbackInput {
    project_id: String,
    search_id: String,
    helpful: bool,
    document_id: Option<String>,
    revision: Option<i64>,
    #[serde(default)]
    body: String,
}

pub(super) fn feedback(connection: &Connection, dir: &Path, input: FeedbackInput) -> Result<Value> {
    let body = if input.body.is_empty() {
        input.body
    } else {
        let text = PortableText::new(connection, dir, &input.project_id)?;
        text.clean(&input.body).chars().take(4000).collect()
    };
    let tx = connection.unchecked_transaction()?;
    let generated = Uuid::new_v4().to_string();
    let id: Option<String> = tx
        .query_row(
            "INSERT INTO search_feedback (id, search_id, helpful, body)
         SELECT ?1, id, ?4, ?5 FROM search_events WHERE id = ?2 AND project_id = ?3
         ON CONFLICT (search_id) DO UPDATE SET
              helpful = excluded.helpful, body = excluded.body,
              updated_at = strftime('%Y-%m-%dT%H:%M:%fZ', 'now')
         RETURNING id",
            params![
                generated,
                input.search_id,
                input.project_id,
                input.helpful,
                body
            ],
            |row| row.get(0),
        )
        .optional()?;
    ensure!(id.is_some(), "이 프로젝트의 검색 기록을 찾을 수 없습니다");
    tx.execute(
        "DELETE FROM retrieval_feedback_documents WHERE search_id=?1",
        [&input.search_id],
    )?;
    if input.helpful
        && let Some(document_id) = input.document_id
    {
        let changed = tx.execute(
            "INSERT INTO retrieval_feedback_documents
             SELECT ?1,id,revision FROM documents WHERE project_id=?2 AND id=?3
             AND revision=?4 AND deleted_at IS NULL AND status='active'",
            params![
                input.search_id,
                input.project_id,
                document_id,
                input.revision
            ],
        )?;
        ensure!(changed == 1, "REVISION_CONFLICT");
    }
    tx.commit()?;
    Ok(json!({"id": id}))
}

fn metrics(row: &Row<'_>, offset: usize) -> rusqlite::Result<Value> {
    let searches = row.get::<_, i64>(offset)?;
    let failed = row.get::<_, i64>(offset + 1)?;
    let helpful = row.get::<_, i64>(offset + 2)?;
    let received = row.get::<_, i64>(offset + 3)?;
    let freq = |count: i64, total: i64| {
        if total > 0 {
            count as f64 / total as f64
        } else {
            0.0
        }
    };
    Ok(json!({
        "searches": searches, "failed": failed, "helpful": helpful, "feedback": received,
        "unhelpful": received - helpful, "failure_rate": freq(failed, searches),
        "helpful_rate": freq(helpful, received), "avg_ms": row.get::<_, f64>(offset + 4)?,
        "p95_ms": row.get::<_, f64>(offset + 5)?, "avg_results": row.get::<_, f64>(offset + 6)?
    }))
}

pub(super) fn stats(connection: &Connection, input: ProjectId) -> Result<Value> {
    require_project(connection, &input.project_id)?;
    let mut report = connection.query_row(
        "WITH ranked AS (
             SELECT elapsed_ms, row_number() OVER (ORDER BY elapsed_ms, id) AS position,
                    count(*) OVER () AS total
             FROM search_events WHERE project_id = ?1
         )
         SELECT count(*), COALESCE(sum(events.result_count = 0), 0), COALESCE(sum(feedback.helpful), 0),
                count(feedback.id), COALESCE(avg(events.elapsed_ms), 0.0),
                COALESCE((SELECT elapsed_ms FROM ranked WHERE position = (total * 95 + 99) / 100), 0.0),
                COALESCE(avg(events.result_count), 0.0)
         FROM search_events events LEFT JOIN search_feedback feedback ON feedback.search_id = events.id
         WHERE events.project_id = ?1",
        [&input.project_id], |row| metrics(row, 0),
    )?;
    let mut statement = connection.prepare(
        "WITH ranked AS (
             SELECT mode, elapsed_ms, row_number() OVER (PARTITION BY mode ORDER BY elapsed_ms, id) AS position,
                    count(*) OVER (PARTITION BY mode) AS total
             FROM search_events WHERE project_id = ?1
         )
         SELECT events.mode, count(*), sum(events.result_count = 0), COALESCE(sum(feedback.helpful), 0),
                count(feedback.id), avg(events.elapsed_ms), COALESCE((
                    SELECT elapsed_ms FROM ranked WHERE mode = events.mode AND position = (total * 95 + 99) / 100
                ), 0.0), avg(events.result_count)
         FROM search_events events LEFT JOIN search_feedback feedback ON feedback.search_id = events.id
         WHERE events.project_id = ?1 GROUP BY events.mode ORDER BY events.mode",
    )?;
    let modes = statement
        .query_map([&input.project_id], |row| {
            let mut stats = metrics(row, 1)?;
            stats["mode"] = json!(row.get::<_, String>(0)?);
            Ok(stats)
        })?
        .collect::<rusqlite::Result<Vec<_>>>()?;
    report["by_mode"] = encode(modes)?;
    Ok(report)
}

#[derive(Deserialize)]
pub(super) struct ReportInput {
    project_id: String,
    limit: Option<i64>,
}

fn select_json(
    connection: &Connection,
    project_id: &str,
    limit: i64,
    sql: &str,
) -> Result<Vec<Value>> {
    let mut statement = connection.prepare(sql)?;
    let rows = statement
        .query_map(params![project_id, limit], |row| super::read_json(row, 0))?
        .collect::<rusqlite::Result<Vec<_>>>()?;
    Ok(rows)
}

pub(super) fn report(connection: &Connection, input: ReportInput) -> Result<Value> {
    require_project(connection, &input.project_id)?;
    let limit = input.limit.unwrap_or(100).clamp(1, 1000);
    let project = &input.project_id;
    let duplicates = select_json(connection, project, limit,
        "WITH normalized AS (
             SELECT id, title, revision,
                    trim(replace(body, char(13) || char(10), char(10)), ' ' || char(9) || char(10) || char(13)) AS text
             FROM documents WHERE project_id = ?1 AND deleted_at IS NULL AND status IN ('active', 'draft')
         )
         SELECT json_object(
             'count', count(*),
             'documents', json_group_array(json_object('id', id, 'title', title, 'revision', revision) ORDER BY id)
         )
         FROM normalized WHERE text <> ''
         GROUP BY text HAVING count(*) > 1 ORDER BY count(*) DESC, min(title), min(id) LIMIT ?2",
    )?;
    let similar = super::similarity::compare(connection, project, limit as usize)?;
    let stale = select_json(connection, project, limit,
        "SELECT json_object('id', id, 'title', title, 'revision', revision, 'updated_at', updated_at,
                            'review_at', json_extract(metadata, '$.review_at'),
                            'reason', CASE WHEN date(json_extract(metadata, '$.review_at')) IS NULL
                                           THEN 'stale' ELSE 'review_due' END)
         FROM documents WHERE project_id = ?1 AND deleted_at IS NULL AND status = 'active'
           AND COALESCE(date(json_extract(metadata, '$.review_at')), date(updated_at, '+90 days')) <= date('now')
         ORDER BY COALESCE(date(json_extract(metadata, '$.review_at')), date(updated_at, '+90 days')), id LIMIT ?2",
    )?;
    let broken = select_json(connection, project, limit,
        &format!("{}
         , broken AS (
             SELECT original.id, original.title, wiki.label AS target_label,
                    CASE WHEN wiki.active_count = 0 AND wiki.deleted_count = 1 THEN wiki.deleted_id END AS target_id,
                    CASE WHEN wiki.active_count > 1 THEN 'ambiguous_wiki_target'
                         WHEN wiki.deleted_count > 0 THEN 'target_in_trash'
                         ELSE 'missing_wiki_target' END AS reason
             FROM wiki_targets wiki JOIN documents original ON original.id = wiki.source
             WHERE wiki.active_count <> 1
             UNION
             SELECT source.id, source.title, target.title AS target_label, target.id AS target_id,
                    'target_in_trash' AS reason
             FROM document_links links JOIN documents source ON source.id = links.document_id
             JOIN documents target ON target.id = links.target_id
             WHERE source.project_id = ?1 AND source.deleted_at IS NULL AND target.deleted_at IS NOT NULL
         )
         SELECT json_object('id', id, 'title', title, 'target', target_label, 'target_id', target_id, 'reason', reason)
         FROM broken ORDER BY title, id, target_label, reason LIMIT ?2", super::documents::WIKI_TARGETS),
    )?;
    let decisions = select_json(connection, project, limit,
        "WITH active_decisions AS (
             SELECT id, title, body, revision, metadata, 'entry' AS kind
             FROM entries WHERE project_id = ?1 AND kind = 'decision' AND status = 'active'
             UNION ALL
             SELECT d.id, d.title, d.body, d.revision, d.metadata, 'document' AS kind
             FROM documents d WHERE project_id = ?1 AND kind = 'decision' AND deleted_at IS NULL AND status = 'active'
         ),
         normalized AS (
             SELECT id, title, revision, kind,
                    trim(replace(body, char(13) || char(10), char(10)), ' ' || char(9) || char(10) || char(13)) AS body,
                    lower(COALESCE(
                        CASE WHEN json_type(metadata, '$.key') = 'text' THEN NULLIF(trim(json_extract(metadata, '$.key')), '') END,
                        CASE WHEN json_type(metadata, '$.topic') = 'text' THEN NULLIF(trim(json_extract(metadata, '$.topic')), '') END,
                        trim(title)
                    )) AS topic
             FROM active_decisions
         )
         SELECT json_object('topic', topic, 'count', count(*), 'decisions',
                            json_group_array(json_object('id', id, 'title', title,
                                                         'revision', revision, 'kind', kind) ORDER BY id))
         FROM normalized WHERE body <> '' AND topic <> '' GROUP BY topic HAVING count(DISTINCT body) > 1
         ORDER BY count(*) DESC, topic LIMIT ?2",
    )?;
    Ok(
        json!({"duplicate_documents": duplicates, "similar_documents": similar, "stale_documents": stale,
              "broken_links": broken, "decision_conflicts": decisions}),
    )
}
