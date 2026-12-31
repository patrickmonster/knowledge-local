mod history;
use super::{
    ProjectId, documents, encode, entries as stored_entries, nonempty, projects, require_project,
    tasks,
};
use anyhow::{Context, Result, ensure};
use regex::Regex;
use rusqlite::{Connection, OptionalExtension, Row, TransactionBehavior, params};
use serde::{Deserialize, Serialize, de::DeserializeOwned};
use serde_json::{Map, Value, json};
use std::{
    collections::{BTreeMap, BTreeSet},
    path::Path,
    sync::LazyLock,
};
use uuid::Uuid;

const FORMAT: &str = "knowledge-project";
const VERSION: u32 = 1;
fn default_relation() -> String {
    "related".to_owned()
}

#[derive(Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Bundle {
    format: String,
    version: u32,
    documents: Vec<Record<DocumentRevision>>,
    entries: Vec<Record<EntryRevision>>,
    links: Vec<Link>,
    task_runs: Vec<TaskRun>,
    #[serde(default)]
    history: history::History,
}

#[derive(Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct Record<T> {
    source_id: String,
    versions: Vec<T>,
}

#[derive(Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct DocumentRevision {
    revision: i64,
    action: String,
    title: String,
    body: String,
    kind: String,
    status: String,
    favorite: bool,
    metadata: Map<String, Value>,
    tags: Vec<String>,
    created_at: String,
    updated_at: String,
    deleted_at: Option<String>,
}

#[derive(Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct EntryRevision {
    revision: i64,
    kind: String,
    title: String,
    body: String,
    status: String,
    metadata: Map<String, Value>,
    created_at: String,
    updated_at: String,
}

#[derive(Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct Link {
    source_id: String,
    target_id: String,
    #[serde(default = "default_relation")]
    relation: String,
}

#[derive(Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct TaskRun {
    source_id: String,
    todo_id: Option<String>,
    started_at: String,
    finished_at: Option<String>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct ImportInput {
    project_id: String,
    data: Value,
    #[serde(default)]
    merge: bool,
    #[serde(default)]
    preview: bool,
    expected: Option<Value>,
}

pub(super) struct PortableText {
    paths: Vec<String>,
}

static CREDENTIAL: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(concat!(
        r"(?im)(\b(?:password|passwd|pwd|(?:[a-z]+[_-])?api[_-]?key|access[_-]?token|refresh[_-]?token|",
        r#"session[_-]?token|client[_-]?secret|secret[_-]?key|token|authorization)\b["']?[ 	]*[:=][ 	]*)"#,
        r#"(?:"[^"\r\n]+"|'[^'\r\n]+'|Bearer[ 	]+[0-9A-Za-z._~+/=-]{8,}|[0-9A-Za-z._~+/=-]{8,})"#,
    )).expect("인증 정보 정규식")
});

static PRIVATE_KEY: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"(?s)-----BEGIN [^-\r\n]*PRIVATE KEY(?: BLOCK)?-----.*?(?:-----END [^-\r\n]*PRIVATE KEY(?: BLOCK)?-----|\z)")
        .expect("개인 키 정규식")
});

static RAW_CREDENTIAL: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(concat!(
        r"\b(?:gh[pousr]_[A-Za-z0-9_]{20,}|github_pat_[A-Za-z0-9_]{25,}|sk-(?:proj-)?[A-Za-z0-9_-]{20,}|",
        r"(?:AKIA|ASIA)[A-Z0-9]{16}|eyJ[A-Za-z0-9_-]{8,}\.[A-Za-z0-9_-]{8,}\.[A-Za-z0-9_-]{8,})\b",
    )).expect("토큰 정규식")
});

static URL_CREDENTIAL: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"(?i)\b((?:https?|ssh|git|ftp)://)[^\s/@]+@[^\s/]+").expect("URL 인증 정보 정규식")
});

static LOCAL_PATH: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(concat!(
        r#"(?im)(^|[\s(\["'=])(?:file://|[a-z]:[\\/]|\\\\[^\\\s]+\\|/(?:Users|home|var|tmp|private|Volumes|mnt|opt|etc)/)"#,
        r#"[^\r\n"'<>\]\),;]*"#,
    )).expect("로컬 경로 정규식")
});

