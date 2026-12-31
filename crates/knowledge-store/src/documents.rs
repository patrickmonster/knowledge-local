use super::{ProjectId, ResourceId, check_revision, encode, nonempty, read_json, require_project};
use anyhow::{Context, Result, ensure};
use rusqlite::{Connection, OptionalExtension, Row, TransactionBehavior, params};
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value, json};
use similar::{ChangeTag, TextDiff};
use std::collections::BTreeMap;
use uuid::Uuid;

const SELECT_DOCUMENT: &str = "
    SELECT d.id, d.project_id, d.title, d.body, d.kind, d.status, d.favorite, d.metadata,
           d.revision, d.created_at, d.updated_at, d.deleted_at,
           (SELECT json_group_array(t.tag) FROM (
                SELECT tag FROM document_tags WHERE document_id = d.id ORDER BY tag_key
            ) t) AS tags,
           (SELECT json_group_array(l.target_id) FROM (
                SELECT dl.target_id FROM document_links dl JOIN documents target ON target.id = dl.target_id
                WHERE dl.document_id = d.id AND target.deleted_at IS NULL ORDER BY dl.target_id
            ) l) AS document_links
    FROM documents d";

#[derive(Deserialize, Serialize)]
pub(super) struct Document {
    pub(super) id: String,
    pub(super) project_id: String,
    pub(super) title: String,
    pub(super) body: String,
    pub(super) kind: String,
    pub(super) status: String,
    favorite: bool,
    pub(super) metadata: Map<String, Value>,
    pub(super) revision: i64,
    created_at: String,
    updated_at: String,
    pub(super) deleted_at: Option<String>,
    tags: Vec<String>,
    #[serde(default)]
    document_links: Vec<String>,
}

fn document(row: &Row<'_>) -> rusqlite::Result<Document> {
    Ok(Document {
        id: row.get(0)?,
        project_id: row.get(1)?,
        title: row.get(2)?,
        body: row.get(3)?,
        kind: row.get(4)?,
        status: row.get(5)?,
        favorite: row.get(6)?,
        metadata: read_json(row, 7)?,
        revision: row.get(8)?,
        created_at: row.get(9)?,
        updated_at: row.get(10)?,
        deleted_at: row.get(11)?,
        tags: read_json(row, 12)?,
        document_links: read_json(row, 13)?,
    })
}

pub(super) fn read(connection: &Connection, project_id: &str, id: &str) -> Result<Document> {
    connection
        .query_row(
            &format!("{SELECT_DOCUMENT} WHERE d.project_id = ?1 AND d.id = ?2"),
            params![project_id, id],
            document,
        )
        .optional()?
        .context("문서를 찾을 수 없습니다")
}

pub(super) fn get(connection: &Connection, input: ResourceId) -> Result<Value> {
    encode(read(connection, &input.project_id, &input.id)?)
}

#[derive(Deserialize)]
pub(super) struct ListInput {
    pub(super) project_id: String,
    pub(super) query: Option<String>,
    #[serde(default)]
    trash: bool,
    #[serde(default)]
    pub(super) literal: bool,
    kind: Option<String>,
    tag: Option<String>,
    status: Option<String>,
    author: Option<String>,
    area_id: Option<String>,
    updated_since: Option<String>,
    updated_until: Option<String>,
    #[serde(default)]
    favorite: bool,
    limit: Option<i64>,
    #[serde(default)]
    offset: i64,
}

fn match_query(query: &str) -> String {
    query
        .split(|character: char| !character.is_alphanumeric())
        .filter(|term| !term.is_empty())
        .take(32)
        .map(|term| format!("\"{term}\"*"))
        .collect::<Vec<_>>()
        .join(" AND ")
}

pub(super) fn list(connection: &Connection, input: ListInput) -> Result<Value> {
    encode(query(connection, input)?)
}

