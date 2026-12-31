//! Normalize team-server export v1 into the same validated path as a local import.
use anyhow::{Context, Result, ensure};
use chrono::{DateTime, SecondsFormat};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use uuid::Uuid;

fn date(v: &Value) -> Result<String> {
    let raw = v.as_str().context("내보낸 기록의 날짜가 없습니다")?;
    Ok(DateTime::parse_from_rfc3339(raw)
        .context("날짜 형식을 확인하세요")?
        .to_utc()
        .to_rfc3339_opts(SecondsFormat::Millis, true))
}

fn document(row: &Value) -> Result<Value> {
    let mut versions = vec![];
    let mut revisions = row["revisions"].as_array().cloned().unwrap_or_default();
    revisions.sort_by_key(|item| item["revision"].as_i64());
    // The current row is authoritative, but the revision carries the reason for that change.
    let reason = revisions
        .iter()
        .find(|item| item["revision"] == row["revision"])
        .map(|item| item["reason"].clone());
    revisions.retain(|item| item["revision"] != row["revision"]);
    revisions.push(json!({"snapshot":row,"revision":row["revision"],"reason":reason}));
    for item in revisions {
        let old = &item["snapshot"];
        let mut metadata = json!({"source_revision":item["revision"]});
        for (key, value) in [
            ("author", &row["created_by_name"]),
            (
                "source_url",
                old.get("source_url").unwrap_or(&row["source_url"]),
            ),
            ("review_reason", &item["reason"]),
        ] {
            if value.is_string() {
                metadata[key] = value.clone();
            }
        }
        versions.push(json!({
            "revision":versions.len()+1,"action":if versions.is_empty(){"create"}else{"update"},
            "title":old["title"],"body":old["content"],"kind":old["kind"],"status":old["status"],
            "favorite":false,"metadata":metadata,"tags":old["tags"].as_array().cloned().unwrap_or_default(),
            "created_at":date(&row["created_at"])?,
            "updated_at":date(old.get("updated_at").unwrap_or(&item["created_at"]))?,
            "deleted_at":null
        }));
    }
    Ok(json!({"source_id":row["id"],"versions":versions}))
}

fn entry(row: &Value, kind: &str) -> Result<Value> {
    let mut meta = json!({});
    for key in [
        "priority",
        "category",
        "progress",
        "start_date",
        "due_date",
        "position",
        "branch",
        "parent_id",
        "resolution",
        "resolution_note",
        "blocking",
        "document_id",
        "todo_id",
        "tags",
        "source_url",
        "area_id",
        "knowledge_document_id",
    ] {
        if !row[key].is_null() {
            meta[key] = row[key].clone();
        }
    }
    for (key, destination) in [
        ("kind", "issue_kind"),
        ("assignee_name", "assignee_label"),
        ("area_name", "area"),
    ] {
        if row[key].is_string() {
            meta[destination] = row[key].clone();
        }
    }
    if kind == "todo"
        && let Some(completed) = row["completed_at"].as_str().filter(|s| !s.is_empty())
    {
        meta["completed_at"] = json!(date(&json!(completed))?);
    }
    if let Some(deps) = row["blocked_by"].as_array() {
        meta["blocked_by"] = Value::Array(deps.iter().map(|dep| dep["id"].clone()).collect());
    }
    let body = row["body"].as_str().unwrap_or_default();
    if let Some(comments) = row["comments"].as_array() {
        meta["comments"]=json!(comments.iter().map(|c|json!({
            "id":c["id"],"kind":"comment","body":c["body"],"author_label":c["author_name"].as_str().unwrap_or_default(),"created_at":c["created_at"]
        })).collect::<Vec<_>>());
    }
    if let Some(answer) = row["answer"].as_str().filter(|s| !s.is_empty()) {
        meta["answer"] = json!({"id":row["id"],"kind":"answer","body":answer,"author_label":row["answered_by_name"].as_str().unwrap_or_default(),"created_at":row["answered_at"].as_str().or(row["updated_at"].as_str())});
    }
    Ok(json!({"source_id":row["id"],"versions":[{
        "revision":1,"title":row["title"],"body":body,"kind":kind,"status":row["status"],
        "metadata":meta,"created_at":date(&row["created_at"])?,"updated_at":date(&row["updated_at"])?
    }]}))
}

// Early document-only exports have neither source IDs nor revision timestamps.
// Use the captured calendar day and a stable content ID so a retry maps to the same document.
fn legacy(mut data: Value) -> Result<Value> {
    let day = data["captured_date"]
        .as_str()
        .context("문서 내보내기 날짜 누락")?;
    let date = format!("{day}T00:00:00Z");
    let project = data["target_project_slug"].clone();
    let docs = data["documents"].as_array_mut().context("문서 목록 누락")?;
    for (index, doc) in docs.iter_mut().enumerate() {
        ensure!(doc.is_object(), "문서 형식 오류");
        let digest = Sha256::digest(serde_json::to_vec(&(&project, index, &doc))?);
        doc["id"] = json!(Uuid::from_slice(&digest[..16])?.to_string());
        doc["created_at"] = json!(date);
        doc["updated_at"] = json!(date);
        doc["revision"] = json!(1);
    }
    data["format"] = json!("knowledge-base-export");
    data["version"] = json!(1);
    Ok(data)
}

pub(super) fn convert(data: Value) -> Result<Value> {
    let data = if data["format"] == "knowledge-document-export-v1" {
        legacy(data)?
    } else {
        data
    };
    if data["format"] != "knowledge-base-export" {
        return Ok(data);
    }
    ensure!(
        data["version"] == 1 && data["documents"].is_array(),
        "지원하지 않는 서버 내보내기 형식입니다"
    );
    let mut documents = data["documents"]
        .as_array()
        .context("문서 목록 누락")?
        .iter()
        .map(document)
        .collect::<Result<Vec<_>>>()?;
    let mut entries = vec![];
    for (key, kind) in [("todos", "todo"), ("issues", "issue")] {
        ensure!(
            data[key].is_null() || data[key].is_array(),
            "내보낸 항목 목록을 확인하세요"
        );
        for row in data[key].as_array().into_iter().flatten() {
            if kind == "issue"
                && let Some(id) = row["knowledge_document_id"].as_str()
                && let Some(doc) = documents.iter_mut().find(|d| d["source_id"] == id)
                && let Some(version) = doc["versions"].as_array_mut().and_then(|v| v.last_mut())
            {
                version["metadata"]["issue_id"] = row["id"].clone();
            }
            entries.push(entry(row, kind)?);
        }
    }
    for field in ["links", "work_areas"] {
        ensure!(
            data[field].is_null() || data[field].is_array(),
            "연결 및 작업 영역 목록 형식을 확인하세요"
        );
    }
    let areas:Vec<_>=data["work_areas"].as_array().into_iter().flatten().map(|a|json!({"id":a["id"],"name":a["name"],"description":a["description"].as_str().unwrap_or_default(),"assignee_label":a["owner_name"].as_str().unwrap_or_default()})).collect();
    let links:Vec<_>=data["links"].as_array().into_iter().flatten()
        .map(|link|json!({"source_id":link["source_id"],"target_id":link["target_id"],"relation":link["relation"]})).collect();
    Ok(
        json!({"format":"knowledge-project","version":1,"documents":documents,"entries":entries,"links":links,"task_runs":[], "history":{"areas":areas}}),
    )
}
