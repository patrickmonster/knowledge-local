use super::{documents, read_json, require_project};
use anyhow::{Context, Result, ensure};
use regex::RegexBuilder;
use rusqlite::{Connection, OptionalExtension, params};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};

fn rows(db: &Connection, sql: &str, project: &str) -> Result<Vec<Value>> {
    Ok(db
        .prepare(sql)?
        .query_map([project], |row| read_json::<Value>(row, 0))?
        .collect::<rusqlite::Result<Vec<_>>>()?)
}

pub(super) fn call(db: &mut Connection, op: &str, args: Value) -> Result<Value> {
    let project = args["project_id"]
        .as_str()
        .context("프로젝트가 필요합니다")?;
    require_project(db, project)?;
    match op {
        "grep_documents" => grep(db, project, &args),
        "retrieval_glossary" => Ok(json!(rows(
            db,
            "
            SELECT json_object('title',title,'body',substr(body,1,8000))
            FROM documents WHERE project_id=?1 AND kind='glossary'
              AND status='active' AND deleted_at IS NULL
            ORDER BY updated_at DESC,id LIMIT 500",
            project
        )?)),
        "retrieval_revisions" => {
            Ok(db.query_row("SELECT json_group_object(id,revision) FROM (
                SELECT id,revision FROM documents WHERE project_id=?1 AND deleted_at IS NULL
                UNION ALL SELECT id,revision FROM entries WHERE project_id=?1 AND kind IN ('decision','task','issue','memory')
                )", [project], |row| read_json::<Value>(row,0))?)
        }
        "retrieval_graph_data" => graph_data(db, project),
        "retrieval_superseded" => {
            if !typed_links(db)? {
                return Ok(json!([]));
            }
            let mut statement = db.prepare("SELECT DISTINCT l.target_id FROM document_links l
                JOIN documents source ON source.id=l.document_id JOIN documents target ON target.id=l.target_id
                WHERE source.project_id=?1 AND target.project_id=?1 AND source.status='active'
                  AND source.deleted_at IS NULL AND target.deleted_at IS NULL AND l.relation='supersedes'")?;
            Ok(json!(
                statement
                    .query_map([project], |row| row.get::<_, String>(0))?
                    .collect::<rusqlite::Result<Vec<_>>>()?
            ))
        }
        "list_concept_queue" => {
            let graph = graph_data(db, project)?;
            let mut queue: Vec<_> = graph["documents"]
                .as_array()
                .unwrap()
                .iter()
                .filter(|doc| {
                    doc["status"] == "active" && doc["revision"] != doc["extracted_revision"]
                })
                .filter(|doc| {
                    args["kinds"]
                        .as_array()
                        .is_none_or(|kinds| kinds.contains(&doc["kind"]))
                })
                .cloned()
                .collect();
            queue.sort_by_key(|doc| !doc["extracted_revision"].is_null());
            queue.truncate(args["limit"].as_u64().unwrap_or(20).clamp(1, 100) as usize);
            Ok(json!(queue))
        }
        "get_document_concepts" => Ok(db.query_row(
            "SELECT json_object('id',d.id,'title',d.title,'body',d.body,'status',d.status,
                'revision',d.revision,'extracted_revision',c.revision,
                'concepts',json(coalesce(c.concepts,'[]')),'relations',json(coalesce(c.relations,'[]')))
             FROM documents d LEFT JOIN retrieval_concepts c ON c.document_id=d.id
             WHERE d.project_id=?1 AND d.id=?2 AND d.deleted_at IS NULL",
            params![project, args["document_id"].as_str().context("문서가 필요합니다")?],
            |row| read_json::<Value>(row, 0),
        )?),
        "save_document_concepts" => save_concepts(db, project, &args),
        "retrieval_dataset" => Ok(json!(dataset(db, project, args["sample_ids"].as_array())?)),
        "list_benchmark_runs" => {
            let limit = args["limit"].as_u64().unwrap_or(20).clamp(1, 100);
            let offset = args["offset"].as_u64().unwrap_or(0).min(i64::MAX as u64);
            Ok(json!(rows(
                db,
                &format!(
                    "SELECT json_set(result,'$.id',id,'$.created_at',created_at)
                FROM retrieval_runs WHERE project_id=?1 ORDER BY created_at DESC,rowid DESC
                LIMIT {limit} OFFSET {offset}"
                ),
                project
            )?))
        }
        "retrieval_save_run" => {
            let ids = args["run"]["sample_ids"].as_array().context("평가 표본 누락")?;
            let samples = dataset(db, project, Some(ids))?;
            let ordered = ids.iter().map(|id| {
                samples.iter().find(|row| row["id"] == *id).context("기준 피드백이 변경되었습니다")
            }).collect::<Result<Vec<_>>>()?;
            ensure!(!ordered.is_empty() && args["run"]["dataset_hash"] ==
                format!("{:x}", Sha256::digest(serde_json::to_vec(&ordered)?)),
                "기준 피드백이 변경되었습니다");
            let id = uuid::Uuid::new_v4().to_string();
            db.execute(
                "INSERT INTO retrieval_runs(id,project_id,result) VALUES(?1,?2,?3)",
                params![id, project, args["run"].to_string()],
            )?;
            Ok(json!({"id":id}))
        }
        "get_search_thresholds" | "set_search_thresholds" => {
            let mut saved = setting(db, project, "thresholds")?;
            if op == "set_search_thresholds" {
                let number = |key: &str| args.get(key).or_else(|| saved.get(key));
                let vector = number("vector_p95_ms").and_then(Value::as_f64).unwrap_or_default();
                let chunks = number("scanned_chunks").and_then(Value::as_u64).unwrap_or_default();
                let min_score = number("min_score").map(|value| {
                    value.as_f64().context("검색 점수 하한은 숫자여야 합니다")
                }).transpose()?.unwrap_or_default();
                ensure!(
                    (0.0..=60000.0).contains(&vector) && chunks <= 10_000_000
                        && (0.0..=2.0).contains(&min_score),
                    "검색 기준 범위 오류"
                );
                saved = json!({"vector_p95_ms":vector,"scanned_chunks":chunks,"min_score":min_score});
                save_setting(db, project, "thresholds", &saved)?;
            }
            Ok(json!({
                "vector_p95_ms": saved["vector_p95_ms"].as_f64().filter(|n| *n > 0.0).unwrap_or(100.0),
                "scanned_chunks": saved["scanned_chunks"].as_u64().filter(|n| *n > 0).unwrap_or(20000),
                "min_score": saved["min_score"].as_f64().unwrap_or_default(),
                "overrides": saved
            }))
        }
        "get_benchmark_monitor" => {
            let mut status = setting(db, project, "monitor")?;
            if let Some(obj) = status.as_object_mut() {
                obj.remove("sample_ids");
            }
            Ok(status)
        }
        "retrieval_monitor_state" => setting(db, project, "monitor"),
        "retrieval_save_monitor" => {
            if !args["monitor"].is_null() {
                let exists: bool = db.query_row(
                    "SELECT EXISTS(SELECT 1 FROM retrieval_runs WHERE project_id=?1 AND id=?2)",
                    params![project,args["monitor"]["baseline_id"].as_str()], |row| row.get(0)
                )?;
                ensure!(exists && super::setting(db, "global")?["search_log_queries"] == true,
                    "검색어 기록과 기준 평가가 필요합니다");
            }
            save_setting(db, project, "monitor", &args["monitor"])?;
            Ok(Value::Null)
        }
        _ => unreachable!(),
    }
}

pub(super) fn purge_query_data(db: &Connection) -> Result<()> {
    db.execute_batch(
        "UPDATE search_events SET query=NULL WHERE query IS NOT NULL;
        DELETE FROM retrieval_task_queries;
        DELETE FROM retrieval_settings WHERE kind='monitor';
        DELETE FROM retrieval_runs;",
    )?;
    Ok(())
}

fn dataset(db: &Connection, project: &str, ids: Option<&Vec<Value>>) -> Result<Vec<Value>> {
    if super::setting(db, "global")?["search_log_queries"] != true {
        return Ok(Vec::new());
    }
    let mut statement = db.prepare("
        WITH reviews AS (
            SELECT events.id, events.query, events.created_at, judged.document_id, judged.revision
            FROM search_events events JOIN search_feedback feedback ON feedback.search_id=events.id
            JOIN retrieval_feedback_documents judged ON judged.search_id=events.id
            WHERE events.project_id=?1 AND events.query IS NOT NULL AND feedback.helpful=1
            UNION ALL
            SELECT 'task:' || run.id, q.query, run.finished_at,
                json_extract(source.value,'$.id'), json_extract(source.value,'$.revision')
            FROM retrieval_task_queries q JOIN task_runs run ON run.id=q.task_id
            JOIN entries entry ON entry.id=run.id
            JOIN task_events start ON start.task_id=run.id AND start.action='start'
            JOIN task_events feedback ON feedback.sequence=(
                SELECT max(sequence) FROM task_events
                WHERE task_id=run.id AND action='context_feedback'
            )
            JOIN json_each(start.detail,'$.context.sources') source
            WHERE run.project_id=?1 AND run.finished_at IS NOT NULL AND entry.status='completed'
            AND json_extract(source.value,'$.kind')='document'
            AND json_extract(source.value,'$.id') IN (
                SELECT value FROM json_each(feedback.detail,'$.used_sources')
            )
            AND json_extract(source.value,'$.id') NOT IN (
                SELECT value FROM json_each(feedback.detail,'$.misleading_sources')
            )
        )
        SELECT json_object('id',reviews.id,'query',reviews.query,
          'relevant',json_group_array(json_object('document_id',reviews.document_id,'revision',reviews.revision)
            ORDER BY reviews.document_id))
        FROM reviews LEFT JOIN documents d
          ON d.id=reviews.document_id AND d.project_id=?1 AND d.revision=reviews.revision
          AND d.deleted_at IS NULL AND d.status='active'
        WHERE (?2 IS NULL OR reviews.id IN (SELECT value FROM json_each(?2)))
        GROUP BY reviews.id HAVING count(d.id)=count(*)
        ORDER BY max(reviews.created_at) DESC,reviews.id LIMIT 100")?;
    Ok(statement
        .query_map(
            params![project, ids.map(serde_json::to_string).transpose()?],
            |row| read_json(row, 0),
        )?
        .collect::<rusqlite::Result<Vec<_>>>()?)
}

fn setting(db: &Connection, project: &str, kind: &str) -> Result<Value> {
    Ok(db
        .query_row(
            "SELECT data FROM retrieval_settings WHERE project_id=?1 AND kind=?2",
            params![project, kind],
            |row| read_json(row, 0),
        )
        .optional()?
        .unwrap_or(Value::Null))
}

fn save_setting(db: &Connection, project: &str, kind: &str, value: &Value) -> Result<()> {
    db.execute(
        "INSERT INTO retrieval_settings VALUES(?1,?2,?3)
        ON CONFLICT(project_id,kind) DO UPDATE SET data=excluded.data",
        params![project, kind, value.to_string()],
    )?;
    Ok(())
}

pub(super) fn search_pattern(args: &Value) -> Result<regex::Regex> {
    let pattern = args["pattern"]
        .as_str()
        .or_else(|| args["query"].as_str())
        .context("검색어가 필요합니다")?;
    ensure!(
        !pattern.is_empty() && pattern.len() <= 4096,
        "검색어 길이 오류"
    );
    let pattern = if args["regex"] == true {
        pattern.to_owned()
    } else {
        regex::escape(pattern)
    };
    Ok(RegexBuilder::new(&pattern)
        .case_insensitive(args["case_sensitive"] != true)
        .size_limit(1 << 20)
        .build()?)
}

fn grep(db: &Connection, project: &str, args: &Value) -> Result<Value> {
    let matcher = search_pattern(args)?;
    let context = args["context"].as_u64().unwrap_or(2).min(10) as usize;
    let limit = args["limit"].as_u64().unwrap_or(100).clamp(1, 500) as usize;
    let offset = args["offset"].as_u64().unwrap_or(0) as usize;
    let mut seen = 0;
    let mut hits = Vec::new();
    let mut stmt = db.prepare(
        "SELECT id,title,body,revision FROM documents
        WHERE project_id=?1 AND deleted_at IS NULL AND (?2='any' OR status=?2)
          AND (?3 IS NULL OR kind=?3)
          AND NOT EXISTS (SELECT 1 FROM json_each(CASE WHEN json_type(?4)='array' THEN ?4 ELSE '[]' END) requested WHERE NOT EXISTS
            (SELECT 1 FROM document_tags WHERE document_id=documents.id AND tag_key=lower(trim(requested.value))))
        ORDER BY updated_at DESC,id",
    )?;
    let mut docs = stmt.query(params![
        project,
        args["status"].as_str().unwrap_or("active"),
        args["kind"].as_str(),
        args["tags"].to_string()
    ])?;
    while let Some(doc) = docs.next()? {
        let id: String = doc.get(0)?;
        let title: String = doc.get(1)?;
        let body: String = doc.get(2)?;
        let revision: i64 = doc.get(3)?;
        let lines: Vec<_> = body.lines().collect();
        for (line, text) in std::iter::once(title.as_str())
            .chain(lines.iter().copied())
            .enumerate()
        {
            if !matcher.is_match(text) {
                continue;
            }
            seen += 1;
            if seen <= offset {
                continue;
            }
            let (before, after) = if line == 0 {
                (&[][..], &[][..])
            } else {
                (
                    &lines[(line - 1).saturating_sub(context)..line - 1],
                    &lines[line..(line + context).min(lines.len())],
                )
            };
            hits.push(json!({"id":id,"document_id":id,"title":title,
                "project_id":project,"revision":revision,"line":line,"field":if line==0 {"title"} else {"body"},
                "body":text,"before":before,"after":after}));
            if hits.len() == limit {
                return Ok(json!(hits));
            }
        }
    }
    Ok(json!(hits))
}

fn typed_links(db: &Connection) -> Result<bool> {
    Ok(db.query_row(
        "SELECT EXISTS(SELECT 1 FROM pragma_table_info('document_links') WHERE name='relation')",
        [],
        |row| row.get(0),
    )?)
}

fn graph_data(db: &Connection, project: &str) -> Result<Value> {
    let documents = rows(
        db,
        "SELECT json_object('id',d.id,'title',d.title,'kind',d.kind,'status',d.status,
        'revision',d.revision,'extracted_revision',c.revision,'updated_at',d.updated_at,
        'concepts',json(coalesce(c.concepts,'[]')),'relations',json(coalesce(c.relations,'[]')))
        FROM documents d LEFT JOIN retrieval_concepts c ON c.document_id=d.id
        WHERE d.project_id=?1 AND d.deleted_at IS NULL ORDER BY d.updated_at DESC,d.id",
        project,
    )?;
    let typed = typed_links(db)?;
    let relation = if typed {
        "COALESCE((SELECT relation FROM document_links WHERE document_id=r.source AND target_id=r.target),'related')"
    } else {
        "'related'"
    };
    let edges = rows(
        db,
        &format!(
            "{}, relations AS (
        SELECT document_id AS source,target_id AS target FROM document_links
        UNION SELECT source,active_id FROM wiki_targets WHERE active_count=1 AND source<>active_id
        ) SELECT json_object('source',r.source,'target',r.target,'kind',{relation})
        FROM relations r JOIN documents a ON a.id=r.source JOIN documents b ON b.id=r.target
        WHERE a.project_id=?1 AND b.project_id=?1 AND a.deleted_at IS NULL AND b.deleted_at IS NULL
        ORDER BY r.source,r.target",
            documents::WIKI_TARGETS
        ),
        project,
    )?;
    Ok(json!({"documents":documents,"edges":edges}))
}