pub(super) fn query(connection: &Connection, input: ListInput) -> Result<Vec<Document>> {
    require_project(connection, &input.project_id)?;
    let query = input.query.as_deref().unwrap_or_default().trim();
    let terms = if input.literal || input.trash {
        String::new()
    } else {
        match_query(query)
    };
    let filter = "
        WHERE d.project_id = :project AND (d.deleted_at IS NOT NULL) = :trash
          AND (:kind IS NULL OR d.kind = :kind)
          AND (:status IS NULL OR d.status = :status)
          AND (:author IS NULL OR d.metadata ->> '$.author' = :author)
          AND (:area IS NULL OR coalesce(d.metadata ->> '$.area_id', '') = :area)
          AND (:since IS NULL OR date(d.updated_at, 'localtime') >= date(:since))
          AND (:until IS NULL OR date(d.updated_at, 'localtime') <= date(:until))
          AND (:favorite = 0 OR d.favorite = 1)
          AND (:tag IS NULL OR EXISTS (
              SELECT 1 FROM document_tags WHERE document_id = d.id AND tag_key = :tag
          ))";
    let literal = "
        (:query = '' OR instr(lower(d.title), lower(:query)) > 0
                     OR instr(lower(d.body), lower(:query)) > 0
                     OR instr(lower(d.tags_text), lower(:query)) > 0)";
    let recent = "d.favorite DESC, d.updated_at DESC, d.id";
    let sql = if terms.is_empty() {
        format!(
            "{SELECT_DOCUMENT} {filter} AND {literal}
                 ORDER BY {recent} LIMIT :limit OFFSET :offset"
        )
    } else {
        format!(
            "WITH hits AS MATERIALIZED (
                     SELECT s.rowid AS document_row, bm25(document_search, 5.0, 1.0, 2.0) AS score
                     FROM document_search s JOIN documents active ON active.rowid = s.rowid
                     WHERE document_search MATCH :terms AND active.project_id = :project
                 )
                 {SELECT_DOCUMENT} LEFT JOIN hits h ON h.document_row = d.rowid
                 {filter} AND (h.score IS NOT NULL OR {literal})
                 ORDER BY h.score IS NULL, h.score, {recent} LIMIT :limit OFFSET :offset"
        )
    };

    let mut statement = connection.prepare(&sql)?;
    let tag = input.tag.map(|tag| tag.trim().to_lowercase());
    let limit = input.limit.unwrap_or(200).clamp(1, 1_000);
    let offset = input.offset.max(0);
    let mut arguments: Vec<(&str, &dyn rusqlite::ToSql)> = vec![
        (":project", &input.project_id),
        (":trash", &input.trash),
        (":kind", &input.kind),
        (":status", &input.status),
        (":author", &input.author),
        (":area", &input.area_id),
        (":since", &input.updated_since),
        (":until", &input.updated_until),
        (":favorite", &input.favorite),
        (":tag", &tag),
        (":query", &query),
        (":limit", &limit),
        (":offset", &offset),
    ];
    if !terms.is_empty() {
        arguments.push((":terms", &terms));
    }
    let documents = statement
        .query_map(arguments.as_slice(), document)?
        .collect::<rusqlite::Result<Vec<_>>>()?;
    Ok(documents)
}

#[derive(Deserialize)]
pub(super) struct SaveInput {
    project_id: String,
    id: Option<String>,
    title: String,
    #[serde(alias = "content")]
    body: String,
    kind: Option<String>,
    status: Option<String>,
    favorite: Option<bool>,
    metadata: Option<Map<String, Value>>,
    reason: Option<String>,
    tags: Option<Vec<String>>,
    #[serde(alias = "expected_revision")]
    revision: Option<i64>,
}

fn document_status(value: &str) -> Result<&str> {
    ensure!(
        matches!(value, "draft" | "active" | "deprecated" | "archived"),
        "문서 상태가 올바르지 않습니다"
    );
    Ok(value)
}

pub(super) fn normalized_tags(tags: &[String]) -> BTreeMap<String, String> {
    tags.iter()
        .map(|tag| tag.trim())
        .filter(|tag| !tag.is_empty())
        .map(|tag| (tag.to_lowercase(), tag.to_owned()))
        .collect()
}

pub(super) fn save(connection: &mut Connection, input: SaveInput) -> Result<Value> {
    let tx = connection.transaction_with_behavior(TransactionBehavior::Immediate)?;
    let document = write(&tx, input)?;
    let mut saved = encode(&document)?;
    if document.kind == "decision" {
        saved["similar_decisions"] = super::knowledge::similar_decisions(
            &tx,
            &document.project_id,
            &document.id,
            &document.title,
            &document.body,
            &document.metadata,
        )?;
    }
    tx.commit()?;
    Ok(saved)
}

