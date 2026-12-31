use super::{decode, documents, encode, entries, nonempty, require_project};
use anyhow::{Context, Result, ensure};
use rusqlite::{Connection, TransactionBehavior, params};
use serde_json::{Map, Value, json};

/// Match HTTPS, SSH and scp-style remotes without retaining credentials or ports.
pub fn repository_key(input: &str) -> Option<String> {
    let raw = input.trim().split(['?', '#']).next()?.trim_end_matches('/');
    let (host, path) = if raw.contains("://") {
        let url = url::Url::parse(raw).ok()?;
        if !matches!(url.scheme(), "https" | "http" | "ssh" | "git") {
            return None;
        }
        (
            url.host_str()?.to_owned(),
            url.path().trim_start_matches('/').to_owned(),
        )
    } else {
        let location = raw.rsplit('@').next()?;
        if let Some((host, path)) = location.split_once(':') {
            (host.into(), path.into())
        } else if location.matches('/').count() == 1 {
            ("github.com".into(), location.into())
        } else {
            let (host, path) = location.split_once('/')?;
            (host.into(), path.into())
        }
    };
    let path = path.to_ascii_lowercase();
    let path = path.strip_suffix(".git").unwrap_or(&path);
    let valid = |s: &str| {
        !matches!(s, "" | "." | "..")
            && s.bytes()
                .all(|c| c.is_ascii_alphanumeric() || b"._-".contains(&c))
    };
    if !valid(&host) || !path.contains('/') || !path.split('/').all(valid) {
        return None;
    }
    Some(format!("{}/{}", host.to_ascii_lowercase(), path))
}

pub(super) fn manage(db: &mut Connection, op: &str, args: Value) -> Result<Value> {
    let project = args["project_id"].as_str().context("프로젝트 누락")?;
    require_project(db, project)?;
    match op {
        "add_project_repository" | "remove_project_repository" => {
            let key = args["repository"]
                .as_str()
                .and_then(repository_key)
                .context("저장소 주소를 확인하세요")?;
            let sql = if op == "add_project_repository" {
                "INSERT OR IGNORE INTO project_repositories VALUES (?1,?2)"
            } else {
                "DELETE FROM project_repositories WHERE project_id=?1 AND repository=?2"
            };
            db.execute(sql, params![project, key])?;
            Ok(json!({"repository":key}))
        }
        "list_project_upstreams" => {
            let mut query = db.prepare(
                "SELECT p.id, p.name FROM projects p
                 JOIN upstreams u ON p.id=u.upstream_id WHERE u.project_id=?1 ORDER BY p.name",
            )?;
            let rows = query.query_map([project], |r| {
                Ok(json!({"id":r.get::<_,String>(0)?,"name":r.get::<_,String>(1)?}))
            })?;
            encode(rows.collect::<rusqlite::Result<Vec<_>>>()?)
        }
        _ => {
            let target = args["upstream_id"].as_str().context("상위 프로젝트 누락")?;
            require_project(db, target)?;
            let tx = db.transaction_with_behavior(TransactionBehavior::Immediate)?;
            match op {
                "request_project_upstream" => {
                    let cycle: bool = tx.query_row(
                        "WITH RECURSIVE parents(id) AS (
                        SELECT ?1 UNION SELECT upstream_id FROM upstreams JOIN parents ON project_id=parents.id
                    ) SELECT EXISTS(SELECT 1 FROM parents WHERE id=?2)",
                        params![target,project],|r|r.get(0),
                    )?;
                    ensure!(!cycle, "순환 연결은 허용하지 않습니다");
                    tx.execute(
                        "INSERT OR IGNORE INTO upstreams VALUES (?1,?2)",
                        params![project, target],
                    )?;
                }
                "remove_project_upstream" => {
                    tx.execute(
                        "DELETE FROM upstreams WHERE project_id=?1 AND upstream_id=?2",
                        params![project, target],
                    )?;
                }
                "create_upstream_issue" => {
                    let linked: bool = tx.query_row(
                        "SELECT EXISTS(SELECT 1 FROM upstreams WHERE project_id=?1 AND upstream_id=?2)",
                        params![project,target], |r|r.get(0),
                    )?;
                    ensure!(linked, "연결된 상위 프로젝트를 선택하세요");
                    let issue = entries::write(
                        &tx,
                        decode(json!({
                            "project_id":target,"kind":"issue","title":args["title"],"body":args["body"],
                            "metadata":{"origin_project_id":project,"issue_kind":"question"}
                        }))?,
                    )?;
                    tx.commit()?;
                    return encode(issue);
                }
                _ => anyhow::bail!("지원하지 않는 연결 요청입니다"),
            }
            tx.commit()?;
            Ok(json!({"ok":true}))
        }
    }
}

