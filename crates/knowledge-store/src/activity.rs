use super::{require_project, setting};
use anyhow::{Context, Result};
use rusqlite::{Connection, params};
use serde_json::{Value, json};

pub(super) fn record(db: &Connection, args: Value) -> Result<Value> {
    let tool = args["tool"].as_str().context("도구 누락")?;
    let document = args["document_id"].as_str().unwrap_or("");
    db.execute(
        "INSERT INTO activity(project_id,tool,document_id)
         SELECT id,?2,?3 FROM projects WHERE id=?1
         ON CONFLICT(project_id,day,tool,document_id) DO UPDATE SET calls=calls+1",
        params![args["project_id"].as_str(), tool, document],
    )?;
    Ok(Value::Null)
}

pub(super) fn stats(db: &Connection, args: Value) -> Result<Value> {
    let project = args["project_id"].as_str().context("프로젝트 누락")?;
    require_project(db, project)?;
    let days = args["days"].as_i64().unwrap_or(30).clamp(1, 365);
    let series = |sql: &str| -> Result<Vec<Value>> {
        let mut stmt = db.prepare(sql)?;
        let rows = stmt.query_map(params![project, days], |r| r.get::<_, String>(0))?;
        rows.map(|r| Ok(serde_json::from_str(&r?)?)).collect()
    };
    let daily = series("WITH RECURSIVE period(day) AS (
        SELECT date('now','localtime',printf('-%d days',?2-1))
        UNION ALL SELECT date(day,'+1 day') FROM period WHERE day < date('now','localtime')
    ), events AS (
        SELECT day, sum(calls) FILTER(WHERE tool<>'view') AS calls,
            sum(calls) FILTER(WHERE tool='view') AS views FROM activity WHERE project_id=?1 GROUP BY day
    ), searches AS (
        SELECT date(created_at,'localtime') AS day,count(*) AS searches FROM search_events WHERE project_id=?1 GROUP BY 1
    ), documents_added AS (
        SELECT date(created_at,'localtime') AS day,count(*) AS docs FROM documents WHERE project_id=?1 AND deleted_at IS NULL GROUP BY 1
    ) SELECT json_object('day',day,'calls',coalesce(calls,0),'views',coalesce(views,0),
        'searches',coalesce(searches,0),'documents',coalesce(docs,0))
        FROM period LEFT JOIN events USING(day) LEFT JOIN searches USING(day)
        LEFT JOIN documents_added USING(day) ORDER BY day")?;
    let tools = series(
        "SELECT json_object('label',tool,'count',sum(calls)) FROM activity
        WHERE project_id=?1 AND day>=date('now','localtime',printf('-%d days',?2-1))
        AND tool<>'view' GROUP BY tool ORDER BY sum(calls) DESC,tool LIMIT 20",
    )?;
    let documents = series("SELECT json_object('label',d.title,'count',sum(a.calls)) FROM activity a
        JOIN documents d ON a.document_id=d.id AND a.project_id=d.project_id
        WHERE a.project_id=?1 AND a.day>=date('now','localtime',printf('-%d days',?2-1))
        AND a.tool='view' AND d.deleted_at IS NULL GROUP BY d.id ORDER BY sum(a.calls) DESC,d.title LIMIT 20")?;
    let enabled = setting(db, "global")?["search_log_queries"] == true;
    let misses = if enabled {
        series("SELECT json_object('label',query,'count',count(*)) FROM search_events
           WHERE project_id=?1 AND date(created_at,'localtime')>=date('now','localtime',printf('-%d days',?2-1))
           AND result_count=0 AND query IS NOT NULL GROUP BY query ORDER BY count(*) DESC,query LIMIT 20")?
    } else {
        Vec::new()
    };
    let backlog = {
        let mut statement=db.prepare("SELECT json_object('label',coalesce(json_extract(metadata,'$.priority'),'medium'),'count',count(*))
        FROM entries WHERE project_id=?1 AND kind='todo' AND status NOT IN ('completed','idea')
        GROUP BY coalesce(json_extract(metadata,'$.priority'),'medium') ORDER BY count(*) DESC,coalesce(json_extract(metadata,'$.priority'),'medium')")?;
        let rows = statement.query_map([project], |r| r.get::<_, String>(0))?;
        rows.map(|r| Ok(serde_json::from_str::<Value>(&r?)?))
            .collect::<Result<Vec<_>>>()?
    };
    let (total,done,average):(i64,i64,Option<f64>) = db.query_row(
        "WITH todos AS (
            SELECT id,created_at,status, coalesce(json_extract(e.metadata,'$.completed_at'),
              (SELECT json_extract(v.snapshot,'$.updated_at')
              FROM entry_versions v WHERE v.entry_id=e.id AND json_extract(v.snapshot,'$.status')='completed'
              AND v.revision>coalesce((SELECT max(p.revision) FROM entry_versions p
                WHERE p.entry_id=e.id AND json_extract(p.snapshot,'$.status')<>'completed'),0)
              ORDER BY revision LIMIT 1)) AS completed_at
            FROM entries e WHERE project_id=?1 AND kind='todo' AND status<>'idea'
            AND coalesce(json_extract(metadata,'$.resolution'),'')<>'dropped'
         ) SELECT count(*), count(*) FILTER(WHERE status='completed'),
            round(avg(julianday(completed_at)-julianday(created_at)) FILTER (WHERE status='completed'),2) FROM todos",
        [project], |r| Ok((r.get(0)?,r.get(1)?,r.get(2)?)))?;
    Ok(
        json!({"daily":daily,"tools":tools,"documents":documents,"misses":misses,"query_logging":enabled,
        "todos":{"total":total,"completed":done,"average_days":average,"backlog":backlog}}),
    )
}