pub(super) fn write(connection: &Connection, input: SaveInput) -> Result<Document> {
    require_project(connection, &input.project_id)?;
    let title = nonempty(&input.title, "문서 제목")?;
    let existing = input
        .id
        .as_deref()
        .map(|id| read(connection, &input.project_id, id))
        .transpose()?;
    let body = input.body;
    if let Some(existing) = &existing {
        ensure!(
            existing.deleted_at.is_none(),
            "휴지통에서 문서를 복원한 뒤 수정할 수 있습니다"
        );
        check_revision(input.revision, existing.revision)?;
    }
    let kind = nonempty(
        input
            .kind
            .as_deref()
            .or(existing.as_ref().map(|doc| doc.kind.as_str()))
            .unwrap_or("note"),
        "문서 종류",
    )?;
    let status = document_status(
        input
            .status
            .as_deref()
            .or(existing.as_ref().map(|doc| doc.status.as_str()))
            .unwrap_or("active"),
    )?;
    let favorite = input
        .favorite
        .unwrap_or_else(|| existing.as_ref().is_some_and(|doc| doc.favorite));
    let tags = normalized_tags(
        input
            .tags
            .as_deref()
            .or(existing.as_ref().map(|doc| doc.tags.as_slice()))
            .unwrap_or_default(),
    );
    let metadata = input
        .metadata
        .as_ref()
        .or(existing.as_ref().map(|doc| &doc.metadata))
        .cloned()
        .unwrap_or_default();

    if let Some(ref existing) = existing {
        let existing_tags = normalized_tags(&existing.tags);
        if existing.title == title
            && existing.body == body
            && existing.kind == kind
            && existing.status == status
            && existing.favorite == favorite
            && existing_tags == tags
            && existing.metadata == metadata
        {
            return read(connection, &input.project_id, &existing.id);
        }
    }

    let id = input.id.unwrap_or_else(|| Uuid::new_v4().to_string());
    let metadata = serde_json::to_string(&metadata)?;
    let tags_text = tags.values().cloned().collect::<Vec<_>>().join(" ");
    let values = params![
        id,
        input.project_id,
        title,
        title.to_lowercase(),
        body,
        kind,
        status,
        favorite,
        metadata,
        tags_text
    ];
    if existing.is_some() {
        connection.execute(
            "UPDATE documents SET title = ?3, title_key = ?4, body = ?5, kind = ?6, status = ?7,
                    favorite = ?8, metadata = ?9, tags_text = ?10, revision = revision + 1,
                    updated_at = strftime('%Y-%m-%dT%H:%M:%fZ', 'now')
             WHERE id = ?1 AND project_id = ?2",
            values,
        )?;
    } else {
        connection.execute(
            "INSERT INTO documents (id, project_id, title, title_key, body, kind, status, favorite, metadata, tags_text, revision)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, 1)", values,
        )?;
    }
    index_relations(connection, &id, &body, tags)?;
    let saved = read(connection, &input.project_id, &id)?;
    let action = if existing.is_some() {
        "update"
    } else {
        "create"
    };
    let action = input
        .reason
        .as_deref()
        .map(str::trim)
        .filter(|reason| !reason.is_empty())
        .map_or_else(|| action.to_owned(), |reason| format!("{action}: {reason}"));
    snapshot(connection, &saved, &action)?;
    Ok(saved)
}

pub(super) fn index_relations(
    connection: &Connection,
    id: &str,
    body: &str,
    tags: BTreeMap<String, String>,
) -> Result<()> {
    connection.execute("DELETE FROM document_tags WHERE document_id = ?1", [id])?;
    let mut tag_statement = connection.prepare_cached(
        "INSERT INTO document_tags (document_id, tag_key, tag) VALUES (?1, ?2, ?3)",
    )?;
    for (key, tag) in tags {
        tag_statement.execute(params![id, key, tag])?;
    }
    index_mentions(connection, id, body)
}

const INSERT_MENTION: &str =
    "INSERT INTO document_mentions (document_id, target_key, label) VALUES (?1, ?2, ?3)
     ON CONFLICT (document_id, target_key) DO NOTHING";

