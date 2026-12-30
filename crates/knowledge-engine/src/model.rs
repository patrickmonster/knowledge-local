use serde::{Deserialize, Serialize};
use serde_json::Value;

#[derive(Debug, Default, Clone, Serialize, Deserialize)]
pub(crate) struct Node {
    pub id: String,
    pub label: String,
    pub kind: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub path: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub line: Option<usize>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub end_line: Option<usize>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub language: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub qualified_name: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub arity: Option<usize>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub signature: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub documentation: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub content_hash: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub document_id: Option<String>,
    #[serde(skip_serializing_if = "Vec::is_empty", default)]
    pub sources: Vec<Value>,
}

impl Node {
    pub fn new(id: impl Into<String>, label: impl Into<String>, kind: impl Into<String>) -> Self {
        Self {
            id: id.into(),
            label: label.into(),
            kind: kind.into(),
            ..Self::default()
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub(crate) struct Evidence {
    pub method: String,
    pub confidence: String,
    pub confidence_score: f64,
    pub inferred: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub path: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub line: Option<usize>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub detail: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub original: Option<Value>,
}

impl Evidence {
    pub fn observed(method: &str, path: Option<&str>, line: Option<usize>) -> Self {
        Self {
            method: method.into(),
            confidence: "extracted".into(),
            confidence_score: 1.0,
            inferred: false,
            path: path.map(str::to_owned),
            line,
            detail: None,
            original: None,
        }
    }

    pub fn infer(&mut self, ambiguous: bool) {
        self.inferred = true;
        self.confidence = if ambiguous { "ambiguous" } else { "inferred" }.into();
        self.confidence_score = if ambiguous { 0.35 } else { 0.7 };
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub(crate) struct Edge {
    pub source: String,
    pub target: String,
    pub kind: String,
    pub resolved: bool,
    pub evidence: Vec<Evidence>,
}

impl Edge {
    pub fn new(source: &str, target: &str, kind: &str, evidence: Evidence) -> Self {
        Self {
            source: source.into(),
            target: target.into(),
            kind: kind.into(),
            resolved: true,
            evidence: vec![evidence],
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub(crate) struct Reference {
    pub owner: String,
    pub target: String,
    pub kind: String,
    pub evidence: Evidence,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub arity: Option<usize>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub alias: Option<String>,
}

#[derive(Debug, Default, Serialize, Deserialize)]
pub(crate) struct Source {
    pub nodes: Vec<Node>,
    pub edges: Vec<Edge>,
    pub references: Vec<Reference>,
    pub syntax_error: bool,
    #[serde(default)]
    pub extraction_error: bool,
    #[serde(skip)]
    pub chunks: Vec<Chunk>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub(crate) struct Chunk {
    pub id: String,
    pub node_id: String,
    pub title: String,
    pub body: String,
    pub kind: String,
    pub scope: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub path: Option<String>,
    pub line: usize,
    pub end_line: usize,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub document_id: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub revision: Option<Value>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub updated_at: Option<Value>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub section: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub location: Option<Location>,
}

#[derive(Debug, Serialize, Deserialize)]
pub(crate) struct Document {
    pub id: String,
    pub title: String,
    #[serde(default, alias = "content")]
    pub body: String,
    #[serde(default)]
    pub kind: String,
    #[serde(default, alias = "source_path")]
    pub path: Option<String>,
    #[serde(default)]
    pub revision: Option<Value>,
    #[serde(default)]
    pub updated_at: Option<Value>,
    #[serde(default)]
    pub tags: Vec<String>,
    #[serde(default, alias = "related_documents")]
    pub document_links: Vec<Value>,
    #[serde(default, alias = "related_code")]
    pub code_links: Vec<Value>,
}

pub(crate) fn stable_id(prefix: &str, identity: &str) -> String {
    format!(
        "{prefix}:{}",
        &blake3::hash(identity.as_bytes()).to_hex()[..24]
    )
}

pub(crate) fn file_id(path: &str) -> String {
    format!("file:{path}")
}

pub(crate) fn document_id(id: &str) -> String {
    format!("document:{id}")
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub(crate) struct Location {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub page: Option<u32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub paragraph: Option<usize>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub sheet: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub row: Option<usize>,
}
