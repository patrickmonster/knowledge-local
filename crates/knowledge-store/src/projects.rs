use super::{encode, nonempty, read_json, require_project};
use anyhow::{Context, Result, ensure};
use rusqlite::{Connection, OptionalExtension, Row, TransactionBehavior, params};
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};
use uuid::Uuid;

const PROJECT_QUERY: &str = "
    SELECT p.id, p.name, p.path, p.metadata, p.created_at, p.updated_at,
           (SELECT count(*) FROM documents d WHERE d.project_id = p.id AND d.deleted_at IS NULL),
           (SELECT json_group_array(json_object('path', pp.path, 'git_remote', pp.git_remote,
                                                  'git_branch', pp.git_branch))
            FROM (SELECT path, git_remote, git_branch FROM project_paths
                  WHERE project_id = p.id ORDER BY path) pp),
           (SELECT git_remote FROM project_paths WHERE project_id = p.id AND path = p.path),
           (SELECT git_branch FROM project_paths WHERE project_id = p.id AND path = p.path),
           CASE WHEN json_type(p.metadata, '$.description') = 'text' THEN json_extract(p.metadata, '$.description') END,
           (SELECT json_group_array(repository) FROM project_repositories WHERE project_id=p.id)
    FROM projects p";

#[derive(Serialize)]
struct Project {
    id: String,
    name: String,
    path: String,
    metadata: Map<String, Value>,
    created_at: String,
    updated_at: String,
    document_count: i64,
    git_remote: Option<String>,
    git_branch: Option<String>,
    description: Option<String>,
    paths: Vec<Value>,
    repositories: Vec<String>,
}

fn project(row: &Row<'_>) -> rusqlite::Result<Project> {
    Ok(Project {
        id: row.get(0)?,
        name: row.get(1)?,
        path: row.get(2)?,
        metadata: read_json(row, 3)?,
        created_at: row.get(4)?,
        updated_at: row.get(5)?,
        document_count: row.get(6)?,
        paths: read_json(row, 7)?,
        repositories: read_json(row, 11)?,
        git_remote: row.get(8)?,
        git_branch: row.get(9)?,
        description: row.get(10)?,
    })
}

fn read(connection: &Connection, project_id: &str) -> Result<Project> {
    connection
        .query_row(
            &format!("{PROJECT_QUERY} WHERE p.id = ?1"),
            [project_id],
            project,
        )
        .optional()?
        .context("프로젝트를 찾을 수 없습니다")
}

pub(super) fn get(connection: &Connection, project_id: &str) -> Result<Value> {
    encode(read(connection, project_id)?)
}

pub(super) fn list(connection: &Connection) -> Result<Value> {
    let mut statement = connection.prepare(&format!(
        "{PROJECT_QUERY} ORDER BY p.name COLLATE NOCASE, p.id"
    ))?;
    let rows = statement
        .query_map([], project)?
        .collect::<rusqlite::Result<Vec<_>>>()?;
    encode(rows)
}

#[derive(Deserialize)]
pub(super) struct RegisterInput {
    path: String,
    name: Option<String>,
    git_remote: Option<String>,
    git_branch: Option<String>,
    #[serde(default)]
    metadata: Map<String, Value>,
}

