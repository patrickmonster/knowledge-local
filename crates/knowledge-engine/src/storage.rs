use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;
use std::time::Duration;

use anyhow::{Result, ensure};
use rusqlite::{Connection, OptionalExtension, Transaction, params};

use crate::model::{Chunk, Source};

const SCHEMA: &str = "
  CREATE TABLE IF NOT EXISTS roots (
    project_id TEXT PRIMARY KEY,
    path TEXT NOT NULL,
    indexed_at INTEGER,
    changed_files INTEGER NOT NULL DEFAULT 0,
    removed_files INTEGER NOT NULL DEFAULT 0,
    skipped_files INTEGER NOT NULL DEFAULT 0,
    changed_documents INTEGER NOT NULL DEFAULT 0,
    removed_documents INTEGER NOT NULL DEFAULT 0
  );
  CREATE TABLE IF NOT EXISTS sources (
    project_id TEXT NOT NULL REFERENCES roots(project_id) ON DELETE CASCADE,
    source_key TEXT NOT NULL,
    scope TEXT NOT NULL,
    content_hash TEXT NOT NULL,
    payload TEXT NOT NULL,
    PRIMARY KEY (project_id, scope, source_key)
  ) WITHOUT ROWID, STRICT;
  CREATE TABLE IF NOT EXISTS chunks (
    seq INTEGER PRIMARY KEY,
    project_id TEXT NOT NULL,
    source_scope TEXT NOT NULL,
    source_key TEXT NOT NULL,
    scope TEXT NOT NULL,
    node_id TEXT NOT NULL,
    chunk_id TEXT NOT NULL,
    line INTEGER NOT NULL,
    payload TEXT NOT NULL,
    FOREIGN KEY (project_id, source_scope, source_key)
      REFERENCES sources(project_id, scope, source_key) ON DELETE CASCADE,
    UNIQUE (project_id, chunk_id)
  ) STRICT;
  CREATE INDEX IF NOT EXISTS chunks_scope ON chunks(project_id, scope, source_key, line, chunk_id);
  CREATE INDEX IF NOT EXISTS chunks_source ON chunks(project_id, source_scope, source_key);
  CREATE INDEX IF NOT EXISTS chunks_node ON chunks(project_id, node_id, line);
  CREATE VIRTUAL TABLE IF NOT EXISTS chunk_fts USING fts5(
    title, path, terms, tokenize = 'unicode61 remove_diacritics 2'
  );
  CREATE TRIGGER IF NOT EXISTS chunks_delete AFTER DELETE ON chunks BEGIN
    DELETE FROM chunk_fts WHERE rowid = OLD.seq;
  END;
  PRAGMA user_version = 1;
";

pub(crate) fn open(dir: &Path) -> Result<Connection> {
    let conn = Connection::open(crate::Engine::database_path(dir))?;
    conn.busy_timeout(Duration::from_secs(5))?;
    conn.execute_batch("PRAGMA journal_mode=WAL; PRAGMA foreign_keys=ON;")?;
    let version = conn.query_row("PRAGMA user_version", [], |row| row.get::<_, u32>(0))?;
    ensure!(version <= 1, "현재 앱에서 읽을 수 없는 색인 버전입니다");
    if version == 0 {
        let tx = conn.unchecked_transaction()?;
        tx.execute_batch(SCHEMA)?;
        tx.commit()?;
    }
    conn.execute_batch("CREATE INDEX IF NOT EXISTS chunks_cursor ON chunks(project_id,seq)")?;
    Ok(conn)
}

pub(crate) fn hashes(
    tx: &Transaction<'_>,
    project: &str,
    scope: &str,
) -> Result<BTreeMap<String, String>> {
    let mut query = tx.prepare_cached(
        "SELECT source_key, content_hash FROM sources WHERE project_id = ?1 AND scope = ?2",
    )?;
    let rows = query.query_map(params![project, scope], |row| {
        Ok((row.get(0)?, row.get(1)?))
    })?;
    Ok(rows.collect::<rusqlite::Result<_>>()?)
}

