use std::path::Path;

use anyhow::{Context, Result, ensure};
use serde_json::{Value, json};

use crate::model::{Edge, Evidence, Node, Source, stable_id};
use crate::scan::Scanner;

const MAX_NODES: usize = 100_000;
const MAX_EDGES: usize = 500_000;

pub(crate) fn parse(text: &str, scanner: &Scanner, import_path: &str) -> Result<Source> {
    let data: Value = serde_json::from_str(text).context("Graphify JSON을 읽을 수 없습니다")?;
    let nodes = data
        .get("nodes")
        .and_then(Value::as_array)
        .context("Graphify nodes 배열이 필요합니다")?;
    let edges = data
        .get("links")
        .or_else(|| data.get("edges"))
        .and_then(Value::as_array)
        .context("Graphify links 또는 edges 배열이 필요합니다")?;
    ensure!(
        nodes.len() <= MAX_NODES && edges.len() <= MAX_EDGES,
        "Graphify 그래프 크기 제한을 초과했습니다"
    );
    let mut source = Source::default();
    let mut ids = std::collections::HashMap::new();

    for raw in nodes {
        let Some(id) = member(raw, &["id", "node_id", "key", "uid", "name"]).and_then(identifier)
        else {
            continue;
        };
        let label = string(
            raw,
            &["label", "display_name", "name", "title", "qualified_name"],
        )
        .unwrap_or(&id);
        let kind = string(raw, &["node_type", "kind", "type", "file_type", "category"])
            .unwrap_or("concept")
            .to_ascii_lowercase();
        let mut node = Node::new(
            stable_id("graphify", &format!("{import_path}\0{id}")),
            label,
            kind,
        );
        let original_path = string(raw, &["source_file", "file_path", "path", "file"]);
        node.path = original_path.and_then(|path| project_path(scanner, path));
        node.line = member(raw, &["source_location", "line", "start_line"]).and_then(line_number);
        node.end_line = member(raw, &["end_line"]).and_then(line_number);
        node.qualified_name = string(raw, &["qualified_name", "fqname"]).map(str::to_owned);
        node.sources.push(json!({
            "method": "graphify",
            "import_path": import_path,
            "original_id": id,
            "source_file": original_path,
            "source_location": raw.get("source_location"),
            "community": raw.get("community"),
            "schema_version": data.get("schema_version").or_else(|| data.get("version")),
        }));
        ids.insert(id, node.id.clone());
        source.nodes.push(node);
    }

    for raw in edges {
        let source_id = member(raw, &["source", "from", "src"]).and_then(identifier);
        let target_id = member(raw, &["target", "to", "dst"]).and_then(identifier);
        let (Some(from), Some(to)) = (
            source_id.as_ref().and_then(|id| ids.get(id)),
            target_id.as_ref().and_then(|id| ids.get(id)),
        ) else {
            continue;
        };
        let kind = relation_kind(
            string(raw, &["relation", "kind", "type", "predicate"]).unwrap_or("related_to"),
        );
        let raw_confidence = raw.get("confidence");
        let score = raw
            .get("confidence_score")
            .and_then(number)
            .or_else(|| raw_confidence.and_then(number));
        let confidence = raw_confidence
            .and_then(Value::as_str)
            .filter(|value| value.parse::<f64>().is_err())
            .map(str::to_ascii_lowercase)
            .unwrap_or_else(|| {
                if score.is_some() {
                    "inferred"
                } else {
                    "unknown"
                }
                .into()
            });
        let inferred = !matches!(
            confidence.as_str(),
            "extracted" | "explicit" | "observed" | "user"
        );
        let score = score
            .unwrap_or(if inferred { 0.5 } else { 1.0 })
            .clamp(0.0, 1.0);
        let original_path = string(raw, &["source_file", "file_path", "path", "file"]);
        let evidence = Evidence {
            method: "graphify".into(),
            confidence,
            confidence_score: score,
            inferred,
            path: original_path.and_then(|path| project_path(scanner, path)),
            line: member(raw, &["source_location", "line", "start_line"]).and_then(line_number),
            detail: string(raw, &["evidence", "description", "reason"]).map(str::to_owned),
            original: Some(json!({
                "import_path": import_path,
                "source": source_id,
                "target": target_id,
                "source_file": original_path,
                "source_location": raw.get("source_location"),
                "confidence": raw_confidence,
                "confidence_score": raw.get("confidence_score"),
                "also_seen": raw.get("also_seen"),
                "commit": raw.get("commit"),
            })),
        };
        source.edges.push(Edge::new(from, to, &kind, evidence));
    }
    Ok(source)
}

fn project_path(scanner: &Scanner, path: &str) -> Option<String> {
    let cleaned = path.replace('\\', "/");
    scanner.relative(Path::new(&cleaned)).ok()
}

fn member<'a>(value: &'a Value, keys: &[&str]) -> Option<&'a Value> {
    keys.iter()
        .filter_map(|key| value.get(key))
        .find(|value| !value.is_null())
}

fn string<'a>(value: &'a Value, keys: &[&str]) -> Option<&'a str> {
    keys.iter()
        .filter_map(|key| value.get(key)?.as_str())
        .find(|value| !value.trim().is_empty())
}

fn identifier(value: &Value) -> Option<String> {
    match value {
        Value::String(text) if !text.is_empty() => Some(text.clone()),
        Value::Number(number) => Some(number.to_string()),
        Value::Object(_) => member(value, &["id", "key", "node_id", "name"]).and_then(identifier),
        _ => None,
    }
}

fn line_number(value: &Value) -> Option<usize> {
    if let Some(number) = value.as_u64() {
        return usize::try_from(number).ok().filter(|line| *line > 0);
    }
    let text = value.as_str()?;
    text.split(|ch: char| !ch.is_ascii_digit())
        .find(|part| !part.is_empty())?
        .parse()
        .ok()
}

fn number(value: &Value) -> Option<f64> {
    value
        .as_f64()
        .or_else(|| value.as_str()?.parse().ok())
        .filter(|score| score.is_finite())
}

fn relation_kind(value: &str) -> String {
    let relation = value.trim().to_lowercase().replace(['-', ' '], "_");
    match relation.as_str() {
        "call" => "calls".into(),
        "import" => "imports".into(),
        "export" => "exports".into(),
        "reference" => "references".into(),
        "relates" | "related" | "semantic_similar_to" | "semantically_similar_to" => {
            "related_to".into()
        }
        "depend" | "depends" => "depends_on".into(),
        "implement" => "implements".into(),
        "extend" => "extends".into(),
        _ => relation.chars().take(64).collect(),
    }
}
