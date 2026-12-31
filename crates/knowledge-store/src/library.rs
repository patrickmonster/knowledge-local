use super::{ProjectId, entries, require_project};
use anyhow::{Result, ensure};
use regex::Regex;
use rusqlite::{Connection, TransactionBehavior, params};
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value, json};
use std::{
    collections::{BTreeMap, HashSet},
    sync::LazyLock,
};

static PLACEHOLDER: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"\{\{\s*([a-z][a-z0-9_]*)\s*\}\}").unwrap());
static SLUG: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"^[a-z0-9][a-z0-9-]{0,62}$").unwrap());
static ARGUMENT: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"^[a-z][a-z0-9_]{0,62}$").unwrap());

#[derive(Clone, Deserialize, Serialize)]
struct Argument {
    name: String,
    #[serde(default)]
    description: String,
    #[serde(default)]
    required: bool,
}

fn normalized(value: &str) -> String {
    value
        .chars()
        .filter(|c| c.is_alphanumeric())
        .flat_map(char::to_lowercase)
        .collect()
}

pub(super) fn validate(
    connection: &Connection,
    project_id: &str,
    id: Option<&str>,
    body: &str,
    metadata: &mut Map<String, Value>,
) -> Result<()> {
    if !["name", "triggers", "arguments"]
        .iter()
        .any(|key| metadata.contains_key(*key))
    {
        return Ok(());
    }
    let name = metadata
        .get("name")
        .and_then(Value::as_str)
        .unwrap_or_default();
    ensure!(
        SLUG.is_match(name),
        "Prompt name must be a lowercase slug of up to 63 characters"
    );
    ensure!(
        (1..=20000).contains(&body.chars().count()),
        "Enter a prompt body of up to 20000 characters"
    );
    ensure!(
        metadata
            .get("description")
            .and_then(Value::as_str)
            .unwrap_or_default()
            .chars()
            .count()
            <= 1000,
        "Use up to 1000 characters for the prompt description"
    );
    let exists: bool = connection.query_row(
        "SELECT EXISTS(SELECT 1 FROM entries WHERE project_id = ?1 AND kind = 'prompt'
         AND (?2 IS NULL OR id <> ?2) AND metadata ->> '$.name' = ?3)",
        params![project_id, id, name],
        |row| row.get(0),
    )?;
    ensure!(!exists, "This prompt name is already in use");
    let mut triggers: Vec<String> = metadata
        .get("triggers")
        .cloned()
        .map(serde_json::from_value)
        .transpose()?
        .unwrap_or_default();
    ensure!(triggers.len() <= 10, "Use up to 10 trigger aliases");
    let mut seen = HashSet::new();
    for trigger in &triggers {
        ensure!(
            trigger.chars().count() <= 100 && !normalized(trigger).is_empty(),
            "Invalid trigger alias"
        );
    }
    triggers.retain(|trigger| seen.insert(normalized(trigger)));
    let arguments: Vec<Argument> = metadata
        .get("arguments")
        .cloned()
        .map(serde_json::from_value)
        .transpose()?
        .unwrap_or_default();
    ensure!(arguments.len() <= 10, "Use up to 10 prompt variables");
    let mut names = HashSet::new();
    for argument in &arguments {
        ensure!(
            ARGUMENT.is_match(&argument.name)
                && argument.description.chars().count() <= 200
                && names.insert(argument.name.as_str()),
            "Invalid or duplicate prompt variable"
        );
    }
    for capture in PLACEHOLDER.captures_iter(body) {
        ensure!(
            names.contains(&capture[1]),
            "Undeclared prompt variable: {}",
            &capture[1]
        );
    }
    let remainder = PLACEHOLDER.replace_all(body, "");
    ensure!(
        !remainder.contains("{{") && !remainder.contains("}}"),
        "Invalid prompt variable syntax"
    );
    metadata.insert("triggers".into(), json!(triggers));
    metadata.insert("arguments".into(), json!(arguments));
    Ok(())
}

fn active(connection: &Connection, project_id: &str) -> Result<Vec<entries::Entry>> {
    require_project(connection, project_id)?;
    let mut statement = connection.prepare(&format!(
        "{} WHERE project_id = ?1 AND kind = 'prompt' AND status = 'active' AND json_extract(metadata,'$.enabled') IS NOT 0 ORDER BY title, id",
        entries::SELECT_ENTRY
    ))?;
    let rows = statement
        .query_map([project_id], entries::entry)?
        .collect::<rusqlite::Result<_>>()?;
    Ok(rows)
}