pub(crate) fn put(
    tx: &Transaction<'_>,
    project: &str,
    scope: &str,
    key: &str,
    hash: &str,
    source: &Source,
    tags: &[String],
) -> Result<()> {
    tx.execute(
        "DELETE FROM chunks WHERE project_id = ?1 AND source_scope = ?2 AND source_key = ?3",
        params![project, scope, key],
    )?;
    tx.execute(
        "INSERT INTO sources(project_id, scope, source_key, content_hash, payload) VALUES(?1, ?2, ?3, ?4, ?5)
         ON CONFLICT(project_id, scope, source_key) DO UPDATE SET content_hash = excluded.content_hash, payload = excluded.payload",
        params![project, scope, key, hash, serde_json::to_string(source)?],
    )?;
    let mut chunk_insert = tx.prepare_cached(
        "INSERT OR IGNORE INTO chunks(project_id, source_scope, source_key, scope, node_id, chunk_id, line, payload)
         VALUES(?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8)"
    )?;
    let mut fts_insert = tx.prepare_cached(
        "INSERT INTO chunk_fts(rowid, title, path, terms) VALUES(?1, ?2, ?3, ?4)",
    )?;
    for chunk in &source.chunks {
        let changed = chunk_insert.execute(params![
            project,
            scope,
            key,
            chunk.scope,
            chunk.node_id,
            chunk.id,
            chunk.line as i64,
            serde_json::to_string(chunk)?,
        ])?;
        if changed != 0 {
            let title = keywords(&chunk.title).join(" ");
            let path = keywords(chunk.path.as_deref().unwrap_or("")).join(" ");
            let mut terms = keywords(&chunk.body);
            for tag in tags {
                terms.extend(keywords(tag));
            }
            fts_insert.execute(params![
                tx.last_insert_rowid(),
                title,
                path,
                terms.join(" ")
            ])?;
        }
    }
    Ok(())
}

pub(crate) fn remove_missing(
    tx: &Transaction<'_>,
    project: &str,
    scope: &str,
    missing: BTreeMap<String, String>,
) -> Result<usize> {
    let mut delete = tx.prepare_cached(
        "DELETE FROM sources WHERE project_id = ?1 AND scope = ?2 AND source_key = ?3",
    )?;
    for path in missing.keys() {
        delete.execute(params![project, scope, path])?;
    }
    Ok(missing.len())
}

pub(crate) fn load(conn: &Connection, project: &str, imported: bool) -> Result<Vec<Source>> {
    let mut query = conn.prepare_cached(
        "SELECT payload FROM sources WHERE project_id = ?1 AND (scope = 'graphify') = ?2 ORDER BY scope, source_key",
    )?;
    let rows = query.query_map(params![project, imported], |row| row.get::<_, String>(0))?;
    let mut result = Vec::new();
    for row in rows {
        result.push(serde_json::from_str(&row?)?);
    }
    Ok(result)
}

pub(crate) fn list_chunks(
    conn: &Connection,
    project: &str,
    scope: Option<&str>,
    node: Option<&str>,
    offset: usize,
    limit: usize,
) -> Result<Vec<Chunk>> {
    let mut query = conn.prepare_cached(
        "SELECT payload FROM chunks WHERE project_id = ?1 AND (?2 IS NULL OR scope = ?2)
         AND (?3 IS NULL OR node_id = ?3) ORDER BY source_key, line, chunk_id LIMIT ?4 OFFSET ?5",
    )?;
    let rows = query.query_map(
        params![project, scope, node, limit as i64, offset as i64],
        |row| row.get::<_, String>(0),
    )?;
    let result = rows
        .map(|row| Ok(serde_json::from_str(&row?)?))
        .collect::<Result<_>>()?;
    Ok(result)
}

pub(crate) fn file_chunks(
    conn: &Connection,
    project: &str,
    path: &str,
    line: i64,
    limit: usize,
) -> Result<Vec<Chunk>> {
    let mut query = conn.prepare_cached(
        "SELECT payload FROM chunks
         WHERE project_id = ?1 AND source_scope = 'file' AND source_key = ?2
         ORDER BY max(0, line - ?3, ?3 - json_extract(payload, '$.end_line')),
                  json_extract(payload, '$.end_line') - line, line LIMIT ?4",
    )?;
    let rows = query.query_map(params![project, path, line, limit as i64], |row| {
        row.get::<_, String>(0)
    })?;
    rows.map(|row| Ok(serde_json::from_str(&row?)?)).collect()
}