fn index_mentions(connection: &Connection, id: &str, body: &str) -> Result<()> {
    connection.execute("DELETE FROM document_mentions WHERE document_id = ?1", [id])?;
    let mut statement = connection.prepare_cached(INSERT_MENTION)?;
    add_mentions(&mut statement, id, body)
}

fn add_mentions(statement: &mut rusqlite::Statement<'_>, id: &str, body: &str) -> Result<()> {
    for label in super::wiki::targets(body) {
        statement.execute(params![id, label.to_lowercase(), label])?;
    }
    Ok(())
}

pub(super) fn rebuild_mentions(connection: &Connection) -> Result<()> {
    let mut select = connection.prepare("SELECT id, body FROM documents")?;
    let mut insert = connection.prepare_cached(INSERT_MENTION)?;
    let mut rows = select.query([])?;
    while let Some(row) = rows.next()? {
        let id: String = row.get(0)?;
        let body: String = row.get(1)?;
        add_mentions(&mut insert, &id, &body)?;
    }
    Ok(())
}

pub(super) fn snapshot(connection: &Connection, document: &Document, action: &str) -> Result<()> {
    connection.execute(
        "INSERT INTO document_versions (document_id, revision, snapshot, action)
         VALUES (?1, ?2, ?3, ?4)",
        params![
            document.id,
            document.revision,
            serde_json::to_string(document)?,
            action
        ],
    )?;
    Ok(())
}

pub(super) fn set_deleted(
    connection: &mut Connection,
    input: ResourceId,
    deleted: bool,
) -> Result<Value> {
    let tx = connection.transaction_with_behavior(TransactionBehavior::Immediate)?;
    let current = read(&tx, &input.project_id, &input.id)?;
    check_revision(input.revision, current.revision)?;
    if current.deleted_at.is_some() == deleted {
        return encode(current);
    }
    tx.execute(
        "UPDATE documents SET deleted_at = CASE WHEN ?2 THEN strftime('%Y-%m-%dT%H:%M:%fZ', 'now') END,
                revision = revision + 1, updated_at = strftime('%Y-%m-%dT%H:%M:%fZ', 'now') WHERE id = ?1",
        params![input.id, deleted],
    )?;
    let saved = read(&tx, &input.project_id, &input.id)?;
    snapshot(&tx, &saved, if deleted { "delete" } else { "restore" })?;
    tx.commit()?;
    encode(saved)
}

/// 휴지통에 있는 문서만 이력과 함께 영구 삭제한다.
pub(super) fn purge(connection: &mut Connection, input: ResourceId) -> Result<Value> {
    let tx = connection.transaction_with_behavior(TransactionBehavior::Immediate)?;
    let current = read(&tx, &input.project_id, &input.id)?;
    check_revision(input.revision, current.revision)?;
    ensure!(
        current.deleted_at.is_some(),
        "휴지통에 있는 문서만 영구 삭제할 수 있습니다"
    );
    tx.execute("DELETE FROM documents WHERE id = ?1", [&input.id])?;
    tx.commit()?;
    Ok(json!({"deleted": true}))
}

pub(super) fn archive(connection: &mut Connection, input: ResourceId) -> Result<Value> {
    let tx = connection.transaction_with_behavior(TransactionBehavior::Immediate)?;
    let current = read(&tx, &input.project_id, &input.id)?;
    let saved = write(
        &tx,
        SaveInput {
            project_id: current.project_id,
            id: Some(current.id),
            title: current.title,
            body: current.body,
            status: Some("archived".into()),
            revision: input.revision,
            kind: None,
            tags: None,
            favorite: None,
            metadata: None,
            reason: None,
        },
    )?;
    tx.commit()?;
    encode(saved)
}

#[derive(Serialize)]
struct Version {
    #[serde(flatten)]
    document: Document,
    action: String,
}

pub(super) fn history(connection: &Connection, input: ResourceId) -> Result<Value> {
    let mut statement = connection.prepare(
        "SELECT v.snapshot, v.action FROM document_versions v
         JOIN documents d ON d.id = v.document_id
         WHERE d.project_id = ?1 AND d.id = ?2 ORDER BY v.revision DESC",
    )?;
    let versions = statement
        .query_map(params![input.project_id, input.id], |row| {
            Ok(Version {
                document: read_json(row, 0)?,
                action: row.get(1)?,
            })
        })?
        .collect::<rusqlite::Result<Vec<_>>>()?;
    ensure!(!versions.is_empty(), "문서를 찾을 수 없습니다");
    encode(versions)
}