pub(super) fn summary(entry: &entries::Entry) -> Value {
    let triggers = entry
        .metadata
        .get("triggers")
        .cloned()
        .or_else(|| {
            entry
                .metadata
                .get("trigger")
                .and_then(Value::as_str)
                .map(|s| json!([s]))
        })
        .unwrap_or(json!([]));
    json!({"id": entry.id, "name": entry.metadata.get("name").and_then(Value::as_str).unwrap_or(&entry.title),
           "title": entry.title, "description": entry.metadata.get("description"),
           "triggers": triggers,
           "arguments": entry.metadata.get("arguments").cloned().unwrap_or(json!([]))})
}

pub(super) fn callable(connection: &Connection, input: ProjectId) -> Result<Value> {
    Ok(json!(
        active(connection, &input.project_id)?
            .iter()
            .map(summary)
            .collect::<Vec<_>>()
    ))
}

#[derive(Deserialize)]
pub(super) struct PromptInput {
    project_id: String,
    #[serde(alias = "prompt_id")]
    id: Option<String>,
    name: Option<String>,
    request: Option<String>,
    #[serde(default)]
    arguments: BTreeMap<String, String>,
}

fn terms(value: &str) -> Vec<String> {
    value
        .split(|c: char| !c.is_alphanumeric())
        .filter(|word| !word.is_empty())
        .map(|word| {
            let stem = [
                "해주세요",
                "해줘",
                "하기",
                "에서",
                "으로",
                "를",
                "을",
                "이",
                "가",
                "는",
                "은",
                "의",
                "로",
            ]
            .iter()
            .find_map(|suffix| {
                word.strip_suffix(suffix)
                    .filter(|stem| stem.chars().count() >= 2)
            })
            .unwrap_or(word);
            match stem {
                "점검" | "검사" => "확인".into(),
                _ => stem.to_lowercase(),
            }
        })
        .collect()
}

fn match_score(request: &str, request_terms: &[String], alias: &str) -> u8 {
    let alias_key = normalized(alias);
    if alias_key.is_empty() {
        return 0;
    }
    if request == alias_key {
        return 3;
    }
    let alias_terms = terms(alias);
    if request_terms
        .windows(alias_terms.len())
        .any(|words| words == alias_terms)
    {
        return 2;
    }
    // Reordered or separated keywords must each occur, including repeated words.
    if alias_terms.len() >= 2
        && alias_terms.iter().all(|word| {
            request_terms
                .iter()
                .filter(|candidate| *candidate == word)
                .count()
                >= alias_terms
                    .iter()
                    .filter(|candidate| *candidate == word)
                    .count()
        })
    {
        return 1;
    }
    // Preserve Korean aliases typed without spaces inside a longer request.
    if alias_key.chars().count() >= 4
        && alias_key.chars().all(|c| ('가'..='힣').contains(&c))
        && request.contains(&alias_key)
    {
        return 1;
    }
    0
}

pub(super) fn prompt(connection: &Connection, input: PromptInput) -> Result<Value> {
    ensure!(
        [
            input.id.is_some(),
            input.name.is_some(),
            input.request.is_some()
        ]
        .into_iter()
        .filter(|set| *set)
        .count()
            == 1,
        "Choose a prompt ID, name or natural-language request"
    );
    let raw_request = input.request.as_deref().unwrap_or_default();
    ensure!(
        raw_request.chars().count() <= 1000,
        "Use up to 1000 characters for the request"
    );
    let request = normalized(raw_request);
    let request_terms = terms(raw_request);
    let scored: Vec<_> = active(connection, &input.project_id)?
        .into_iter()
        .filter_map(|entry| {
            let info = summary(&entry);
            let name = info["name"].as_str().unwrap_or_default();
            let score = if let Some(id) = &input.id {
                u8::from(&entry.id == id)
            } else if let Some(wanted) = &input.name {
                u8::from(name == wanted)
            } else {
                [name, &entry.title]
                    .into_iter()
                    .chain(
                        info["triggers"]
                            .as_array()
                            .into_iter()
                            .flatten()
                            .filter_map(Value::as_str),
                    )
                    .map(|alias| match_score(&request, &request_terms, alias))
                    .max()
                    .unwrap_or(0)
            };
            (score > 0).then_some((score, entry))
        })
        .collect();
    let best = scored.iter().map(|(score, _)| *score).max().unwrap_or(0);
    let mut candidates = scored
        .into_iter()
        .filter(|(score, _)| *score == best)
        .map(|(_, entry)| entry);
    let Some(entry) = candidates.next() else {
        ensure!(input.request.is_some(), "Active prompt not found");
        return Ok(json!({"matched": false}));
    };
    let remaining: Vec<_> = candidates.map(|entry| summary(&entry)).collect();
    if !remaining.is_empty() {
        return Ok(
            json!({"matched": false, "candidates": std::iter::once(summary(&entry)).chain(remaining).collect::<Vec<_>>()}),
        );
    }
    let info = summary(&entry);
    let declarations: Vec<Argument> = serde_json::from_value(info["arguments"].clone())?;
    for (name, value) in &input.arguments {
        ensure!(
            declarations.iter().any(|arg| &arg.name == name) && value.chars().count() <= 4000,
            "Unknown or oversized prompt argument: {name}"
        );
    }
    let missing: Vec<_> = declarations
        .iter()
        .filter(|arg| {
            arg.required
                && input
                    .arguments
                    .get(&arg.name)
                    .is_none_or(|value| value.trim().is_empty())
        })
        .map(|arg| &arg.name)
        .collect();
    let instructions = PLACEHOLDER.replace_all(&entry.body, |capture: &regex::Captures<'_>| {
        let name = &capture[1];
        if missing.iter().any(|arg| arg.as_str() == name)
            || !declarations.iter().any(|arg| arg.name == name)
        {
            capture[0].to_owned()
        } else {
            input.arguments.get(name).cloned().unwrap_or_default()
        }
    });
    let mut response = super::encode(&entry)?;
    response["matched"] = json!(true);
    response["prompt"] = info;
    response["instructions"] = json!(instructions);
    response["missing_arguments"] = json!(missing);
    Ok(response)
}

