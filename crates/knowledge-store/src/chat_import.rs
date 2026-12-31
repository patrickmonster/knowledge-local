//! Only user-picked files can enter this path. Never interpret a model response as an import.
use super::*;
use base64::{Engine, engine::general_purpose::STANDARD};
use serde::Deserialize;
use std::collections::BTreeMap;

#[derive(Deserialize)]
pub(super) struct Input {
    project_id: String,
    title: String,
    text: String,
    destination: String,
    image_base64: Option<String>,
    package_name: Option<String>,
}

// Read only flat, informational fields. The original body is stored verbatim.
// In particular, file metadata cannot specify a project, record ID, permissions or commands.
fn header(text: &str) -> (BTreeMap<String, String>, &str) {
    let mut fields = BTreeMap::new();
    if let Some((first, rest)) = text.trim_start().split_once('\n')
        && first.trim() == "---"
    {
        let mut end = 0;
        let mut description = false;
        for line in rest.split_inclusive('\n') {
            end += line.len();
            if line.trim() == "---" {
                return (fields, &rest[end..]);
            }
            if line.starts_with(char::is_whitespace) {
                if description && !line.trim().is_empty() {
                    let value = fields
                        .entry("description".to_string())
                        .or_insert_with(String::new);
                    if !value.is_empty() {
                        value.push(' ');
                    }
                    value.push_str(line.trim());
                }
                continue;
            }
            description = false;
            if let Some((key, value)) = line.split_once(':') {
                let value = value.trim().trim_matches(['"', '\'']);
                description =
                    key == "description" && matches!(value, ">" | "|" | ">-" | "|-" | ">+" | "|+");
                if !description
                    && matches!(
                        key,
                        "name" | "title" | "type" | "kind" | "description" | "trigger"
                    )
                    && !value.is_empty()
                {
                    fields.insert(key.into(), value.into());
                }
            }
        }
    }
    (BTreeMap::new(), text)
}

fn kind(label: &str) -> Option<&'static str> {
    match label.trim().to_lowercase().as_str() {
        "skill" | "skills" | "스킬" => Some("skill"),
        "rule" | "rules" | "규칙" | "작업규칙" | "작업 규칙" => Some("rule"),
        "prompt" | "prompts" | "프롬프트" => Some("prompt"),
        "memory" | "기억" | "장기 기억" => Some("memory"),
        "document" | "doc" | "note" | "문서" => Some("document"),
        _ => None,
    }
}

fn infer(name: &str, fields: &BTreeMap<String, String>, heading: &str) -> &'static str {
    let lower = name.to_lowercase();
    if lower == "skill.md" || lower.ends_with(".skill") {
        return "skill";
    }
    if !lower.ends_with(".md")
        && !lower.ends_with(".mdc")
        && !lower.ends_with(".txt")
        && !lower.ends_with(".markdown")
        && lower != ".cursorrules"
    {
        return "document";
    }
    if let Some(value) = fields
        .get("kind")
        .or_else(|| fields.get("type"))
        .and_then(|v| kind(v))
    {
        return value;
    }
    if matches!(
        lower.as_str(),
        "agents.md" | "claude.md" | "gemini.md" | ".cursorrules"
    ) || lower.ends_with(".mdc")
    {
        return "rule";
    }
    if lower.ends_with(".prompt.md") {
        return "prompt";
    }
    let stem = Path::new(&lower)
        .file_stem()
        .and_then(|s| s.to_str())
        .unwrap_or(&lower);
    if let Some(found) = kind(stem) {
        return found;
    }
    if lower.ends_with(".md") && fields.contains_key("name") && fields.contains_key("description") {
        return "skill";
    }
    for label in [stem, heading] {
        let mut tokens = label
            .split(['-', '_', '.', ':', ' ', '[', ']', '：'])
            .filter(|s| !s.is_empty());
        if let Some(found) = tokens
            .next()
            .and_then(kind)
            .or_else(|| tokens.next_back().and_then(kind))
        {
            return found;
        }
    }
    "document"
}

pub(super) fn save(db: &mut Connection, input: Input) -> Result<Value> {
    let project = &input.project_id;
    require_project(db, project)?;
    let file = nonempty(&input.title, "파일 이름")?;
    ensure!(!file.contains(['/', '\\']), "파일 이름이 올바르지 않습니다");
    let body = &input.text;
    let (fields, rest) = header(body);
    let heading = rest
        .lines()
        .find_map(|l| l.trim().strip_prefix("# "))
        .unwrap_or("")
        .trim();
    let target = if input.image_base64.is_some() {
        "document"
    } else if input.destination == "auto" {
        infer(file, &fields, heading)
    } else {
        kind(&input.destination).context("알 수 없는 저장 위치")?
    };
    let title = fields
        .get("name")
        .filter(|_| target == "skill")
        .or_else(|| fields.get("title"))
        .map(String::as_str)
        .or_else(|| (!heading.is_empty()).then_some(heading))
        .or(input.package_name.as_deref())
        .unwrap_or(file);
    let title = title.lines().next().unwrap_or(file).trim();
    let tx = db.transaction_with_behavior(TransactionBehavior::Immediate)?;
    let mut metadata = json!({"source_file":file});
    if target == "skill" {
        for key in ["description", "trigger"] {
            if let Some(v) = fields.get(key) {
                metadata[key] = json!(v);
            }
        }
    }
    let image = input
        .image_base64
        .as_deref()
        .map(|s| STANDARD.decode(s))
        .transpose()?;
    let duplicate: Option<String> = if target == "document" {
        tx.query_row("SELECT d.id FROM documents d WHERE project_id=?1 AND title=?2 AND body=?3 AND deleted_at IS NULL
            AND (?4 IS NULL OR EXISTS(SELECT 1 FROM attachments WHERE document_id=d.id AND data=?4)) LIMIT 1",
            params![project,title,body,image], |row|row.get(0)).optional()?
    } else {
        tx.query_row("SELECT id FROM entries WHERE project_id=?1 AND kind=?2 AND title=?3 AND body=?4 LIMIT 1",
            params![project,target,title,body], |row|row.get(0)).optional()?
    };
    if let Some(id) = duplicate {
        return Ok(json!({"id":id,"kind":target,"title":title,"duplicate":true}));
    }
    let mut data = json!({"project_id":project,"title":title,"body":body,"metadata":metadata});
    let id = if target == "document" {
        let doc = documents::write(&tx, decode(data)?)?;
        if let Some(bytes) = image {
            let (mime, _) = attachments::classify(file, &bytes)?;
            ensure!(mime.starts_with("image/"), "이미지 형식을 확인해 주세요.");
            tx.execute(
                "INSERT INTO attachments (id,document_id,name,mime,data) VALUES(?1,?2,?3,?4,?5)",
                params![uuid::Uuid::new_v4().to_string(), doc.id, file, mime, bytes],
            )?;
        }
        doc.id
    } else {
        data["kind"] = json!(target);
        entries::write(&tx, decode(data)?)?.id
    };
    tx.commit()?;
    Ok(json!({"id":id,"title":title,"kind":target,"duplicate":false}))
}
