use std::sync::LazyLock;

use regex::Regex;

use crate::model::{
    Chunk, Document, Edge, Evidence, Node, Reference, Source, document_id, stable_id,
};
use crate::scan::normalized_relative;

const CHUNK_CHARS: usize = 1536;
const OVERLAP_CHARS: usize = 192;

pub(crate) struct Passage<'a> {
    pub node: &'a Node,
    pub text: &'a str,
    pub line: usize,
    pub scope: &'a str,
    pub document: Option<&'a Document>,
    pub section: Option<&'a str>,
}

pub(crate) fn split(passage: Passage<'_>) -> Vec<Chunk> {
    let text = passage.text;
    let mut chunks = Vec::new();
    let mut start = 0;
    let mut line = passage.line;
    while start < text.len() {
        let rest = &text[start..];
        let cutoff = nth_char(rest, CHUNK_CHARS);
        let end = if cutoff == rest.len() {
            cutoff
        } else {
            let preferred = nth_char(rest, CHUNK_CHARS * 3 / 4);
            rest[preferred..cutoff]
                .rfind(char::is_whitespace)
                .map_or(cutoff, |position| preferred + position)
        };
        let slice = &rest[..end];
        let body = slice.trim();
        if !body.is_empty() {
            let trimmed_start = slice.len() - slice.trim_start().len();
            let body_line = line + newline_count(&slice[..trimmed_start]);
            let section = passage.section.filter(|section| !section.is_empty());
            let identity = format!("{}:{body_line}:{body}", passage.node.id);
            chunks.push(Chunk {
                id: stable_id("chunk", &identity),
                node_id: passage.node.id.clone(),
                title: section.unwrap_or(&passage.node.label).to_owned(),
                body: body.to_owned(),
                kind: passage.node.kind.clone(),
                scope: passage.scope.into(),
                path: passage.node.path.clone(),
                line: body_line,
                end_line: body_line + newline_count(body),
                document_id: passage.node.document_id.clone(),
                revision: passage.document.and_then(|doc| doc.revision.clone()),
                updated_at: passage.document.and_then(|doc| doc.updated_at.clone()),
                section: section.map(str::to_owned),
                location: None,
            });
        }
        if end == rest.len() {
            break;
        }
        let overlap = slice
            .char_indices()
            .rev()
            .nth(OVERLAP_CHARS - 1)
            .map_or(end, |(offset, _)| offset);
        let advance = if overlap == 0 { end } else { overlap };
        line += newline_count(&rest[..advance]);
        start += advance;
    }
    chunks
}

fn nth_char(text: &str, index: usize) -> usize {
    text.char_indices()
        .nth(index)
        .map_or(text.len(), |(position, _)| position)
}

pub(crate) fn newline_count(text: &str) -> usize {
    text.as_bytes()
        .iter()
        .filter(|&&byte| byte == b'\n')
        .count()
}

fn headings(text: &str) -> Vec<(usize, usize, &str)> {
    let mut result = Vec::new();
    let mut offset = 0;
    let mut fence = None;
    for (index, line) in text.split_inclusive('\n').enumerate() {
        let trimmed = line.trim_start();
        let marker = trimmed
            .as_bytes()
            .first()
            .copied()
            .filter(|ch| matches!(ch, b'`' | b'~'));
        if let Some(marker) = marker {
            let width = trimmed.bytes().take_while(|&ch| ch == marker).count();
            if width >= 3 {
                match fence {
                    None => fence = Some((marker, width)),
                    Some((open, min_width)) if marker == open && width >= min_width => fence = None,
                    _ => {}
                }
            }
        }
        if fence.is_none() {
            let prefix = trimmed.bytes().take_while(|&ch| ch == b'#').count();
            if (1..=6).contains(&prefix)
                && trimmed
                    .as_bytes()
                    .get(prefix)
                    .is_some_and(u8::is_ascii_whitespace)
            {
                let title = trimmed[prefix..].trim().trim_end_matches('#').trim_end();
                if !title.is_empty() {
                    result.push((offset, index + 1, title));
                }
            }
        }
        offset += line.len();
    }
    result
}