pub(crate) fn chunk_node(
    conn: &Connection,
    project: &str,
    chunk_id: &str,
) -> Result<Option<String>> {
    Ok(conn
        .query_row(
            "SELECT node_id FROM chunks WHERE project_id = ?1 AND chunk_id = ?2",
            params![project, chunk_id],
            |row| row.get(0),
        )
        .optional()?)
}

pub(crate) fn search(
    conn: &Connection,
    project: &str,
    scope: Option<&str>,
    query: &str,
    limit: usize,
) -> Result<Vec<(Chunk, f64)>> {
    let terms: BTreeSet<_> = keywords(query).into_iter().take(48).collect();
    if terms.is_empty() {
        return Ok(Vec::new());
    }
    let expression = terms
        .iter()
        .filter(|term| !term.is_empty())
        .map(|term| format!("\"{term}\""))
        .collect::<Vec<_>>()
        .join(" OR ");
    let mut query_stmt = conn.prepare_cached(
        "SELECT chunks.payload, bm25(chunk_fts, 7.0, 3.0, 1.0) AS rank
         FROM chunk_fts JOIN chunks ON chunks.seq = chunk_fts.rowid
         WHERE chunk_fts MATCH ?1 AND chunks.project_id = ?2 AND (?3 IS NULL OR chunks.scope = ?3)
         ORDER BY rank, chunks.chunk_id LIMIT ?4",
    )?;
    let rows = query_stmt.query_map(params![expression, project, scope, limit as i64], |row| {
        Ok((row.get::<_, String>(0)?, row.get::<_, f64>(1)?))
    })?;
    let exact = query.trim().to_lowercase();
    let mut ranked = Vec::new();
    for row in rows {
        let (payload, bm25) = row?;
        let chunk: Chunk = serde_json::from_str(&payload)?;
        let exact_title = chunk.title.to_lowercase() == exact;
        let exact_path = chunk
            .path
            .as_deref()
            .is_some_and(|path| path.to_lowercase() == exact);
        let exact_body = chunk.body.to_lowercase().contains(&exact);
        let score = -bm25
            + 4.0 * f64::from(exact_title)
            + 3.0 * f64::from(exact_path)
            + f64::from(exact_body);
        ranked.push((chunk, score));
    }
    ranked.sort_by(|(left, a), (right, b)| b.total_cmp(a).then_with(|| left.id.cmp(&right.id)));
    Ok(ranked)
}

fn keywords(text: &str) -> Vec<String> {
    let mut words = Vec::new();
    for word in text
        .split(|ch: char| !ch.is_alphanumeric())
        .filter(|word| !word.is_empty())
    {
        let lowered = word.to_lowercase();
        if lowered.len() < 256 {
            words.push(lowered);
        }
        if word.chars().any(is_cjk) {
            let mut previous = None;
            for ch in word.chars() {
                if let Some(prev) = previous.filter(|_| is_cjk(ch)) {
                    words.push(format!("{prev}{ch}"));
                }
                previous = is_cjk(ch).then_some(ch);
            }
        }
        let mut boundary = 0;
        let mut was_lower = false;
        for (offset, ch) in word.char_indices() {
            if was_lower && ch.is_uppercase() {
                words.push(word[boundary..offset].to_lowercase());
                boundary = offset;
            }
            was_lower = ch.is_lowercase();
        }
        if boundary > 0 {
            words.push(word[boundary..].to_lowercase());
        }
    }
    words
}

fn is_cjk(ch: char) -> bool {
    matches!(ch, '\u{1100}'..='\u{11ff}' | '\u{3040}'..='\u{30ff}' | '\u{3400}'..='\u{9fff}' | '\u{ac00}'..='\u{d7af}')
}
