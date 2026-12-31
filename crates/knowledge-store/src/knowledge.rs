use super::{ProjectId, ResourceId, check_revision, decode, documents, nonempty, require_project};
use anyhow::{Result, ensure};
use rusqlite::{Connection, TransactionBehavior, params};
use serde::Deserialize;
use serde_json::{Value, json};
use std::collections::HashSet;

const TEMPLATES: &[(&str, &[(&str, &str)])] = &[
    (
        "brief",
        &[
            ("purpose", "Purpose"),
            ("users", "Users"),
            ("scope", "Scope"),
            ("requirements", "Requirements"),
            ("acceptance", "Acceptance criteria"),
            ("risks", "Risks and open questions"),
            ("references", "References"),
        ],
    ),
    (
        "decision",
        &[
            ("context", "Context"),
            ("decision", "Decision"),
            ("alternatives", "Alternatives"),
            ("rationale", "Rationale"),
            ("consequences", "Consequences"),
            ("review", "Review conditions"),
            ("references", "References"),
        ],
    ),
    (
        "history",
        &[
            ("purpose", "Purpose and scope"),
            ("outcome", "Status"),
            ("summary", "Result"),
            ("changes", "Changes and deliverables"),
            ("decisions", "Decisions and rationale"),
            ("validation", "Verification"),
            ("remaining", "Remaining work"),
            ("references", "References"),
        ],
    ),
    (
        "glossary",
        &[
            ("definition", "Definition"),
            ("synonyms", "Synonyms"),
            ("usage", "Usage and examples"),
            ("references", "References"),
        ],
    ),
    (
        "wiki",
        &[
            ("overview", "Overview"),
            ("details", "Details"),
            ("sources", "Sources"),
        ],
    ),
];

pub(super) fn templates() -> Value {
    json!(TEMPLATES.iter().map(|(kind, headings)| {
        let body = headings.iter().map(|(_, heading)| format!("## {heading}\n\n")).collect::<String>();
        json!({
            "kind": kind, "version": 1, "body": body, "markdown": body,
            "sections": headings.iter().map(|(_, label)| label).collect::<Vec<_>>(),
            "required_sections": headings.iter().map(|(key, label)| json!({"key": key, "label": label})).collect::<Vec<_>>()
        })
    }).collect::<Vec<_>>())
}

pub(super) fn create_template(connection: &mut Connection, mut args: Value) -> Result<Value> {
    let kind = args["kind"].as_str().unwrap_or_default();
    let title = nonempty(args["title"].as_str().unwrap_or_default(), "Title")?;
    ensure!(
        title.chars().count() <= 200,
        "A templated title can have up to 200 characters"
    );
    let Some((_, headings)) = TEMPLATES.iter().find(|(name, _)| *name == kind) else {
        anyhow::bail!("Unknown document template");
    };
    let valid_section = |label: &str, value: &str| -> Result<()> {
        ensure!(
            (1..=10000).contains(&value.trim().chars().count()),
            "Complete the {label} section (up to 10000 characters)"
        );
        Ok(())
    };
    if let Some(sections) = args["sections"].as_object() {
        ensure!(
            args["body"].is_null(),
            "Provide template sections or Markdown body"
        );
        ensure!(
            sections.len() == headings.len(),
            "Provide the required sections from the template"
        );
        let mut body = String::new();
        for (key, label) in *headings {
            let value = sections
                .get(*key)
                .and_then(Value::as_str)
                .unwrap_or_default();
            valid_section(label, value)?;
            body.push_str(&format!("## {label}\n\n{}\n\n", value.trim()));
        }
        args["body"] = json!(body);
    } else {
        let body = args["body"].as_str().unwrap_or_default();
        let sections = markdown_sections(body);
        for (_, heading) in *headings {
            let values: Vec<_> = sections
                .iter()
                .filter(|(title, _)| title == heading)
                .collect();
            ensure!(values.len() == 1, "Expected exactly one section: {heading}");
            valid_section(heading, values[0].1)?;
        }
    }
    ensure!(args["id"].is_null(), "Templates create new documents");
    if args["status"].is_null() {
        args["status"] = json!("draft");
    }
    documents::save(connection, decode(args)?)
}