fn version(connection: &Connection, project_id: &str, id: &str, revision: i64) -> Result<Document> {
    connection
        .query_row(
            "SELECT v.snapshot FROM document_versions v JOIN documents d ON d.id = v.document_id
         WHERE d.project_id = ?1 AND d.id = ?2 AND v.revision = ?3",
            params![project_id, id, revision],
            |row| read_json(row, 0),
        )
        .optional()?
        .context("요청한 문서 버전을 찾을 수 없습니다")
}

#[derive(Deserialize)]
pub(super) struct RestoreInput {
    project_id: String,
    #[serde(alias = "document_id", alias = "source_id")]
    id: String,
    revision: i64,
    expected_revision: Option<i64>,
}

pub(super) fn restore_version(connection: &mut Connection, input: RestoreInput) -> Result<Value> {
    let tx = connection.transaction_with_behavior(TransactionBehavior::Immediate)?;
    let current = read(&tx, &input.project_id, &input.id)?;
    check_revision(input.expected_revision, current.revision)?;
    if current.revision == input.revision && current.deleted_at.is_none() {
        return encode(current);
    }
    let restored = version(&tx, &input.project_id, &input.id, input.revision)?;
    let tags = normalized_tags(&restored.tags);
    let tags_text = tags.values().cloned().collect::<Vec<_>>().join(" ");
    tx.execute(
        "UPDATE documents SET title = ?2, title_key = ?3, body = ?4, kind = ?5, status = ?6,
                favorite = ?7, metadata = ?8, tags_text = ?9, deleted_at = NULL, revision = revision + 1,
                updated_at = strftime('%Y-%m-%dT%H:%M:%fZ', 'now')
         WHERE id = ?1",
        params![input.id, restored.title, restored.title.to_lowercase(), restored.body, restored.kind,
                restored.status, restored.favorite, serde_json::to_string(&restored.metadata)?, tags_text],
    )?;
    index_relations(&tx, &input.id, &restored.body, tags)?;
    let saved = read(&tx, &input.project_id, &input.id)?;
    snapshot(&tx, &saved, "restore_version")?;
    tx.commit()?;
    encode(saved)
}

#[derive(Deserialize)]
pub(super) struct DiffInput {
    project_id: String,
    #[serde(alias = "document_id", alias = "source_id")]
    id: String,
    from_revision: i64,
    to_revision: i64,
}

pub(super) fn diff(connection: &Connection, input: DiffInput) -> Result<Value> {
    let from = version(
        connection,
        &input.project_id,
        &input.id,
        input.from_revision,
    )?;
    let to = version(connection, &input.project_id, &input.id, input.to_revision)?;
    let diff = TextDiff::from_lines(&from.body, &to.body);
    let changes: Vec<_> = diff.iter_all_changes().map(|change| {
        let kind = match change.tag() {
            ChangeTag::Delete => "delete",
            ChangeTag::Insert => "insert",
            ChangeTag::Equal => "equal",
        };
        json!({"kind": kind, "text": change.value(), "old_line": change.old_index().map(|i| i + 1),
               "new_line": change.new_index().map(|i| i + 1)})
    }).collect();
    Ok(json!({"from": from, "to": to, "changes": changes}))
}

pub(super) fn list_tags(connection: &Connection, input: ProjectId) -> Result<Value> {
    require_project(connection, &input.project_id)?;
    let mut statement = connection.prepare(
        "SELECT min(t.tag), count(*) FROM document_tags t JOIN documents d ON d.id = t.document_id
         WHERE d.project_id = ?1 AND d.deleted_at IS NULL
         GROUP BY t.tag_key ORDER BY t.tag_key",
    )?;
    let tags = statement
        .query_map([input.project_id], |row| {
            Ok(json!({"tag": row.get::<_, String>(0)?, "count": row.get::<_, i64>(1)?}))
        })?
        .collect::<rusqlite::Result<Vec<_>>>()?;
    encode(tags)
}

