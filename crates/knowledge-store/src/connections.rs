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
    let mut additional = extra.values().map(|v| v.to_string().len()).sum::<usize>();
    // Remove only as many local excerpts as the final set of accepted sources requires.
    let mut removable = Vec::new();
    if let Some(Value::Array(local)) = context.get("sources") {
        for row in local
            .iter()
            .rev()
            .take_while(|r| r["instruction"] == false && r["kind"] != "project")
        {
            removable.push(row.to_string().len() + 1);
        }
    }
    let floor = used.saturating_sub(removable.iter().sum());
    for key in ["related_sources", "upstream_sources"] {
        if let Some(Value::Array(rows)) = extra.get_mut(key) {
            while floor + additional > budget && !rows.is_empty() {
                additional -= rows.pop().unwrap().to_string().len() + 1;
            }
            if rows.is_empty() {
                extra.remove(key);
                additional -= 1;
            }
        }
    }
    if !extra.is_empty() {
        if let Some(Value::Array(local)) = context.get_mut("sources") {
            for cost in removable {
                if used + additional <= budget {
                    break;
                }
                local.pop();
                used = used.saturating_sub(cost);
            }
        }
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
    if args["include_start_projects"] == true {
        // The desktop opts back into the original selection. Do not retain foreign excerpts
        // in task events, and ignore projects removed since the task was opened.
        related = db.prepare(
            "SELECT DISTINCT p.id FROM task_runs r, json_each(r.start_input,'$.related_project_ids') j
             JOIN projects p ON p.id=j.value WHERE r.id=?1 AND r.project_id=?2 ORDER BY p.id"
        )?.query_map(params![task, project],|r|r.get::<_,String>(0).map(Value::String))?
          .collect::<rusqlite::Result<_>>()?;
    }
    let mut seen = std::collections::BTreeSet::new();
    related.retain(|id| {
        id != project
            && !upstreams.iter().any(|p| id == p)
            && seen.insert(id.as_str().unwrap_or_default().to_owned())
    });
    let mut result = Map::new();
    for (field, ids) in [
        ("upstream_sources", json!(upstreams)),
        ("related_sources", Value::Array(related)),
    ] {
        let mut rows = vec![];
        let mut remaining = (budget / 4).saturating_sub(1);
        let mut groups = Vec::new();
        for source in ids.as_array().into_iter().flatten().take(20) {
            let id = source.as_str().context("프로젝트 ID 오류")?;
            let name: String =
                db.query_row("SELECT name FROM projects WHERE id=?1", [id], |r| r.get(0))?;
            let docs = documents::task_documents(db, id, &query, 4, field == "upstream_sources")?;
            if !docs.is_empty() {
                groups.push((id, name, docs.into_iter()));
            }
        }
        // Round-robin across projects so the first long policy doesn't consume the full budget.
        for _ in 0..4 {
            let mut count = groups
                .iter()
                .filter(|g| g.2.len() > 0)
                .count()
                .min(4 - rows.len());
            for (id, name, docs) in &mut groups {
                if rows.len() >= 4 || remaining < 100 {
                    break;
                }
                let Some(doc) = docs.next() else {
                    continue;
                };
                let allowance = remaining / count.max(1);
                count = count.saturating_sub(1);
                let mut row = json!({"project_id":id,"project_name":name,"id":doc.id,"kind":doc.kind,
                    "revision":doc.revision,"title":doc.title.chars().take(150).collect::<String>(),
                    "instruction":false,"excerpt":"","truncated":false});
                let mut size = row.to_string().len() + 1;
                let cap = allowance.max(size + 64).min(remaining);
                if size >= cap {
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
                        size += len;
                        size <= cap
                    })
                    .collect();
                row["truncated"] = json!(text.len() < doc.body.len());
                row["excerpt"] = json!(text);
                remaining -= row.to_string().len() + 1;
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