pub(crate) fn markdown(source: &mut Source, node: &Node, text: &str, document: Option<&Document>) {
    let mut sections = headings(text);
    if sections.first().is_none_or(|section| section.0 > 0) {
        sections.insert(0, (0, 1, ""));
    }
    for (position, &(start, line, section)) in sections.iter().enumerate() {
        let end = sections
            .get(position + 1)
            .map_or(text.len(), |section| section.0);
        source.chunks.extend(split(Passage {
            node,
            text: &text[start..end],
            line,
            scope: "document",
            document,
            section: Some(section),
        }));
    }
    source.references.extend(markdown_references(node, text));
}

static MARKDOWN_LINKS: LazyLock<Option<Regex>> = LazyLock::new(|| {
    Regex::new(r#"\[\[([^\]\n]+)\]\]|\]\(<?([^\s)>\n]+)>?(?:\s+"[^"\n]*")?\)|`([^`\n]+)`"#).ok()
});

fn markdown_references(node: &Node, text: &str) -> Vec<Reference> {
    let mut result = Vec::new();
    let Some(pattern) = MARKDOWN_LINKS.as_ref() else {
        return result;
    };
    let mut last_end = 0;
    let mut line = 1;
    for capture in pattern.captures_iter(text) {
        let Some(found) = capture.get(0) else {
            continue;
        };
        line += newline_count(&text[last_end..found.start()]);
        last_end = found.start();
        let wiki = capture
            .get(1)
            .map(|item| item.as_str().split('|').next().unwrap_or(""));
        let link = capture.get(2).map(|item| item.as_str());
        let code = capture.get(3).map(|item| item.as_str());
        let Some(target) = wiki.or(link).or(code).map(str::trim) else {
            continue;
        };
        if target.is_empty()
            || target.starts_with('#')
            || target.contains("://")
            || target.len() > 256
        {
            continue;
        }
        let mut evidence = Evidence::observed("markdown", node.path.as_deref(), Some(line));
        evidence.detail = Some(target.into());
        result.push(Reference {
            arity: None,
            alias: None,
            owner: node.id.clone(),
            target: target.into(),
            kind: if code.is_some() {
                "documents"
            } else {
                "references"
            }
            .into(),
            evidence,
        });
    }
    result
}

pub(crate) fn collection_document(project_id: &str, document: &Document) -> Source {
    let mut source = Source::default();
    let kind = match document.kind.to_lowercase().as_str() {
        "decision" | "task" | "issue" | "memory" | "commit" | "feature" => {
            document.kind.to_lowercase()
        }
        _ => "document".into(),
    };
    let mut node = Node::new(document_id(&document.id), &document.title, kind);
    node.document_id = Some(document.id.clone());
    node.path = document
        .path
        .as_deref()
        .and_then(|path| normalized_relative(path.as_ref()));
    node.line = Some(1);
    node.end_line = Some(newline_count(&document.body) + 1);
    markdown(&mut source, &node, &document.body, Some(document));
    if source.chunks.is_empty() {
        source.chunks.extend(split(Passage {
            node: &node,
            text: &document.title,
            line: 1,
            scope: "document",
            document: Some(document),
            section: None,
        }));
    }
    let evidence = Evidence::observed("document", node.path.as_deref(), None);
    source.edges.push(Edge::new(
        project_id,
        &node.id,
        "contains",
        evidence.clone(),
    ));
    for (kind, items) in [
        ("references", &document.document_links),
        ("documents", &document.code_links),
    ] {
        for item in items {
            let target = item.as_str().or_else(|| {
                ["target_id", "document_id", "id", "path", "symbol"]
                    .into_iter()
                    .find_map(|key| item.get(key).and_then(|value| value.as_str()))
            });
            if let Some(target) = target {
                let mut evidence = evidence.clone();
                evidence.method = "user".into();
                evidence.detail = Some(target.into());
                source.references.push(Reference {
                    arity: None,
                    alias: None,
                    owner: node.id.clone(),
                    target: target.into(),
                    kind: kind.into(),
                    evidence,
                });
            }
        }
    }
    source.nodes.push(node);
    source
}