pub(super) const WIKI_TARGETS: &str = "
    WITH wiki_targets AS (
        SELECT m.document_id AS source, m.target_key, m.label,
               count(target.id) FILTER (WHERE target.deleted_at IS NULL) AS active_count,
               min(target.id) FILTER (WHERE target.deleted_at IS NULL) AS active_id,
               count(target.id) FILTER (WHERE target.deleted_at IS NOT NULL) AS deleted_count,
               min(target.id) FILTER (WHERE target.deleted_at IS NOT NULL) AS deleted_id
        FROM document_mentions m
        JOIN documents original ON original.id = m.document_id
        LEFT JOIN documents target ON target.project_id = original.project_id
                                  AND target.title_key = m.target_key
        WHERE original.project_id = ?1 AND original.deleted_at IS NULL
        GROUP BY m.document_id, m.target_key
    )";

const RELATIONS: &str = "
    , relations AS (
        SELECT document_id AS source, target_id AS target FROM document_links
        UNION
        SELECT source, active_id AS target FROM wiki_targets
        WHERE active_count = 1 AND active_id <> source
    )";

pub(super) fn links(connection: &Connection, input: ResourceId) -> Result<Value> {
    let current = read(connection, &input.project_id, &input.id)?;
    if current.deleted_at.is_some() {
        return Ok(
            json!({"links": [], "backlinks": [], "unresolved": [], "explicit_link_ids": []}),
        );
    }
    let related = |lookup: &str, result: &str| -> Result<Vec<Document>> {
        let query = format!(
            "{WIKI_TARGETS} {RELATIONS} {SELECT_DOCUMENT} WHERE d.project_id = ?1 AND d.deleted_at IS NULL
             AND d.id IN (SELECT {result} FROM relations WHERE {lookup} = ?2)
             ORDER BY d.title_key, d.id"
        );
        let mut statement = connection.prepare(&query)?;
        Ok(statement
            .query_map(params![input.project_id, input.id], document)?
            .collect::<rusqlite::Result<_>>()?)
    };
    let mut statement = connection.prepare(&format!(
        "{WIKI_TARGETS}
         SELECT label FROM wiki_targets WHERE source = ?2 AND active_count <> 1 ORDER BY target_key"
    ))?;
    let unresolved = statement
        .query_map(params![input.project_id, input.id], |row| {
            row.get::<_, String>(0)
        })?
        .collect::<rusqlite::Result<Vec<_>>>()?;
    Ok(json!({
        "links": related("source", "target")?, "backlinks": related("target", "source")?,
        "unresolved": unresolved, "explicit_link_ids": current.document_links,
        "relations": super::knowledge::relations(connection, &input.id)?
    }))
}

#[derive(Deserialize)]
pub(super) struct LinkInput {
    project_id: String,
    #[serde(alias = "document_id", alias = "source_id")]
    id: String,
    target_id: String,
    relation: Option<String>,
}

pub(super) fn set_link(connection: &mut Connection, input: LinkInput, link: bool) -> Result<Value> {
    ensure!(
        input.id != input.target_id,
        "문서를 자기 자신과 연결할 수 없습니다"
    );
    let tx = connection.transaction_with_behavior(TransactionBehavior::Immediate)?;
    let source = read(&tx, &input.project_id, &input.id)?;
    let target = read(&tx, &input.project_id, &input.target_id)?;
    if link {
        ensure!(
            source.deleted_at.is_none() && target.deleted_at.is_none(),
            "휴지통에 있는 문서는 연결할 수 없습니다"
        );
        let relation = input.relation.as_deref().unwrap_or("related");
        super::knowledge::validate_relation(&tx, &source, &target, relation)?;
        tx.execute(
            "INSERT INTO document_links (document_id, target_id, relation) VALUES (?1, ?2, ?3)
             ON CONFLICT (document_id, target_id) DO UPDATE SET relation = excluded.relation
             WHERE ?4",
            params![
                input.id,
                input.target_id,
                relation,
                input.relation.is_some()
            ],
        )?;
    } else {
        tx.execute(
            "DELETE FROM document_links WHERE document_id = ?1 AND target_id = ?2",
            params![input.id, input.target_id],
        )?;
    }
    let related = links(
        &tx,
        ResourceId {
            project_id: input.project_id,
            id: input.id,
            revision: None,
        },
    )?;
    tx.commit()?;
    Ok(related)
}