fn markdown_sections(body: &str) -> Vec<(&str, &str)> {
    let mut sections = Vec::new();
    let mut current = None;
    let mut offset = 0;
    let mut fence = None;
    for line in body.split_inclusive('\n') {
        let start = offset;
        offset += line.len();
        let text = line.trim_end().trim_start_matches(' ');
        if line.len() - line.trim_start_matches(' ').len() >= 4 {
            continue;
        }
        if let Some(marker) = text.chars().next().filter(|ch| matches!(ch, '`' | '~')) {
            let width = text.chars().take_while(|ch| *ch == marker).count();
            if width >= 3 {
                let tail = &text[width..];
                match fence {
                    Some((opening, count))
                        if marker == opening && width >= count && tail.is_empty() =>
                    {
                        fence = None;
                    }
                    None if marker == '~' || !tail.contains('`') => fence = Some((marker, width)),
                    _ => {}
                }
                continue;
            }
        }
        if fence.is_none()
            && let Some(heading) = text.strip_prefix("## ")
        {
            if let Some((title, content_start)) = current.replace((heading.trim(), offset)) {
                sections.push((title, &body[content_start..start]));
            }
        }
    }
    if let Some((title, content_start)) = current {
        sections.push((title, &body[content_start..]));
    }
    sections
}

pub(super) fn review_count(connection: &Connection, input: ProjectId) -> Result<Value> {
    require_project(connection, &input.project_id)?;
    let count: i64 = connection.query_row(
        "SELECT count(*) FROM documents WHERE project_id = ?1 AND status = 'draft' AND deleted_at IS NULL",
        [input.project_id],
        |row| row.get(0),
    )?;
    Ok(json!(count))
}

#[derive(Deserialize)]
pub(super) struct Review {
    #[serde(flatten)]
    document: ResourceId,
    outcome: String,
    reason: String,
}

pub(super) fn review(connection: &mut Connection, input: Review) -> Result<Value> {
    let target = input.document;
    let reason = nonempty(&input.reason, "Review reason")?;
    let state = match input.outcome.as_str() {
        "approve" => "active",
        "reject" => "archived",
        _ => anyhow::bail!("Choose approve or reject"),
    };
    let tx = connection.transaction_with_behavior(TransactionBehavior::Immediate)?;
    let doc = documents::read(&tx, &target.project_id, &target.id)?;
    ensure!(
        doc.status == "draft" && doc.deleted_at.is_none(),
        "Only current drafts can be reviewed"
    );
    ensure!(target.revision.is_some(), "A draft revision is required");
    check_revision(target.revision, doc.revision)?;
    tx.execute(
        "UPDATE documents SET status = ?2, revision = revision + 1,
                updated_at = strftime('%Y-%m-%dT%H:%M:%fZ','now') WHERE id = ?1",
        params![doc.id, state],
    )?;
    let saved = documents::read(&tx, &target.project_id, &doc.id)?;
    tx.execute(
        "INSERT INTO document_reviews (document_id, revision, outcome, reason)
                VALUES (?1, ?2, ?3, ?4)",
        params![doc.id, saved.revision, input.outcome, reason],
    )?;
    documents::snapshot(&tx, &saved, &format!("{}: {reason}", input.outcome))?;
    tx.commit()?;
    super::encode(saved)
}

pub(super) fn reviews(connection: &Connection, input: ResourceId) -> Result<Value> {
    documents::read(connection, &input.project_id, &input.id)?;
    let mut statement = connection.prepare(
        "SELECT revision, outcome, reason, reviewed_at FROM document_reviews
                                            WHERE document_id = ?1 ORDER BY revision DESC",
    )?;
    let rows = statement
        .query_map([input.id], |row| {
            Ok(json!({
                "revision": row.get::<_, i64>(0)?, "outcome": row.get::<_, String>(1)?,
                "reason": row.get::<_, String>(2)?, "reviewed_at": row.get::<_, String>(3)?
            }))
        })?
        .collect::<rusqlite::Result<Vec<_>>>()?;
    Ok(json!(rows))
}

pub(super) fn validate_relation(
    connection: &Connection,
    source: &documents::Document,
    target: &documents::Document,
    relation: &str,
) -> Result<()> {
    match relation {
        "related" | "cites" => {}
        "implements" => ensure!(
            source.kind == "history"
                && matches!(target.kind.as_str(), "decision" | "planning" | "brief"),
            "Implementation links run from work history to a decision or plan"
        ),
        "supersedes" => {
            ensure!(
                source.kind == target.kind,
                "Replacement documents must have the same kind"
            );
            let cycle: bool = connection.query_row(
                "WITH RECURSIVE chain(id) AS (SELECT ?1 UNION SELECT target_id FROM document_links JOIN chain
                 ON document_id = chain.id WHERE relation = 'supersedes')
                 SELECT EXISTS (SELECT 1 FROM chain WHERE id = ?2)",
                params![target.id, source.id], |row| row.get(0))?;
            ensure!(!cycle, "This replacement would create a cycle");
        }
        _ => anyhow::bail!("Unknown document relation"),
    }
    Ok(())
}

