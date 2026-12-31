use super::{documents, entries, nonempty};
use anyhow::{Context, Result, ensure};
use base64::{Engine, engine::general_purpose::STANDARD};
use rusqlite::{Connection, OptionalExtension, params};
use serde::Deserialize;
use serde_json::{Value, json};
use uuid::Uuid;

const MAX_BYTES: usize = 8 * 1024 * 1024;
const MAX_TEXT_BYTES: usize = 2 * 1024 * 1024;

#[derive(Deserialize)]
pub(super) struct Input {
    project_id: String,
    owner_id: String,
    owner_kind: String,
    id: Option<String>,
    name: Option<String>,
    data_base64: Option<String>,
}

pub(super) fn classify<'a>(name: &str, bytes: &'a [u8]) -> Result<(&'static str, Option<&'a str>)> {
    let mime = if bytes.starts_with(b"\x89PNG\r\n\x1a\n") {
        "image/png"
    } else if bytes.starts_with(b"\xff\xd8\xff") {
        "image/jpeg"
    } else if bytes.starts_with(b"GIF87a") || bytes.starts_with(b"GIF89a") {
        "image/gif"
    } else if bytes.starts_with(b"RIFF") && bytes.get(8..12) == Some(b"WEBP") {
        "image/webp"
    } else {
        ensure!(
            bytes.len() <= MAX_TEXT_BYTES,
            "Text attachment exceeds 2 MiB"
        );
        let text = std::str::from_utf8(bytes)
            .context("Choose a PNG, JPEG, GIF, WebP, CSS or plain text file")?;
        let mime = match name
            .rsplit('.')
            .next()
            .unwrap_or("")
            .to_ascii_lowercase()
            .as_str()
        {
            "css" => "text/css",
            "txt" | "md" | "sql" | "csv" | "json" => "text/plain",
            _ => anyhow::bail!("Unsupported attachment type"),
        };
        return Ok((mime, Some(text)));
    };
    Ok((mime, None))
}

pub(super) fn run(connection: &Connection, operation: &str, input: Input) -> Result<Value> {
    let (column, document_id, issue_id) = match input.owner_kind.as_str() {
        "document" => {
            let doc = documents::read(connection, &input.project_id, &input.owner_id)?;
            ensure!(doc.deleted_at.is_none(), "Attachment owner is in the trash");
            ("document_id", Some(&input.owner_id), None)
        }
        "issue" => {
            let issue = entries::read(connection, &input.project_id, &input.owner_id)?;
            ensure!(issue.kind == "issue", "Attachment owner must be an issue");
            ("issue_id", None, Some(&input.owner_id))
        }
        _ => anyhow::bail!("Unknown attachment owner kind"),
    };
    if operation == "upload_attachment" {
        let name = nonempty(input.name.as_deref().unwrap_or_default(), "File name")?;
        ensure!(
            name.chars().count() <= 255
                && !name.contains(['/', '\\'])
                && !name.chars().any(char::is_control),
            "Invalid file name"
        );
        let data = input.data_base64.as_deref().unwrap_or_default();
        ensure!(
            data.len() <= MAX_BYTES.div_ceil(3) * 4,
            "Attachment exceeds 8 MiB"
        );
        let bytes = STANDARD.decode(data).context("Invalid attachment data")?;
        ensure!(
            !bytes.is_empty() && bytes.len() <= MAX_BYTES,
            "Attachment must be between 1 byte and 8 MiB"
        );
        let (mime, text) = classify(name, &bytes)?;
        ensure!(
            issue_id.is_none() || mime.starts_with("image/"),
            "Issue attachments must be photos"
        );
        let id = Uuid::new_v4().to_string();
        connection.execute(
            "INSERT INTO attachments (id, document_id, issue_id, name, mime, data, extracted_text)
                            VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)",
            params![id, document_id, issue_id, name, mime, bytes, text],
        )?;
        return Ok(
            json!({"id": id, "name": name, "mime": mime, "size": bytes.len(), "has_text": text.is_some()}),
        );
    }
    if operation == "list_attachments" {
        let mut statement = connection.prepare(&format!("SELECT id, name, mime, length(data), extracted_text IS NOT NULL, created_at
                                                        FROM attachments WHERE {column} = ?1 ORDER BY created_at DESC, rowid DESC"))?;
        let rows = statement.query_map([&input.owner_id], |row| Ok(json!({"id": row.get::<_, String>(0)?,
            "name": row.get::<_, String>(1)?, "mime": row.get::<_, String>(2)?, "size": row.get::<_, i64>(3)?,
            "has_text": row.get::<_, bool>(4)?, "created_at": row.get::<_, String>(5)?})))?.collect::<rusqlite::Result<Vec<_>>>()?;
        return Ok(json!(rows));
    }
    let id = nonempty(input.id.as_deref().unwrap_or_default(), "Attachment ID")?;
    if operation == "delete_attachment" {
        let deleted = connection.execute(
            &format!("DELETE FROM attachments WHERE id = ?1 AND {column} = ?2"),
            params![id, input.owner_id],
        )?;
        ensure!(deleted == 1, "Attachment not found");
        return Ok(json!({"deleted": true}));
    }
    let (name, mime, bytes, text): (String, String, Vec<u8>, Option<String>) = connection.query_row(
        &format!("SELECT name, mime, data, extracted_text FROM attachments WHERE id = ?1 AND {column} = ?2"),
        params![id, input.owner_id], |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?, row.get(3)?)))
        .optional()?.context("Attachment not found")?;
    if operation == "reextract_attachment" {
        let (_, text) = classify(&name, &bytes)?;
        connection.execute(
            "UPDATE attachments SET extracted_text = ?2 WHERE id = ?1",
            params![id, text],
        )?;
        return Ok(json!({"extracted_text": text}));
    }
    Ok(
        json!({"id": id, "name": name, "mime": mime, "data_base64": STANDARD.encode(bytes), "extracted_text": text}),
    )
}

pub(super) fn storage(connection: &Connection, input: super::ProjectId) -> Result<Value> {
    super::require_project(connection, &input.project_id)?;
    let (count, bytes): (i64, i64) = connection.query_row(
        "SELECT count(*), coalesce(sum(length(a.data)), 0)
         FROM attachments a
         LEFT JOIN documents d ON d.id = a.document_id
         LEFT JOIN entries e ON e.id = a.issue_id
         WHERE d.project_id = ?1 OR e.project_id = ?1",
        [input.project_id],
        |row| Ok((row.get(0)?, row.get(1)?)),
    )?;
    Ok(json!({"count": count, "bytes": bytes}))
}

#[derive(Deserialize)]
pub(super) struct CssInput {
    project_id: String,
    name: String,
}

pub(super) fn css(connection: &Connection, input: CssInput) -> Result<Value> {
    let text: Option<String> = connection
        .query_row(
            "SELECT a.extracted_text FROM attachments a JOIN documents d ON d.id = a.document_id
         WHERE d.project_id = ?1 AND d.deleted_at IS NULL AND a.mime = 'text/css' AND a.name = ?2
         ORDER BY a.created_at DESC, a.rowid DESC LIMIT 1",
            params![input.project_id, input.name],
            |row| row.get(0),
        )
        .optional()?
        .flatten();
    Ok(json!(text))
}