static OFFSET_TIMESTAMP: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"^[0-9]{4}-[0-9]{2}-[0-9]{2}T[0-9]{2}:[0-9]{2}:[0-9]{2}\.[0-9]{3}Z$")
        .expect("저장 시각 정규식")
});

pub(super) fn contains_credentials(text: &str) -> bool {
    PRIVATE_KEY.is_match(text)
        || CREDENTIAL.is_match(text)
        || RAW_CREDENTIAL.is_match(text)
        || URL_CREDENTIAL.is_match(text)
}

impl PortableText {
    pub(super) fn new(connection: &Connection, dir: &Path, project_id: &str) -> Result<Self> {
        let project = projects::get(connection, project_id)?;
        let mut paths = vec![dir.to_string_lossy().into_owned()];
        if let Some(roots) = project["paths"].as_array() {
            paths.extend(
                roots
                    .iter()
                    .filter_map(|path| path["path"].as_str())
                    .map(str::to_owned),
            );
        }
        paths = paths
            .into_iter()
            .flat_map(|path| {
                let forward = path.replace('\\', "/");
                vec![path, forward]
            })
            .filter(|path| path.len() > 3)
            .collect();
        paths.sort_unstable_by_key(|path| std::cmp::Reverse(path.len()));
        paths.dedup();
        Ok(Self { paths })
    }

    pub(super) fn clean(&self, text: &str) -> String {
        let redacted = PRIVATE_KEY.replace_all(text, "[비밀 정보 제거됨]");
        let redacted = CREDENTIAL.replace_all(&redacted, "$1[비밀 정보 제거됨]");
        let redacted = RAW_CREDENTIAL.replace_all(&redacted, "[비밀 정보 제거됨]");
        let redacted = URL_CREDENTIAL.replace_all(&redacted, "$1[인증 URL 제거됨]");
        let mut result = redacted.replace('\0', "�");
        for path in &self.paths {
            result = result.replace(path, "[로컬 경로 제거됨]");
        }
        LOCAL_PATH
            .replace_all(&result, "$1[로컬 경로 제거됨]")
            .into_owned()
    }

    fn check(&self, text: &str) -> Result<()> {
        ensure!(
            !text.contains('\0'),
            "가져올 문자열에 널 문자가 포함되어 있습니다"
        );
        ensure!(
            self.clean(text) == text,
            "가져올 데이터에 로컬 경로나 인증 정보가 포함되어 있습니다"
        );
        Ok(())
    }