pub(super) fn relations(connection: &Connection, id: &str) -> Result<Vec<Value>> {
    let mut statement = connection.prepare(
        "WITH RECURSIVE replacements(id) AS (
             SELECT ?1 UNION
             SELECT CASE WHEN l.document_id = r.id THEN l.target_id ELSE l.document_id END
             FROM document_links l JOIN replacements r ON r.id IN (l.document_id, l.target_id)
             WHERE l.relation = 'supersedes'
         )
         SELECT l.document_id, l.target_id, l.relation, source.title, target.title
         FROM document_links l JOIN documents source ON source.id = l.document_id
         JOIN documents target ON target.id = l.target_id
         WHERE ?1 IN (l.document_id, l.target_id)
            OR (l.relation = 'supersedes' AND l.document_id IN replacements)
         ORDER BY l.relation, source.title, target.title",
    )?;
    let rows = statement
        .query_map([id], |row| {
            Ok(json!({
                "source_id": row.get::<_, String>(0)?, "target_id": row.get::<_, String>(1)?,
                "relation": row.get::<_, String>(2)?, "source_title": row.get::<_, String>(3)?,
                "target_title": row.get::<_, String>(4)?
            }))
        })?
        .collect::<rusqlite::Result<_>>()?;
    Ok(rows)
}

pub(super) fn similar_decisions(
    connection: &Connection,
    project_id: &str,
    id: &str,
    title: &str,
    body: &str,
    metadata: &serde_json::Map<String, Value>,
) -> Result<Value> {
    fn topic(metadata: &serde_json::Map<String, Value>, title: &str) -> String {
        ["key", "topic"]
            .into_iter()
            .filter_map(|key| metadata.get(key)?.as_str())
            .map(str::trim)
            .find(|value| !value.is_empty())
            .unwrap_or(title.trim())
            .to_lowercase()
    }
    fn terms(text: &str) -> HashSet<String> {
        text.lines()
            .filter(|line| !line.trim_start().starts_with('#'))
            .flat_map(|line| line.split(|c: char| !c.is_alphanumeric()))
            .filter(|word| word.chars().count() >= 2)
            .take(128)
            .map(str::to_lowercase)
            .collect()
    }
    let query = terms(&format!("{title}\n{body}"));
    let query_topic = topic(metadata, title);
    let body = body.replace("\r\n", "\n");
    let mut statement = connection.prepare(
        "SELECT id, title, body, metadata, 'document' AS kind, updated_at FROM documents
         WHERE project_id = ?1 AND id <> ?2 AND kind = 'decision'
         AND status IN ('active','draft') AND deleted_at IS NULL
         AND NOT EXISTS (SELECT 1 FROM document_links WHERE relation = 'supersedes'
                        AND ((document_id = ?2 AND target_id = documents.id)
                        OR (target_id = ?2 AND document_id = documents.id)))
         UNION ALL
         SELECT id, title, body, metadata, 'entry', updated_at FROM entries
         WHERE project_id = ?1 AND id <> ?2 AND kind = 'decision' AND status IN ('active','draft')
         ORDER BY updated_at DESC, id LIMIT 1000",
    )?;
    let mut scores = Vec::new();
    let mut rows = statement.query(params![project_id, id])?;
    while let Some(row) = rows.next()? {
        let title: String = row.get(1)?;
        let candidate_body: String = row.get(2)?;
        let metadata = super::read_json(row, 3)?;
        let kind: String = row.get(4)?;
        let other = terms(&format!("{title}\n{candidate_body}"));
        let score =
            query.intersection(&other).count() as f64 / query.union(&other).count().max(1) as f64;
        let same_topic = topic(&metadata, &title) == query_topic;
        let conflict = same_topic
            && !body.trim().is_empty()
            && !candidate_body.trim().is_empty()
            && body.trim() != candidate_body.replace("\r\n", "\n").trim();
        if same_topic || score >= 0.25 {
            scores.push((conflict, score, row.get::<_, String>(0)?, title, kind));
        }
    }
    scores.sort_by(|a, b| {
        b.0.cmp(&a.0)
            .then_with(|| b.1.total_cmp(&a.1))
            .then_with(|| a.2.cmp(&b.2))
    });
    Ok(json!(
        scores
            .into_iter()
            .take(5)
            .map(|(conflict, score, id, title, kind)| json!({
                "id": id, "title": title, "kind": kind, "score": score,
                "reason": if conflict { "possible_conflict" } else { "similar" }
            }))
            .collect::<Vec<_>>()
    ))
}

#[derive(Deserialize)]
pub(super) struct Recheck {
    #[serde(flatten)]
    document: ResourceId,
    assignee: Option<String>,
    interval_days: Option<i64>,
    #[serde(default)]
    remove: bool,
    #[serde(default)]
    note: String,
}