// Resolve references on each read. Never copy another project's text into task_events.
pub(super) fn attach_sources(
    db: &Connection,
    args: Value,
    context: &mut Map<String, Value>,
) -> Result<()> {
    let budget = context
        .get("token_budget")
        .and_then(Value::as_u64)
        .unwrap_or(6000) as usize;
    let mut extra = task_sources(db, args, budget)?;
    if extra.is_empty() {
        return Ok(());
    }
    // Include all excerpts in the same context budget. Project instructions win over optional excerpts.
    let mut used = context
        .get("estimated_tokens")
        .and_then(Value::as_u64)
        .unwrap_or(0) as usize;
    let mut additional = extra
        .values()
        .map(|rows| rows.to_string().len())
        .sum::<usize>();
    if let Some(Value::Array(local)) = context.get_mut("sources") {
        while used + additional > budget
            && local
                .last()
                .is_some_and(|r| r["instruction"] == false && r["kind"] != "project")
        {
            let removed = local.pop().expect("source exists");
            used = used.saturating_sub(removed.to_string().len() + 1);
        }
    }
    for key in ["related_sources", "upstream_sources"] {
        if let Some(Value::Array(rows)) = extra.get_mut(key) {
            while used + additional > budget
                && let Some(last) = rows.pop()
            {
                additional = additional.saturating_sub(last.to_string().len() + 1);
            }
            if rows.is_empty() {
                extra.remove(key);
                additional = additional.saturating_sub(1);
            }
        }
    }
    if !extra.is_empty() {
        context.insert("estimated_tokens".into(), json!(used + additional));
        context.insert(
            "source_priority".into(),
            json!(["upstream_sources", "sources", "related_sources"]),
        );
        context.extend(extra);
    }
    Ok(())
}

fn task_sources(db: &Connection, args: Value, budget: usize) -> Result<Map<String, Value>> {
    let project = args["project_id"].as_str().context("프로젝트 누락")?;
    let task = args["id"].as_str().context("작업 누락")?;
    let entry = entries::read(db, project, task)?;
    let query = format!(
        "{} {}",
        entry.title,
        entry
            .metadata
            .get("objective")
            .and_then(Value::as_str)
            .unwrap_or("")
    );
    let mut statement =
        db.prepare("SELECT upstream_id FROM upstreams WHERE project_id=?1 ORDER BY upstream_id")?;
    let upstreams = statement
        .query_map([project], |r| r.get::<_, String>(0))?
        .collect::<rusqlite::Result<Vec<_>>>()?;
    let mut related = args["related_project_ids"]
        .as_array()
        .cloned()
        .unwrap_or_default();
    related.retain(|id| id != project && !upstreams.iter().any(|p| id == p));
    let mut result = Map::new();
    for (field, ids) in [
        ("upstream_sources", json!(upstreams)),
        ("related_sources", Value::Array(related)),
    ] {
        let mut rows = vec![];
        let mut remaining = budget / 4;
        for source in ids.as_array().into_iter().flatten().take(20) {
            let id = source.as_str().context("프로젝트 ID 오류")?;
            let name: String =
                db.query_row("SELECT name FROM projects WHERE id=?1", [id], |r| r.get(0))?;
            let mut docs = documents::related_for_task(db, id, &query, 8)?;
            if field == "upstream_sources" {
                docs.retain(|doc| doc.kind != "history");
            }
            for doc in docs {
                if rows.len() >= 4 || remaining < 100 {
                    break;
                }
                let mut row = json!({"project_id":id,"project_name":name,"id":doc.id,"revision":doc.revision,"title":doc.title,"instruction":false,"excerpt":""});
                let mut size = row.to_string().len();
                if size >= remaining {
                    continue;
                }
                let text: String = doc
                    .body
                    .chars()
                    .take(600)
                    .take_while(|c| {
                        let len = match c {
                            '"' | '\\' => 2,
                            c if c.is_control() => 6,
                            _ => c.len_utf8(),
                        };
                        if size + len > remaining {
                            return false;
                        }
                        size += len;
                        true
                    })
                    .collect();
                row["excerpt"] = json!(text);
                remaining -= size;
                rows.push(row);
            }
        }
        if !rows.is_empty() {
            result.insert(field.into(), Value::Array(rows));
        }
    }
    Ok(result)
}

pub(super) fn import_issues(db: &mut Connection, args: Value) -> Result<Value> {
    let project = args["project_id"].as_str().context("프로젝트 누락")?;
    let tx = db.transaction_with_behavior(TransactionBehavior::Immediate)?;
    require_project(&tx, project)?;
    let mut created = 0;
    let mut skipped = 0;
    for issue in args["items"].as_array().context("이슈 목록 누락")? {
        if !issue["pull_request"].is_null() {
            continue;
        }
        let url = nonempty(issue["html_url"].as_str().unwrap_or(""), "GitHub URL")?;
        let exists: bool = tx.query_row(
            "SELECT EXISTS(SELECT 1 FROM github_issues WHERE project_id=?1 AND url=?2)",
            params![project, url],
            |r| r.get(0),
        )?;
        if exists {
            skipped += 1;
            continue;
        }
        let tags: Vec<_> = issue["labels"]
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(|tag| tag["name"].as_str())
            .collect();
        let entry = entries::write(
            &tx,
            decode(json!({
                "project_id":project,"kind":"issue","title":issue["title"],
                "body":format!("{}\n\n{}",issue["body"].as_str().unwrap_or(""),url),
                "status":if issue["state"]=="closed" {"closed"} else {"open"},
                "metadata":{"source_url":url,"tags":tags,"issue_kind":"issue"}
            }))?,
        )?;
        tx.execute(
            "INSERT INTO github_issues VALUES (?1,?2,?3)",
            params![project, url, entry.id],
        )?;
        created += 1;
    }
    tx.commit()?;
    Ok(json!({"created":created,"skipped":skipped}))
}