pub(super) fn active_rules(connection: &Connection, input: ProjectId) -> Result<Value> {
    require_project(connection, &input.project_id)?;
    let mut statement = connection.prepare(&format!(
        "{} WHERE project_id = ?1 AND kind = 'rule' AND status = 'active'
         AND json_extract(metadata, '$.enabled') IS NOT 0 ORDER BY updated_at DESC, id",
        entries::SELECT_ENTRY
    ))?;
    let rules = statement
        .query_map([input.project_id], entries::entry)?
        .collect::<rusqlite::Result<Vec<_>>>()?;
    super::encode(rules)
}

#[derive(Deserialize)]
pub(super) struct CopyInput {
    project_id: String,
    target_project_id: String,
    ids: Option<Vec<String>>,
    category: Option<String>,
}

pub(super) fn copy_rules(connection: &mut Connection, input: CopyInput) -> Result<Value> {
    ensure!(
        input.project_id != input.target_project_id,
        "Choose a different destination project"
    );
    let tx = connection.transaction_with_behavior(TransactionBehavior::Immediate)?;
    require_project(&tx, &input.project_id)?;
    require_project(&tx, &input.target_project_id)?;
    let rules = {
        let mut statement = tx.prepare(&format!(
            "{} WHERE project_id = ?1 AND kind = 'rule'
            AND (?2 IS NULL OR COALESCE(NULLIF(metadata ->> '$.category', ''), 'other') = ?2) ORDER BY id",
            entries::SELECT_ENTRY
        ))?;
        statement
            .query_map(params![input.project_id, input.category], entries::entry)?
            .collect::<rusqlite::Result<Vec<_>>>()?
    };
    let mut copied = Vec::new();
    for mut rule in rules {
        if input
            .ids
            .as_ref()
            .is_some_and(|ids| !ids.contains(&rule.id))
        {
            continue;
        }
        if rule.metadata.get("category").is_none_or(|category| {
            category.is_null()
                || category
                    .as_str()
                    .is_some_and(|value| value.trim().is_empty())
        }) {
            rule.metadata.insert("category".into(), json!("other"));
        }
        let duplicate: bool = tx.query_row(
            "SELECT EXISTS(SELECT 1 FROM entries WHERE project_id = ?1
            AND kind = 'rule' AND title = ?2 AND body = ?3 AND status = ?4 AND metadata = ?5)",
            params![
                input.target_project_id,
                rule.title,
                rule.body,
                rule.status,
                serde_json::to_string(&rule.metadata)?
            ],
            |row| row.get(0),
        )?;
        if duplicate {
            continue;
        }
        copied.push(entries::write(
            &tx,
            entries::SaveInput {
                project_id: input.target_project_id.clone(),
                kind: "rule".into(),
                id: None,
                revision: None,
                title: rule.title,
                body: rule.body,
                status: Some(rule.status),
                metadata: rule.metadata,
                details: Map::new(),
            },
        )?);
    }
    tx.commit()?;
    Ok(json!({"copied": copied}))
}