pub(super) fn related_for_task(
    connection: &Connection,
    project_id: &str,
    task: &str,
    limit: i64,
) -> Result<Vec<Document>> {
    task_documents(connection, project_id, task, limit, false)
}

pub(super) fn task_documents(
    connection: &Connection,
    project_id: &str,
    task: &str,
    limit: i64,
    upstream: bool,
) -> Result<Vec<Document>> {
    let terms: Vec<_> = task
        .split(|character: char| !character.is_alphanumeric())
        .filter(|term| {
            if term.is_ascii() {
                term.len() > 2
            } else {
                term.chars().count() > 1
            }
        })
        .take(16)
        .map(|term| format!("\"{term}\"*"))
        .collect();
    // Apply the lifecycle filter before ranking so stale versions cannot crowd out active ones.
    let current = "d.project_id = ?1 AND d.deleted_at IS NULL AND d.status = 'active'
        AND NOT EXISTS (SELECT 1 FROM document_links l JOIN documents replacement
            ON replacement.id=l.document_id WHERE l.target_id=d.id AND l.relation='supersedes'
            AND replacement.project_id=d.project_id AND replacement.status='active'
            AND replacement.deleted_at IS NULL)";
    let mut results = Vec::new();
    if upstream {
        let mut standards = connection.prepare(&format!(
            "{SELECT_DOCUMENT} WHERE {current} AND d.kind <> 'history'
            AND (d.kind IN ('architecture','specification','policy','design')
                 OR EXISTS (SELECT 1 FROM document_tags WHERE document_id=d.id
                   AND tag_key IN ('공통설계','공통정책','공통 설계','공통 정책','shared-design','shared-policy')))
            ORDER BY d.favorite DESC,d.updated_at DESC,d.id LIMIT ?2"
        ))?;
        results = standards
            .query_map(params![project_id, limit], document)?
            .collect::<rusqlite::Result<Vec<_>>>()?;
    }
    if !terms.is_empty() {
        let mut statement = connection.prepare(&format!(
            "{SELECT_DOCUMENT} JOIN document_search s ON s.rowid = d.rowid
             WHERE {current} AND document_search MATCH ?2 AND (NOT ?4 OR d.kind <> 'history')
             ORDER BY bm25(document_search, 5.0, 1.0, 2.0), d.updated_at DESC, d.id
             LIMIT ?3"
        ))?;
        let mut matched = statement
            .query_map(
                params![project_id, terms.join(" OR "), limit, upstream],
                document,
            )?
            .collect::<rusqlite::Result<Vec<_>>>()?;
        // Keep room for query-specific material among the shared standards.
        if !results.is_empty() {
            matched.retain(|doc| !results.iter().any(|standard| standard.id == doc.id));
            let tail = results.split_off(results.len().min(2));
            matched.extend(tail);
        }
        results.extend(matched);
    }
    results.truncate(limit as usize);
    Ok(results)
}

pub(super) fn write_task_history(
    connection: &Connection,
    project_id: &str,
    task_id: &str,
    session_id: &str,
    title: &str,
    body: &str,
    previous_id: Option<&str>,
) -> Result<String> {
    let previous = previous_id
        .and_then(|id| read(connection, project_id, id).ok())
        .filter(|doc| {
            doc.deleted_at.is_none()
                && doc.metadata.get("task_id").and_then(Value::as_str) == Some(task_id)
        });
    let mut metadata = previous
        .as_ref()
        .map(|doc| doc.metadata.clone())
        .unwrap_or_default();
    metadata.insert("task_id".into(), json!(task_id));
    metadata.insert("task_session_id".into(), json!(session_id));
    let saved = write(
        connection,
        SaveInput {
            project_id: project_id.into(),
            id: previous.as_ref().map(|doc| doc.id.clone()),
            title: title.into(),
            body: body.into(),
            kind: Some("history".into()),
            status: None,
            favorite: None,
            metadata: Some(metadata),
            reason: None,
            tags: None,
            revision: previous.map(|doc| doc.revision),
        },
    )?;
    Ok(saved.id)
}