    fn metadata(&self, metadata: &Map<String, Value>) -> Map<String, Value> {
        // 앱에서 지식의 의미를 보존하는 필드만 프로젝트 간에 이동한다.
        let strings = [
            "author",
            "review_reason",
            "area_id",
            "assignee_label",
            "knowledge_document_id",
            "issue_id",
            "source_url",
            "area",
            "assignee",
            "issue_kind",
            "answer",
            "parent_id",
            "document_id",
            "category",
            "start_date",
            "due_date",
            "completed_at",
            "resolution",
            "resolution_note",
            "priority",
            "branch",
            "name",
            "description",
            "summary",
            "importance",
            "source_type",
            "review_at",
            "due_at",
            "key",
            "trigger",
            "topic",
            "objective",
            "context_mode",
            "memory_type",
            "task_id",
            "todo_id",
            "history_document_id",
        ];
        let booleans = ["enabled", "confirmed", "blocking"];
        let numbers = [
            "source_revision",
            "progress",
            "position",
            "priority",
            "importance",
            "confidence",
            "token_budget",
        ];
        let mut portable = Map::new();
        for (key, value) in metadata {
            if strings.contains(&key.as_str())
                && let Some(text) = value.as_str()
            {
                portable.insert(key.clone(), json!(self.clean(text)));
            } else if matches!(key.as_str(), "arguments" | "comments" | "answer") {
                let clean_object = |obj: &Value| {
                    let fields: &[&str] = if key == "arguments" {
                        &["name", "description"]
                    } else {
                        &[
                            "id",
                            "kind",
                            "author_label",
                            "body",
                            "created_at",
                            "edited_at",
                        ]
                    };
                    let mut item = Map::new();
                    for field in fields {
                        if let Some(s) = obj[*field].as_str() {
                            item.insert((*field).to_string(), json!(self.clean(s)));
                        }
                    }
                    if key != "arguments"
                        && let Some(history) = obj["history"].as_array()
                    {
                        let edits = history
                            .iter()
                            .filter_map(|edit| {
                                let body = self.clean(edit["body"].as_str()?);
                                let replaced_at = self.clean(edit["replaced_at"].as_str()?);
                                Some(json!({"body":body, "replaced_at":replaced_at}))
                            })
                            .collect::<Vec<_>>();
                        item.insert("history".into(), Value::Array(edits));
                    }
                    if key == "arguments"
                        && let Some(required) = obj["required"].as_bool()
                    {
                        item.insert("required".into(), json!(required));
                    }
                    Value::Object(item)
                };
                if key == "answer" && value.is_object() {
                    portable.insert(key.clone(), clean_object(value));
                } else if key != "answer"
                    && let Some(items) = value.as_array()
                {
                    portable.insert(
                        key.clone(),
                        Value::Array(items.iter().map(clean_object).collect()),
                    );
                }
            } else if matches!(key.as_str(), "tags" | "blocked_by" | "triggers")
                && let Some(values) = value.as_array()
            {
                portable.insert(
                    key.clone(),
                    json!(
                        values
                            .iter()
                            .filter_map(|v| v.as_str())
                            .map(|s| self.clean(s))
                            .collect::<Vec<_>>()
                    ),
                );
            } else if (booleans.contains(&key.as_str()) && value.is_boolean())
                || (numbers.contains(&key.as_str()) && value.is_number())
            {
                portable.insert(key.clone(), value.clone());
            }
        }
        portable
    }
}