pub(super) fn register(connection: &mut Connection, mut input: RegisterInput) -> Result<Value> {
    nonempty(&input.path, "프로젝트 경로")?;
    let fallback = input
        .path
        .rsplit(['/', '\\'])
        .find(|part| !part.trim().is_empty())
        .unwrap_or(&input.path);
    let name = nonempty(input.name.as_deref().unwrap_or(fallback), "프로젝트 이름")?;
    let tx = connection.transaction_with_behavior(TransactionBehavior::Immediate)?;
    if let Some(id) = path_project(&tx, &input.path)? {
        let saved = read(&tx, &id)?;
        let mut metadata = saved.metadata;
        metadata.append(&mut input.metadata);
        tx.execute(
            "UPDATE projects SET name = COALESCE(?2, name), metadata = ?3,
                    updated_at = strftime('%Y-%m-%dT%H:%M:%fZ', 'now') WHERE id = ?1",
            params![
                id,
                input.name.as_deref().map(str::trim),
                serde_json::to_string(&metadata)?
            ],
        )?;
        write_path(
            &tx,
            &id,
            &input.path,
            input.git_remote.as_deref(),
            input.git_branch.as_deref(),
        )?;
        let result = get(&tx, &id)?;
        tx.commit()?;
        return Ok(result);
    }
    let id = Uuid::new_v4().to_string();
    tx.execute(
        "INSERT INTO projects (id, name, path, metadata) VALUES (?1, ?2, ?3, ?4)",
        params![
            id,
            name,
            input.path,
            serde_json::to_string(&input.metadata)?
        ],
    )?;
    write_path(
        &tx,
        &id,
        &input.path,
        input.git_remote.as_deref(),
        input.git_branch.as_deref(),
    )?;
    let result = get(&tx, &id)?;
    tx.commit()?;
    Ok(result)
}

#[derive(Deserialize)]
pub(super) struct UpdateInput {
    project_id: String,
    name: Option<String>,
    #[serde(default)]
    metadata: Map<String, Value>,
}

pub(super) fn update(connection: &mut Connection, mut input: UpdateInput) -> Result<Value> {
    let tx = connection.transaction_with_behavior(TransactionBehavior::Immediate)?;
    let project = read(&tx, &input.project_id)?;
    let name = nonempty(
        input.name.as_deref().unwrap_or(&project.name),
        "프로젝트 이름",
    )?;
    let mut metadata = project.metadata;
    metadata.append(&mut input.metadata);
    tx.execute(
        "UPDATE projects SET name = ?1, metadata = ?2, updated_at = strftime('%Y-%m-%dT%H:%M:%fZ', 'now')
         WHERE id = ?3",
        params![name, serde_json::to_string(&metadata)?, input.project_id],
    )?;
    let result = get(&tx, &input.project_id)?;
    tx.commit()?;
    Ok(result)
}

#[derive(Deserialize)]
pub(super) struct PathInput {
    project_id: String,
    path: String,
    git_remote: Option<String>,
    git_branch: Option<String>,
}

pub(super) fn register_path(connection: &mut Connection, input: PathInput) -> Result<Value> {
    nonempty(&input.path, "프로젝트 경로")?;
    let tx = connection.transaction_with_behavior(TransactionBehavior::Immediate)?;
    require_project(&tx, &input.project_id)?;
    if let Some(id) = path_project(&tx, &input.path)? {
        ensure!(id == input.project_id, "다른 프로젝트에 등록된 경로입니다");
    }
    write_path(
        &tx,
        &input.project_id,
        &input.path,
        input.git_remote.as_deref(),
        input.git_branch.as_deref(),
    )?;
    let result = get(&tx, &input.project_id)?;
    tx.commit()?;
    Ok(result)
}

fn path_project(connection: &Connection, path: &str) -> Result<Option<String>> {
    Ok(connection
        .query_row(
            "SELECT project_id FROM project_paths WHERE path = ?1",
            [path],
            |row| row.get(0),
        )
        .optional()?)
}

fn write_path(
    connection: &Connection,
    project_id: &str,
    path: &str,
    git_remote: Option<&str>,
    git_branch: Option<&str>,
) -> Result<()> {
    connection.execute(
        "INSERT INTO project_paths (project_id, path, git_remote, git_branch) VALUES (?1, ?2, ?3, ?4)
         ON CONFLICT (project_id, path) DO UPDATE SET
            git_remote = COALESCE(excluded.git_remote, project_paths.git_remote),
            git_branch = COALESCE(excluded.git_branch, project_paths.git_branch)",
        params![project_id, path, git_remote, git_branch],
    )?;
    Ok(())
}