pub(super) fn recheck(
    connection: &mut Connection,
    input: Recheck,
    operation: &str,
) -> Result<Value> {
    let tx = connection.transaction_with_behavior(TransactionBehavior::Immediate)?;
    let doc = documents::read(&tx, &input.document.project_id, &input.document.id)?;
    if operation != "get_recheck" {
        ensure!(
            doc.deleted_at.is_none() && doc.kind != "history",
            "This document cannot be scheduled for recheck"
        );
    }
    if operation == "assign_recheck_owner" {
        if input.remove {
            tx.execute(
                "DELETE FROM document_rechecks WHERE document_id = ?1",
                [&doc.id],
            )?;
        } else {
            let assignee = nonempty(input.assignee.as_deref().unwrap_or_default(), "Assignee")?;
            let days = input.interval_days.unwrap_or(90);
            ensure!((1..=3650).contains(&days), "Cadence must be 1–3650 days");
            tx.execute("INSERT INTO document_rechecks VALUES (?1, ?2, ?3, datetime('now', '+' || ?3 || ' days'))
                        ON CONFLICT(document_id) DO UPDATE SET assignee = excluded.assignee,
                        interval_days = excluded.interval_days, next_due = excluded.next_due", params![doc.id, assignee, days])?;
        }
    }
    if operation == "confirm_recheck" {
        check_revision(input.document.revision, doc.revision)?;
        let changed = tx.execute("INSERT INTO document_confirmations (document_id, revision, assignee, note)
                         SELECT document_id, ?2, assignee, ?3 FROM document_rechecks WHERE document_id = ?1",
                         params![doc.id, doc.revision, input.note.trim()])?;
        ensure!(changed == 1, "Assign someone before confirming");
        tx.execute("UPDATE document_rechecks SET next_due = datetime('now', '+' || interval_days || ' days')
                    WHERE document_id = ?1", [&doc.id])?;
    }
    let assignment = tx.query_row("SELECT assignee, interval_days, next_due FROM document_rechecks WHERE document_id = ?1",
        [&doc.id], |row| Ok(json!({"assignee": row.get::<_, String>(0)?, "interval_days": row.get::<_, i64>(1)?, "next_due": row.get::<_, String>(2)?})));
    let assignment = rusqlite::OptionalExtension::optional(assignment)?;
    let history = {
        let mut statement = tx.prepare(
            "SELECT revision, assignee, note, confirmed_at FROM document_confirmations
                                        WHERE document_id = ?1 ORDER BY id DESC",
        )?;
        statement
            .query_map([&doc.id], |row| {
                Ok(json!({"revision": row.get::<_, i64>(0)?,
            "assignee": row.get::<_, String>(1)?, "note": row.get::<_, String>(2)?,
            "confirmed_at": row.get::<_, String>(3)?}))
            })?
            .collect::<rusqlite::Result<Vec<_>>>()?
    };
    tx.commit()?;
    Ok(json!({"assignment": assignment, "history": history}))
}

pub(super) fn due(connection: &Connection, input: ProjectId) -> Result<Value> {
    require_project(connection, &input.project_id)?;
    let mut statement = connection.prepare(
        "SELECT d.id, d.title, r.assignee, r.next_due FROM document_rechecks r JOIN documents d ON d.id = r.document_id
         WHERE d.project_id = ?1 AND d.deleted_at IS NULL AND d.status = 'active' AND d.kind <> 'history'
         AND r.next_due <= datetime('now') ORDER BY r.next_due, d.id LIMIT 1000")?;
    let rows = statement.query_map([input.project_id], |row| Ok(json!({"id": row.get::<_, String>(0)?,
        "title": row.get::<_, String>(1)?, "assignee": row.get::<_, String>(2)?, "next_due": row.get::<_, String>(3)?})))?
        .collect::<rusqlite::Result<Vec<_>>>()?;
    Ok(json!(rows))
}

pub(super) fn save_section(connection: &mut Connection, args: Value) -> Result<Value> {
    let target: ResourceId = decode(args.clone())?;
    let doc = documents::read(connection, &target.project_id, &target.id)?;
    ensure!(
        doc.kind == "wiki" && target.revision.is_some(),
        "A current wiki revision is required"
    );
    check_revision(target.revision, doc.revision)?;
    let start = args["start"].as_u64().and_then(|n| usize::try_from(n).ok());
    let end = args["end"].as_u64().and_then(|n| usize::try_from(n).ok());
    let original = args["original"].as_str().unwrap_or_default();
    let replacement = args["replacement"].as_str().unwrap_or_default();
    let (Some(start), Some(end)) = (start, end) else {
        anyhow::bail!("A section range is required");
    };
    ensure!(
        doc.body.get(start..end) == Some(original),
        "Section changed. Reload the latest revision."
    );
    let mut body = doc.body;
    body.replace_range(start..end, replacement);
    let reason = args["reason"]
        .as_str()
        .map(str::trim)
        .filter(|value| !value.is_empty())
        .unwrap_or("Edit wiki section");
    documents::save(
        connection,
        decode(json!({
            "project_id": target.project_id, "id": target.id, "revision": target.revision,
            "title": doc.title, "body": body, "reason": reason
        }))?,
    )
}