fn version_records<T>(
    connection: &Connection,
    project_id: &str,
    sql: &str,
    mut revision: impl FnMut(&Row<'_>) -> Result<T>,
) -> Result<Vec<Record<T>>> {
    let mut statement = connection.prepare(sql)?;
    let mut rows = statement.query([project_id])?;
    let mut documents = BTreeMap::<String, Vec<T>>::new();
    while let Some(row) = rows.next()? {
        documents
            .entry(row.get(0)?)
            .or_default()
            .push(revision(row)?);
    }
    Ok(documents
        .into_iter()
        .map(|(source_id, versions)| Record {
            source_id,
            versions,
        })
        .collect())
}

fn read_version<T: DeserializeOwned>(row: &Row<'_>, action: Option<&str>) -> Result<T> {
    let raw: String = row.get(1)?;
    let mut metadata: Map<String, Value> = serde_json::from_str(&raw)?;
    for field in ["id", "project_id", "document_links"] {
        metadata.remove(field);
    }
    if let Some(action) = action {
        metadata.insert("action".into(), json!(action));
    }
    Ok(serde_json::from_value(Value::Object(metadata))?)
}

pub(super) fn export(connection: &mut Connection, dir: &Path, input: ProjectId) -> Result<Value> {
    let tx = connection.transaction()?;
    let text = PortableText::new(&tx, dir, &input.project_id)?;
    let project_id = &input.project_id;
    let documents = version_records(
        &tx, project_id,
        "SELECT d.id, v.snapshot, v.action FROM documents d JOIN document_versions v ON d.id = v.document_id
         WHERE d.project_id = ?1 ORDER BY d.id, v.revision",
        |row| {
            let action: String = row.get(2)?;
            let mut version: DocumentRevision = read_version(row, Some(&action))?;
            version.action = text.clean(&version.action);
            version.title = text.clean(&version.title);
            version.body = text.clean(&version.body);
            version.kind = text.clean(&version.kind);
            version.metadata = text.metadata(&version.metadata);
            for tag in &mut version.tags {
                *tag = text.clean(tag);
            }
            Ok(version)
        },
    )?;
    let entries = version_records(
        &tx,
        project_id,
        "SELECT e.id, v.snapshot FROM entries e JOIN entry_versions v ON e.id = v.entry_id
         WHERE e.project_id = ?1 ORDER BY e.id, v.revision",
        |row| {
            let mut version: EntryRevision = read_version(row, None)?;
            version.title = text.clean(&version.title);
            version.body = text.clean(&version.body);
            version.status = text.clean(&version.status);
            version.metadata = text.metadata(&version.metadata);
            Ok(version)
        },
    )?;
    let mut links_statement = tx.prepare(
        "SELECT link.document_id, link.target_id, link.relation FROM document_links link
         JOIN documents source ON source.id = link.document_id JOIN documents target ON target.id = link.target_id
         WHERE source.project_id = ?1 AND target.project_id = ?1 ORDER BY link.document_id, link.target_id",
    )?;
    let links = links_statement
        .query_map([project_id], |row| {
            Ok(Link {
                source_id: row.get(0)?,
                target_id: row.get(1)?,
                relation: row.get(2)?,
            })
        })?
        .collect::<rusqlite::Result<Vec<_>>>()?;
    let mut task_statement = tx.prepare(
        "SELECT id, todo_id, started_at, finished_at FROM task_runs WHERE project_id = ?1 ORDER BY id",
    )?;
    let task_runs = task_statement
        .query_map([project_id], |row| {
            Ok(TaskRun {
                source_id: row.get(0)?,
                todo_id: row.get(1)?,
                started_at: row.get(2)?,
                finished_at: row.get(3)?,
            })
        })?
        .collect::<rusqlite::Result<Vec<_>>>()?;
    drop(task_statement);
    drop(links_statement);
    let history = history::History::export(&tx, project_id, &text)?;
    tx.commit()?;
    encode(Bundle {
        format: FORMAT.into(),
        version: VERSION,
        documents,
        entries,
        links,
        task_runs,
        history,
    })
}

fn allocate<T>(records: &[Record<T>]) -> Result<BTreeMap<String, String>> {
    let mut ids = BTreeMap::new();
    for record in records {
        ensure!(
            Uuid::parse_str(&record.source_id).is_ok_and(|id| id.to_string() == record.source_id)
                && !record.versions.is_empty(),
            "가져올 데이터에 잘못된 항목 식별자 또는 빈 이력이 있습니다"
        );
        let previous = ids.insert(record.source_id.clone(), Uuid::new_v4().to_string());
        ensure!(previous.is_none(), "가져올 항목이 중복되었습니다");
    }
    Ok(ids)
}

fn validate_dates(created: &str, updated: &str, additional: Option<&str>) -> Result<()> {
    ensure!(
        OFFSET_TIMESTAMP.is_match(created)
            && OFFSET_TIMESTAMP.is_match(updated)
            && additional.is_none_or(|date| OFFSET_TIMESTAMP.is_match(date)),
        "기록 시각이 올바르지 않습니다"
    );
    Ok(())
}

fn validate_revision(index: usize, revision: i64) -> Result<()> {
    ensure!(
        usize::try_from(revision).ok() == Some(index + 1),
        "버전 이력이 연속적이지 않습니다"
    );
    Ok(())
}

fn remap_metadata(
    text: &PortableText,
    metadata: &mut Map<String, Value>,
    documents: &BTreeMap<String, String>,
    entries: &BTreeMap<String, String>,
    areas: &BTreeMap<String, String>,
) -> Result<()> {
    ensure!(
        *metadata == text.metadata(metadata),
        "가져올 메타데이터에 지원하지 않는 필드 또는 값이 있습니다"
    );
    for (field, ids) in [
        ("history_document_id", documents),
        ("knowledge_document_id", documents),
        ("issue_id", entries),
        ("area_id", areas),
        ("document_id", documents),
        ("parent_id", entries),
        ("task_id", entries),
        ("todo_id", entries),
    ] {
        if let Some(old) = metadata.remove(field) {
            // 버전 기록에 남아 있는 삭제된 참조에는 새로운 식별자를 할당하지 않는다.
            if let Some(new) = old.as_str().and_then(|id| ids.get(id)) {
                metadata.insert(field.into(), json!(new));
            }
        }
    }
    if let Some(Value::Array(blocked)) = metadata.get_mut("blocked_by") {
        *blocked = blocked
            .iter()
            .filter_map(|v| entries.get(v.as_str()?).map(|id| json!(id)))
            .collect();
    }
    Ok(())
}

// The source identity survives an edited destination. Never overwrite local edits on retry.
fn map_existing(
    db: &Connection,
    project: &str,
    old: &str,
    ids: &mut BTreeMap<String, String>,
    table: &str,
    fields: (&str, &str, &str),
) -> Result<bool> {
    let (kind, title, body) = fields;
    let existing = db
        .query_row(
            &format!(
                "SELECT id FROM {table} WHERE project_id=?1 AND (?2 IS NULL OR kind=?2) AND id IN
            (?3, (SELECT local_id FROM imported_records WHERE project_id=?1 AND original_id=?3))
            ORDER BY id=?3 DESC LIMIT 1"
            ),
            params![project, (table != "documents").then_some(kind), old],
            |r| r.get::<_, String>(0),
        )
        .optional()?;
    let existing = if existing.is_some() {
        existing
    } else {
        db.query_row(
            &format!("SELECT id FROM {table} WHERE project_id=?1 AND kind=?2 AND title=?3 AND body=?4 ORDER BY id LIMIT 1"),
            params![project,kind,title,body], |r|r.get::<_,String>(0)
        ).optional()?
    };
    if let Some(id) = existing {
        ids.insert(old.into(), id);
        return Ok(true);
    }
    Ok(false)
}

pub(super) fn import(connection: &mut Connection, dir: &Path, input: ImportInput) -> Result<Value> {
    let tx = connection.transaction_with_behavior(TransactionBehavior::Immediate)?;
    require_project(&tx, &input.project_id)?;
    let project_id = &input.project_id;
    let has_data: bool = tx.query_row(
        "SELECT EXISTS(SELECT 1 FROM documents WHERE project_id = ?1)
             OR EXISTS(SELECT 1 FROM entries WHERE project_id = ?1)",
        [project_id],
        |row| row.get(0),
    )?;
    ensure!(
        !has_data || input.merge,
        "문서와 항목이 없는 프로젝트에서만 가져올 수 있습니다"
    );
    let Bundle {
        format,
        version,
        documents,
        entries,
        links,
        task_runs,
        history,
    } = super::decode::<Bundle>(super::server_export::convert(input.data)?)?;
    ensure!(
        format == FORMAT && version == VERSION,
        "지원하지 않는 프로젝트 내보내기 형식입니다"
    );
    let mut document_ids = allocate(&documents)?;
    let mut entry_ids = allocate(&entries)?;
    let mut skipped = BTreeSet::new();
    if input.merge && has_data {
        for record in &documents {
            let last = record.versions.last().context("문서 이력 누락")?;
            if map_existing(
                &tx,
                project_id,
                &record.source_id,
                &mut document_ids,
                "documents",
                (&last.kind, &last.title, &last.body),
            )? {
                skipped.insert(record.source_id.clone());
            }
        }
        for record in &entries {
            let last = record.versions.last().context("항목 이력 누락")?;
            if map_existing(
                &tx,
                project_id,
                &record.source_id,
                &mut entry_ids,
                "entries",
                (&last.kind, &last.title, &last.body),
            )? {
                skipped.insert(record.source_id.clone());
            }
        }
    }
    ensure!(
        !document_ids.keys().any(|id| entry_ids.contains_key(id)),
        "문서와 항목의 식별자가 중복되었습니다"
    );
    let text = PortableText::new(&tx, dir, project_id)?;
    let area_ids = history.areas(&tx, project_id, &text)?;
    let mut imported_kinds = BTreeMap::new();
    for mut record in documents {
        let id = &document_ids[&record.source_id];
        for (index, version) in record.versions.iter_mut().enumerate() {
            validate_revision(index, version.revision)?;
            validate_dates(
                &version.created_at,
                &version.updated_at,
                version.deleted_at.as_deref(),
            )?;
            nonempty(&version.title, "문서 제목")?;
            nonempty(&version.kind, "문서 종류")?;
            for value in [
                &version.title,
                &version.body,
                &version.kind,
                &version.action,
            ]
            .into_iter()
            .chain(&version.tags)
            {
                text.check(value)?;
            }
            ensure!(
                matches!(
                    version.status.as_str(),
                    "draft" | "active" | "deprecated" | "archived"
                ) && matches!(
                    version
                        .action
                        .split_once(": ")
                        .map_or(version.action.as_str(), |(action, _)| action),
                    "approve"
                        | "reject"
                        | "create"
                        | "update"
                        | "delete"
                        | "restore"
                        | "restore_version"
                ),
                "문서 이력 상태가 올바르지 않습니다"
            );
            remap_metadata(
                &text,
                &mut version.metadata,
                &document_ids,
                &entry_ids,
                &area_ids,
            )?;
        }
        if !skipped.contains(&record.source_id) {
            import_document(&tx, project_id, id, &record.versions)?;
        }
    }
    for mut record in entries {
        let id = &entry_ids[&record.source_id];
        let kind = record
            .versions
            .first()
            .context("항목 이력이 없습니다")?
            .kind
            .clone();
        ensure!(
            matches!(
                kind.as_str(),
                "rule" | "skill" | "memory" | "prompt" | "todo" | "issue" | "decision" | "task"
            ),
            "항목 종류가 올바르지 않습니다"
        );
        for (index, version) in record.versions.iter_mut().enumerate() {
            validate_revision(index, version.revision)?;
            validate_dates(&version.created_at, &version.updated_at, None)?;
            ensure!(version.kind == kind, "항목 종류가 버전마다 일치해야 합니다");
            nonempty(&version.title, "항목 제목")?;
            nonempty(&version.status, "항목 상태")?;
            for value in [&version.title, &version.status, &version.body] {
                text.check(value)?;
            }
            remap_metadata(
                &text,
                &mut version.metadata,
                &document_ids,
                &entry_ids,
                &area_ids,
            )?;
        }
        if skipped.contains(&record.source_id) {
            imported_kinds.insert(record.source_id, kind);
            continue;
        }
        import_entry(&tx, project_id, id, &record.versions)?;
        if matches!(kind.as_str(), "rule" | "skill" | "prompt")
            && record
                .versions
                .last()
                .is_some_and(|version| version.status == "active")
        {
            // 외부 파일의 작업 지침은 사용자가 프로젝트에서 검토한 뒤 활성화한다.
            stored_entries::set_status(&tx, project_id, id, "draft")?;
        }
        imported_kinds.insert(record.source_id, kind);
    }
    history.restore(&tx, &text, &document_ids, &skipped)?;
    let mut link_count = 0;
    for link in links {
        let source = document_ids
            .get(&link.source_id)
            .context("연결할 출발 문서가 없습니다")?;
        let target = document_ids
            .get(&link.target_id)
            .context("연결할 대상 문서가 없습니다")?;
        if source == target && link.source_id != link.target_id && input.merge {
            // Distinct source records can resolve to the same pre-existing document.
            continue;
        }
        ensure!(source != target, "문서를 자기 자신과 연결할 수 없습니다");
        super::knowledge::validate_relation(
            &tx,
            &documents::read(&tx, project_id, source)?,
            &documents::read(&tx, project_id, target)?,
            &link.relation,
        )?;
        link_count+=tx.execute(
            "INSERT INTO document_links (document_id, target_id, relation) VALUES (?1, ?2, ?3) ON CONFLICT DO NOTHING",
            params![source, target, link.relation],
        )?;
    }
    let mut restored_runs = BTreeSet::new();
    for run in task_runs {
        if skipped.contains(&run.source_id) {
            continue;
        }
        ensure!(
            imported_kinds
                .get(&run.source_id)
                .is_some_and(|kind| kind == "task"),
            "실행 기록에 연결할 작업이 없습니다"
        );
        ensure!(
            restored_runs.insert(run.source_id.clone()),
            "작업 실행 기록이 중복되었습니다"
        );
        validate_dates(&run.started_at, &run.started_at, run.finished_at.as_deref())?;
        let todo_id = run
            .todo_id
            .as_ref()
            .map(|source| {
                ensure!(
                    imported_kinds
                        .get(source)
                        .is_some_and(|kind| kind == "todo"),
                    "작업과 연결된 할 일이 없습니다"
                );
                Ok::<_, anyhow::Error>(entry_ids[source].as_str())
            })
            .transpose()?;
        tasks::seed_import(
            &tx,
            project_id,
            &entry_ids[&run.source_id],
            todo_id,
            &run.started_at,
            run.finished_at.as_deref(),
        )?;
    }
    for (source, id) in document_ids.iter().chain(&entry_ids) {
        tx.execute(
            "INSERT INTO imported_records(project_id,original_id,local_id) VALUES (?1,?2,?3)
            ON CONFLICT(project_id,original_id) DO UPDATE SET local_id=excluded.local_id",
            params![project_id, source, id],
        )?;
    }
    let mut result = json!({"document_count":document_ids.keys().filter(|id|!skipped.contains(*id)).count(),
        "entry_count":entry_ids.keys().filter(|id|!skipped.contains(*id)).count(),
        "link_count":link_count,"task_count":restored_runs.len()});
    if input.merge || input.preview {
        result["skipped"] = json!(skipped.len());
    }
    if let Some(expected) = input.expected {
        ensure!(
            expected == result,
            "프로젝트가 변경되었습니다. 다시 확인하세요"
        );
    }
    if !input.preview {
        tx.commit()?;
    }
    Ok(result)
}

fn import_document(
    connection: &Connection,
    project_id: &str,
    id: &str,
    versions: &[DocumentRevision],
) -> Result<()> {
    let current = versions.last().context("문서 이력이 없습니다")?;
    let tags = documents::normalized_tags(&current.tags);
    let tags_text = tags
        .values()
        .map(String::as_str)
        .collect::<Vec<_>>()
        .join(" ");
    connection.execute(
        "INSERT INTO documents
         (id, project_id, title, title_key, body, kind, status, favorite, metadata, tags_text,
          revision, created_at, updated_at, deleted_at)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, ?14)",
        params![
            id,
            project_id,
            current.title,
            current.title.to_lowercase(),
            current.body,
            current.kind,
            current.status,
            current.favorite,
            serde_json::to_string(&current.metadata)?,
            tags_text,
            current.revision,
            current.created_at,
            current.updated_at,
            current.deleted_at
        ],
    )?;
    documents::index_relations(connection, id, &current.body, tags)?;
    let mut statement = connection.prepare_cached(
        "INSERT INTO document_versions (document_id, revision, snapshot, action) VALUES (?1, ?2, ?3, ?4)",
    )?;
    for version in versions {
        let snapshot = entity_snapshot(version, id, project_id, Some("action"))?;
        statement.execute(params![id, version.revision, snapshot, version.action])?;
    }
    Ok(())
}