fn save_concepts(db: &mut Connection, project: &str, args: &Value) -> Result<Value> {
    let id = args["document_id"].as_str().context("문서가 필요합니다")?;
    let revision = args["revision"].as_i64().context("버전이 필요합니다")?;
    let concepts = args["concepts"]
        .as_array()
        .context("개념 배열이 필요합니다")?;
    let relations = args["relations"].as_array().cloned().unwrap_or_default();
    ensure!(
        concepts.len() <= 50 && relations.len() <= 100,
        "개념 또는 관계가 너무 많습니다"
    );
    let mut ids = std::collections::HashSet::new();
    for concept in concepts {
        validate_text(concept, "name", 120, true)?;
        validate_text(concept, "type", 40, false)?;
        validate_text(concept, "description", 500, false)?;
        validate_text(concept, "evidence", 300, false)?;
        ensure!(
            ids.insert(concept["name"].as_str().unwrap().trim().to_lowercase()),
            "중복 개념입니다"
        );
    }
    for edge in &relations {
        for key in ["source", "target"] {
            let name = edge[key].as_str().context("관계 이름이 필요합니다")?;
            ensure!(
                ids.contains(&name.trim().to_lowercase()),
                "저장할 개념으로 관계를 연결해야 합니다"
            );
        }
        validate_text(edge, "relation", 40, true)?;
        validate_text(edge, "evidence", 300, false)?;
    }
    let inserted = db.execute("INSERT INTO retrieval_concepts
        SELECT id,revision,?4,?5 FROM documents
        WHERE project_id=?1 AND id=?2 AND revision=?3 AND status='active' AND deleted_at IS NULL
        ON CONFLICT(document_id) DO UPDATE SET revision=excluded.revision,concepts=excluded.concepts,
        relations=excluded.relations", params![project,id,revision,args["concepts"].to_string(),json!(relations).to_string()])?;
    ensure!(inserted == 1, "REVISION_CONFLICT");
    Ok(
        json!({"document_id":id,"revision":revision,"concepts":concepts.len(),"relations":relations.len()}),
    )
}

fn validate_text(value: &Value, key: &str, max: usize, required: bool) -> Result<()> {
    let valid = if let Some(text) = value[key].as_str() {
        text.chars().count() <= max && (!required || !text.trim().is_empty())
    } else {
        !required && value[key].is_null()
    };
    ensure!(valid, "잘못된 인자: {key}");
    Ok(())
}