fn import_entry(
    connection: &Connection,
    project_id: &str,
    id: &str,
    versions: &[EntryRevision],
) -> Result<()> {
    let current = versions.last().context("항목 이력이 없습니다")?;
    connection.execute(
        "INSERT INTO entries (id, project_id, kind, title, body, status, metadata, revision, created_at, updated_at)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10)",
        params![id, project_id, current.kind, current.title, current.body, current.status,
                serde_json::to_string(&current.metadata)?, current.revision, current.created_at, current.updated_at],
    )?;
    let mut statement = connection.prepare_cached(
        "INSERT INTO entry_versions (entry_id, revision, snapshot) VALUES (?1, ?2, ?3)",
    )?;
    for version in versions {
        let snapshot = entity_snapshot(version, id, project_id, None)?;
        statement.execute(params![id, version.revision, snapshot])?;
    }
    Ok(())
}

fn entity_snapshot(
    revision: &impl Serialize,
    id: &str,
    project_id: &str,
    excluded: Option<&str>,
) -> Result<String> {
    let mut snapshot: Map<String, Value> = serde_json::from_value(encode(revision)?)?;
    if let Some(key) = excluded {
        snapshot.remove(key);
    }
    snapshot.insert("id".into(), json!(id));
    snapshot.insert("project_id".into(), json!(project_id));
    Ok(serde_json::to_string(&snapshot)?)
}
