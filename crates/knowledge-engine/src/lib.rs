//! 프로젝트 파일과 지식 문서를 로컬에서 분석하고 검색한다.

mod chunk;
mod graph;
mod graphify;
mod model;
mod native;
mod office;
mod parser;
mod scan;
mod storage;

use std::collections::{BTreeSet, HashMap};
use std::fs;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use anyhow::{Context, Result, bail, ensure};
use petgraph::Direction::{Incoming, Outgoing};
use petgraph::graph::NodeIndex;
use rusqlite::{Connection, OptionalExtension, params};
use serde::Deserialize;
use serde_json::{Value, json};

use crate::graph::{Graph, dependency};
use crate::model::{Chunk, Document, Source, file_id};
use crate::office::Format;
use crate::parser::SourceParser;
use crate::scan::{MAX_IMPORT_BYTES, Scanner};

/// Extract a user-selected attachment with the same bounded Office/PDF parser as indexing.
pub fn attachment_text(name: &str, bytes: &[u8]) -> Result<String> {
    if let Some(format) = Format::from_path(Path::new(name)) {
        let source = format.extract(name, bytes, "")?;
        return Ok(source
            .chunks
            .into_iter()
            .map(|c| c.body)
            .collect::<Vec<_>>()
            .join("\n"));
    }
    let text = std::str::from_utf8(bytes)?.trim_start_matches('\u{feff}');
    ensure!(
        !text.contains('\0') && !text.trim().is_empty(),
        "텍스트가 없는 첨부 파일"
    );
    Ok(text.to_owned())
}

/// SQLite와 프로젝트별 분석 결과를 전용 작업 스레드에서 사용하는 로컬 엔진이다.
pub struct Engine {
    dir: PathBuf,
    conn: Connection,
    graph: Option<CachedGraph>,
    graph_counts: HashMap<String, GraphCounts>,
}

struct CachedGraph {
    project: String,
    graph: Graph,
    last_use: Instant,
}

#[derive(Clone, Copy)]
struct GraphCounts {
    nodes: usize,
    edges: usize,
    symbols: usize,
    unresolved: usize,
}

impl GraphCounts {
    fn from_graph(graph: &Graph) -> Self {
        let graph = &graph.graph;
        Self {
            nodes: graph.node_count(),
            edges: graph.edge_count(),
            symbols: graph
                .node_weights()
                .filter(|node| node.id.starts_with("symbol:"))
                .count(),
            unresolved: graph.edge_weights().filter(|edge| !edge.resolved).count(),
        }
    }
}

#[derive(Deserialize)]
struct IndexArgs {
    path: PathBuf,
    #[serde(default)]
    documents: Option<Vec<Document>>,
    #[serde(default, alias = "ignore")]
    exclude: Vec<String>,
}

#[derive(Default)]
struct ScanCounts {
    files: usize,
    removed_files: usize,
    skipped_files: usize,
    documents: usize,
    removed_documents: usize,
}

impl Engine {
    pub fn database_path(dir: &Path) -> PathBuf {
        dir.join("engine.sqlite3")
    }

    /// 색인용 SQLite 데이터베이스를 열거나 만든다.
    pub fn open(dir: &Path) -> Result<Self> {
        fs::create_dir_all(dir)?;
        let dir = dir.canonicalize()?;
        let conn = storage::open(&dir)?;
        Ok(Self {
            dir,
            conn,
            graph: None,
            graph_counts: HashMap::new(),
        })
    }

    /// 이미 승인된 프로젝트 ID로 엔진 작업을 실행한다.
    pub fn call(&mut self, op: &str, args: Value) -> Result<Value> {
        if op == "reset" {
            self.conn.execute("DELETE FROM roots", [])?;
            self.graph = None;
            self.graph_counts.clear();
            return Ok(json!({"removed": true}));
        }
        if op == "idle" {
            if self
                .graph
                .as_ref()
                .is_some_and(|g| g.last_use.elapsed() >= Duration::from_secs(60))
            {
                self.graph = None;
            }
            return Ok(Value::Null);
        }
        let project = required(&args, "project_id")?.to_owned();
        match op {
            "index_project" => self.index(&project, serde_json::from_value(args)?),
            "get_index_status" => self.status(&project),
            "chat_outline" => {
                let mut statement = self.conn.prepare("SELECT source_key,
                  (SELECT json_extract(payload,'$.body') FROM chunks c WHERE c.project_id=s.project_id
                    AND c.source_scope='file' AND c.source_key=s.source_key ORDER BY line LIMIT 1)
                  FROM sources s WHERE project_id=?1 AND scope='file'
                  ORDER BY CASE WHEN lower(source_key) LIKE 'readme%' THEN 0
                    WHEN lower(source_key) IN ('package.json','cargo.toml','pyproject.toml','go.mod','build.gradle','pom.xml') THEN 1
                    WHEN instr(source_key,'/')=0 THEN 2 ELSE 3 END,length(source_key),source_key LIMIT 60")?;
                let rows=statement.query_map([project],|r|Ok(json!({"path":r.get::<_,String>(0)?,"body":r.get::<_,Option<String>>(1)?})))?.collect::<rusqlite::Result<Vec<_>>>()?;
                Ok(json!(rows))
            }
            "chunk_page" => {
                let after = args["after"].as_i64().unwrap_or_default();
                let mut query=self.conn.prepare_cached("SELECT seq,payload FROM chunks WHERE project_id=?1 AND seq>?2 ORDER BY seq LIMIT 128")?;
                let mut rows = query.query(params![project, after])?;
                let mut cursor = after;
                let mut items = Vec::new();
                while let Some(row) = rows.next()? {
                    cursor = row.get::<_, i64>(0)?;
                    items.push(serde_json::from_str::<Value>(&row.get::<_, String>(1)?)?);
                }
                Ok(json!({"cursor":cursor,"items":items}))
            }
            "list_chunks" => Ok(json!(storage::list_chunks(
                &self.conn,
                &project,
                args["scope"].as_str(),
                args["node_id"].as_str(),
                count(&args, "offset", 0, 0, i32::MAX as usize),
                count(&args, "limit", 100, 1, 500),
            )?)),
            "search_code" => self.search(&project, &args, Some("code")),
            "search_index" => self.search(&project, &args, None),
            "search_symbols" => self.search_symbols(&project, &args),
            "get_graph" | "query_graph" | "get_related_nodes" => self.subgraph(&project, &args),
            "get_graph_node" => self.graph_node(&project, &args),
            "get_dependencies" | "get_dependents" | "get_callers" | "get_callees"
            | "analyze_impact" => self.relationships(&project, op, &args),
            "find_path" => {
                let graph = self.graph(&project)?;
                graph.find_path(
                    required(&args, "source")?,
                    required(&args, "target")?,
                    args["directed"].as_bool().unwrap_or(false),
                )
            }
            "get_architecture" => Ok(self
                .graph(&project)?
                .architecture(count(&args, "limit", 100, 1, 500))),
            "get_file_context" => self.file_context(&project, &args),
            "graph_search" => self.graph_search(&project, &args),
            "import_graphify" => self.import_graphify(&project, &args),
            "remove_index" => {
                self.conn
                    .execute("DELETE FROM roots WHERE project_id = ?1", [&project])?;
                self.invalidate_graph(&project);
                Ok(json!({"removed": true}))
            }
            _ => bail!("지원하지 않는 엔진 작업입니다: {op}"),
        }
    }

    fn index(&mut self, project: &str, args: IndexArgs) -> Result<Value> {
        let scanner = Scanner::open(&args.path)?;
        let root = scanner
            .root
            .to_str()
            .context("프로젝트 경로의 문자를 지원하지 않습니다")?;
        let tx = self
            .conn
            .transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)?;
        let previous = tx
            .query_row(
                "SELECT path FROM roots WHERE project_id = ?1",
                [project],
                |row| row.get::<_, String>(0),
            )
            .optional()?;
        if let Some(old) = previous.as_deref().filter(|&old| old != root) {
            ensure!(
                Path::new(old) != args.path,
                "등록 이후 프로젝트 경로가 변경되었습니다"
            );
            tx.execute("DELETE FROM roots WHERE project_id = ?1", [project])?;
        }
        tx.execute(
            "INSERT OR IGNORE INTO roots (project_id, path) VALUES (?1, ?2)",
            params![project, root],
        )?;

        let mut counts = ScanCounts::default();
        let mut hashes = storage::hashes(&tx, project, "file")?;
        let mut parser = SourceParser::default();
        counts.skipped_files = scanner.scan(&self.dir, &args.exclude, |path, bytes| {
            let hash = blake3::hash(bytes).to_hex().to_string();
            let indexed_hash = native::index_hash(path, &hash);
            if hashes.remove(path).as_deref() != Some(&indexed_hash) {
                let source = if let Some(format) = Format::from_path(Path::new(path)) {
                    format
                        .extract(path, bytes, &hash)
                        .unwrap_or_else(|_| Source {
                            extraction_error: true,
                            ..Source::default()
                        })
                } else {
                    parser.parse(path, std::str::from_utf8(bytes)?, &hash)?
                };
                storage::put(&tx, project, "file", path, &indexed_hash, &source, &[])?;
                counts.files += 1;
            }
            Ok(())
        })?;
        counts.removed_files = storage::remove_missing(&tx, project, "file", hashes)?;
        if let Some(documents) = args.documents {
            let root_id = format!("project:{project}");
            let mut hashes = storage::hashes(&tx, project, "document")?;
            let mut seen = BTreeSet::new();
            for document in documents {
                ensure!(!document.id.trim().is_empty(), "문서 ID가 비어 있습니다");
                ensure!(
                    seen.insert(document.id.clone()),
                    "동일한 문서 ID가 반복되었습니다"
                );
                let hash = blake3::hash(&serde_json::to_vec(&document)?)
                    .to_hex()
                    .to_string();
                if hashes.remove(&document.id).as_deref() != Some(&hash) {
                    let source = chunk::collection_document(&root_id, &document);
                    storage::put(
                        &tx,
                        project,
                        "document",
                        &document.id,
                        &hash,
                        &source,
                        &document.tags,
                    )?;
                    counts.documents += 1;
                }
            }
            counts.removed_documents = storage::remove_missing(&tx, project, "document", hashes)?;
        }
        tx.execute(
            "UPDATE roots SET indexed_at = unixepoch(), changed_files = ?1, removed_files = ?2,
             skipped_files = ?3, changed_documents = ?4, removed_documents = ?5 WHERE project_id = ?6",
            params![counts.files as i64, counts.removed_files as i64, counts.skipped_files as i64, counts.documents as i64, counts.removed_documents as i64, project],
        )?;
        tx.commit()?;
        if counts.files + counts.removed_files + counts.documents + counts.removed_documents > 0
            || previous.as_deref() != Some(root)
        {
            self.invalidate_graph(project);
        }
        self.status(project)
    }

    fn status(&mut self, project: &str) -> Result<Value> {
        let record = self.conn.query_row(
            "SELECT indexed_at, changed_files, removed_files, skipped_files, changed_documents, removed_documents
             FROM roots WHERE project_id = ?1",
            [project],
            |row| Ok((row.get::<_, Option<i64>>(0)?, row.get::<_, i64>(1)?, row.get::<_, i64>(2)?,
                row.get::<_, i64>(3)?, row.get::<_, i64>(4)?, row.get::<_, i64>(5)?)),
        ).optional()?;
        let Some((
            indexed_at,
            changed_files,
            removed_files,
            skipped_files,
            changed_documents,
            removed_documents,
        )) = record
        else {
            return Ok(Value::Null);
        };
        let (files, docs, errors, extraction_errors, imports): (i64, i64, i64, i64, i64) = self.conn.query_row(
            "SELECT count(*) FILTER (WHERE scope = 'file'), count(*) FILTER (WHERE scope = 'document'),
             count(*) FILTER (WHERE json_extract(payload, '$.syntax_error') = 1),
             count(*) FILTER (WHERE json_extract(payload, '$.extraction_error') = 1),
             count(*) FILTER (WHERE scope = 'graphify') FROM sources WHERE project_id = ?1",
            [project], |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?, row.get(3)?, row.get(4)?)),
        )?;
        let chunks: i64 = self.conn.query_row(
            "SELECT count(*) FROM chunks WHERE project_id = ?1",
            [project],
            |row| row.get(0),
        )?;
        // 상태 조회는 정확한 집계만 보관하고 탐색용 그래프의 수명을 연장하지 않는다.
        let counts = if let Some(counts) = self.graph_counts.get(project) {
            *counts
        } else {
            let counts = GraphCounts::from_graph(&self.load_graph(project)?);
            self.graph_counts.insert(project.to_owned(), counts);
            counts
        };
        Ok(json!({
            "state": "ready", "indexed": true, "files": files, "symbols": counts.symbols,
            "nodes": counts.nodes, "edges": counts.edges, "documents": docs,
            "chunks": chunks, "changed_files": changed_files, "removed_files": removed_files,
            "skipped_files": skipped_files, "changed_documents": changed_documents,
            "removed_documents": removed_documents, "syntax_errors": errors, "extraction_errors": extraction_errors, "graphify_imports": imports,
            "unresolved_relationships": counts.unresolved, "updated_at": indexed_at,
        }))
    }

    fn invalidate_graph(&mut self, project: &str) {
        self.graph_counts.remove(project);
        if self.graph.as_ref().is_some_and(|g| g.project == project) {
            self.graph = None;
        }
    }

    fn load_graph(&self, project: &str) -> Result<Graph> {
        let sources = storage::load(&self.conn, project, false)?;
        let imports = storage::load(&self.conn, project, true)?;
        Ok(Graph::from_sources(project, sources, imports))
    }

    fn graph(&mut self, project: &str) -> Result<&Graph> {
        if self.graph.as_ref().is_none_or(|g| g.project != project) {
            self.graph = None;
            let graph = self.load_graph(project)?;
            self.graph_counts
                .entry(project.to_owned())
                .or_insert_with(|| GraphCounts::from_graph(&graph));
            self.graph = Some(CachedGraph {
                project: project.to_owned(),
                graph,
                last_use: Instant::now(),
            });
        }
        let cached = self
            .graph
            .as_mut()
            .context("그래프를 초기화할 수 없습니다")?;
        cached.last_use = Instant::now();
        Ok(&cached.graph)
    }

    fn search(&self, project: &str, args: &Value, scope: Option<&str>) -> Result<Value> {
        let query = required(args, "query")?;
        let limit = count(args, "limit", 20, 1, 100);
        let chunks = storage::search(&self.conn, project, scope, query, limit.saturating_mul(4))?;
        let mut dedup = BTreeSet::new();
        Ok(Value::Array(
            chunks
                .into_iter()
                .filter(|(chunk, _)| dedup.insert(chunk.node_id.clone()))
                .take(limit)
                .map(|(chunk, score)| search_item(&chunk, score, "keyword"))
                .collect(),
        ))
    }

    fn search_symbols(&mut self, project: &str, args: &Value) -> Result<Value> {
        let query = required(args, "query")?;
        let limit = count(args, "limit", 20, 1, 100);
        let graph = self.graph(project)?;
        let matching = graph.matching_nodes(query, graph.graph.node_count());
        let symbols: Vec<_> = matching
            .into_iter()
            .map(|index| &graph.graph[index])
            .filter(|node| node.id.starts_with("symbol:"))
            .take(limit)
            .collect();
        Ok(json!(symbols))
    }

    fn subgraph(&mut self, project: &str, args: &Value) -> Result<Value> {
        let depth = count(args, "depth", 2, 0, 8);
        let limit = count(args, "limit", 100, 1, 500);
        let graph = self.graph(project)?;
        let focus: Vec<_> = if let Some(id) = args["node_id"].as_str() {
            vec![graph.index(id).context("그래프 노드를 찾을 수 없습니다")?]
        } else if let Some(query) = args["query"]
            .as_str()
            .filter(|query| !query.trim().is_empty())
        {
            graph.matching_nodes(query, limit.min(8))
        } else {
            graph
                .index(&format!("project:{project}"))
                .into_iter()
                .collect()
        };
        let visits = graph.traverse(&focus, depth, limit, &[Outgoing, Incoming], |_| true);
        Ok(graph.subgraph(
            &visits
                .into_iter()
                .map(|visit| visit.node)
                .collect::<Vec<_>>(),
        ))
    }

    fn graph_node(&mut self, project: &str, args: &Value) -> Result<Value> {
        let graph = self.graph(project)?;
        let index = graph
            .index(required(args, "node_id")?)
            .context("그래프 노드를 찾을 수 없습니다")?;
        Ok(json!(&graph.graph[index]))
    }

    fn relationships(&mut self, project: &str, op: &str, args: &Value) -> Result<Value> {
        let limit = count(args, "limit", 100, 1, 500);
        let depth = count(
            args,
            "depth",
            if op == "analyze_impact" { 3 } else { 1 },
            1,
            8,
        );
        let graph = self.graph(project)?;
        let start = graph
            .index(required(args, "node_id")?)
            .context("그래프 노드를 찾을 수 없습니다")?;
        let inbound = matches!(op, "get_callers" | "get_dependents" | "analyze_impact");
        let directions = [if inbound { Incoming } else { Outgoing }];
        let mut roots = vec![start];
        if op == "analyze_impact" && graph.graph[start].id.starts_with("file:") {
            roots.extend(
                graph
                    .traverse(
                        &[start],
                        4,
                        limit.saturating_div(2).max(1),
                        &[Outgoing],
                        |edge| edge.kind == "contains",
                    )
                    .into_iter()
                    .skip(1)
                    .map(|entry| entry.node),
            );
        }
        let visits = graph.traverse(&roots, depth, limit, &directions, |edge| {
            if matches!(op, "get_callees" | "get_callers") {
                edge.kind == "calls"
            } else {
                dependency(edge)
            }
        });
        let nodes: Vec<_> = visits.iter().map(|visit| visit.node).collect();
        let mut view = graph.subgraph(&nodes);
        if op == "analyze_impact" {
            let impacted: Vec<_> = visits
                .iter()
                .filter(|visit| visit.distance > 0)
                .map(|visit| &graph.graph[visit.node])
                .collect();
            let routes: Vec<_> = visits.iter().enumerate().filter(|(_, visit)| visit.distance > 0)
                .map(|(i, visit)| {
                    let (path, edges) = graph.trail(&visits, i);
                    json!({"node_id": graph.graph[visit.node].id, "distance": visit.distance, "path": path, "edges": edges})
                }).collect();
            view["node"] = json!(&graph.graph[start]);
            view["impacted"] = json!(impacted);
            view["routes"] = json!(routes);
        }
        Ok(view)
    }

    fn file_context(&mut self, project: &str, args: &Value) -> Result<Value> {
        let path = required(args, "path")?.replace('\\', "/");
        let limit = count(args, "limit", 20, 1, 100);
        let file = file_id(&path);
        let graph = self.graph(project)?;
        let node = graph
            .index(&file)
            .context("색인된 파일을 찾을 수 없습니다")?;
        let graph_path =
            graph.traverse(&[node], 5, 500, &[Outgoing], |edge| edge.kind == "contains");
        let nodes: Vec<_> = graph_path
            .iter()
            .skip(1)
            .map(|visit| &graph.graph[visit.node])
            .collect();
        let nodes = json!(nodes);
        let line = args["line"]
            .as_u64()
            .and_then(|line| i64::try_from(line).ok())
            .unwrap_or(1)
            .max(1);
        let chunks = storage::file_chunks(&self.conn, project, &path, line, limit)?;
        Ok(json!({"path": path, "nodes": nodes, "chunks": chunks}))
    }

    fn import_graphify(&mut self, project: &str, args: &Value) -> Result<Value> {
        let root: String = self
            .conn
            .query_row(
                "SELECT path FROM roots WHERE project_id = ?1",
                [project],
                |row| row.get(0),
            )
            .optional()?
            .context("Graphify 가져오기 전에 프로젝트를 색인해 주세요")?;
        let scanner = Scanner::open(Path::new(&root))?;
        ensure!(
            scanner.root == Path::new(&root),
            "등록 이후 프로젝트 경로가 변경되었습니다"
        );
        let path = scanner.relative(Path::new(required(args, "path")?))?;
        ensure!(
            !scanner.root.join(&path).starts_with(&self.dir),
            "앱 데이터 폴더의 파일은 가져올 수 없습니다"
        );
        ensure!(
            Path::new(&path)
                .extension()
                .is_some_and(|extension| extension.eq_ignore_ascii_case("json")),
            "Graphify JSON 파일이 필요합니다"
        );
        let text = scanner
            .read(&path, MAX_IMPORT_BYTES)?
            .context("Graphify 파일을 안전하게 읽을 수 없습니다")?;
        let source = graphify::parse(&text, &scanner, &path)?;
        let (nodes, edges) = (source.nodes.len(), source.edges.len());
        let tx = self.conn.transaction()?;
        storage::put(
            &tx,
            project,
            "graphify",
            &path,
            blake3::hash(text.as_bytes()).to_hex().as_ref(),
            &source,
            &[],
        )?;
        tx.commit()?;
        self.invalidate_graph(project);
        let mut status = self.status(project)?;
        status["imported_nodes"] = json!(nodes);
        status["imported_edges"] = json!(edges);
        Ok(status)
    }

    fn graph_search(&mut self, project: &str, args: &Value) -> Result<Value> {
        let query = required(args, "query")?;
        let limit = count(args, "limit", 20, 1, 100);
        let depth = count(args, "depth", 2, 0, 6);
        let node_limit = count(args, "max_nodes", 100, 1, 500);
        let budget = count(args, "budget", 2_000, 0, 32_000);
        let chunks = storage::search(&self.conn, project, None, query, 100)?;
        let mut seeds = Vec::new();
        for (rank, (chunk, _)) in chunks.iter().enumerate() {
            seeds.push((chunk.node_id.clone(), 1.0 / (1.0 + rank as f64 * 0.08)));
        }
        if let Some(list) = args["seeds"].as_array() {
            for (rank, item) in list.iter().take(100).enumerate() {
                let id = ["node_id", "document_id", "id"]
                    .iter()
                    .find_map(|key| item[key].as_str());
                if let Some(id) = id {
                    let node = storage::chunk_node(&self.conn, project, id)?
                        .unwrap_or_else(|| id.to_owned());
                    let score = (1.0 / (1.0 + rank as f64 * 0.1)) * 1.15;
                    seeds.push((node, score));
                }
            }
        }
        let graph = self.graph(project)?;
        let mut ranks = HashMap::<NodeIndex, f64>::new();
        for (id, score) in seeds {
            if let Some(index) = graph.index(&id) {
                ranks
                    .entry(index)
                    .and_modify(|previous| *previous = previous.max(score))
                    .or_insert(score);
            }
        }
        for (rank, node) in graph.matching_nodes(query, 8).into_iter().enumerate() {
            ranks.entry(node).or_insert(0.8 / (rank as f64 + 1.0));
        }
        let mut starts: Vec<_> = ranks.iter().map(|(&node, &score)| (node, score)).collect();
        starts.sort_by(|(a, left), (b, right)| right.total_cmp(left).then_with(|| a.cmp(b)));
        let roots: Vec<_> = starts.into_iter().take(8).map(|(index, _)| index).collect();
        let visits = graph.traverse(&roots, depth, node_limit, &[Outgoing, Incoming], |edge| {
            edge.resolved
                && !edge.source.starts_with("project:")
                && !edge.source.starts_with("directory:")
                && !edge.source.starts_with("graphify-import:")
        });

        let mut related = Vec::new();
        for (index, visit) in visits.iter().enumerate() {
            let node = &graph.graph[visit.node];
            if matches!(node.kind.as_str(), "directory" | "project" | "unresolved") {
                continue;
            }
            let (path, edges) = graph.trail(&visits, index);
            let root = path.first().and_then(|id| graph.index(id));
            let base = root
                .and_then(|root| ranks.get(&root))
                .copied()
                .unwrap_or(0.5);
            let confidence = edges
                .iter()
                .map(|edge| {
                    edge.evidence
                        .iter()
                        .map(|item| item.confidence_score)
                        .fold(0.0, f64::max)
                })
                .fold(1.0, |left, right| left * right);
            let score = base * confidence / (1.0 + visit.distance as f64 * 0.65);
            related.push((node.clone(), score, json!(path), json!(edges)));
        }
        related.sort_by(|(a, left, _, _), (b, right, _, _)| {
            right.total_cmp(left).then_with(|| a.id.cmp(&b.id))
        });
        let chunks: HashMap<_, _> = chunks
            .into_iter()
            .rev()
            .map(|(chunk, _)| (chunk.node_id.clone(), chunk))
            .collect();
        let mut remaining = budget;
        let mut results = Vec::new();
        for (node, score, path, edges) in related {
            if remaining < 16 || results.len() == limit {
                break;
            }
            let fallback;
            let chunk = if let Some(chunk) = chunks.get(&node.id) {
                chunk
            } else {
                fallback =
                    storage::list_chunks(&self.conn, project, None, Some(&node.id), 0, 1)?.pop();
                let Some(chunk) = &fallback else {
                    continue;
                };
                chunk
            };
            let mut item = search_item(chunk, score, "graph");
            let available = remaining.saturating_sub(token_estimate(&chunk.title) + 8);
            let body = take_budget(&chunk.body, available);
            remaining =
                remaining.saturating_sub(token_estimate(body) + token_estimate(&chunk.title) + 8);
            if body.is_empty() {
                break;
            }
            item["body"] = json!(body);
            item["excerpt"] = json!(body);
            let end_line = chunk.line + chunk::newline_count(body);
            item["end_line"] = json!(end_line);
            item["source"]["end_line"] = json!(end_line);
            item["graph_path"] = path;
            item["graph_edges"] = edges;
            results.push(item);
        }
        Ok(Value::Array(results))
    }
}

fn search_item(chunk: &Chunk, score: f64, method: &str) -> Value {
    let mut result = json!(chunk);
    result["chunk_id"] = json!(chunk.id);
    result["start_line"] = json!(chunk.line);
    result["excerpt"] = json!(chunk.body);
    result["source_type"] = json!(chunk.scope);
    result["score"] = json!(score);
    result["retrieval_method"] = json!(method);
    result["source"] = json!({
        "method": method, "path": chunk.path, "line": chunk.line, "end_line": chunk.end_line,
        "document_id": chunk.document_id, "revision": chunk.revision, "updated_at": chunk.updated_at,
        "location": chunk.location,
    });
    result
}

fn required<'a>(args: &'a Value, field: &str) -> Result<&'a str> {
    args[field]
        .as_str()
        .filter(|value| !value.trim().is_empty() && value.len() <= 16_384)
        .with_context(|| format!("유효한 {field} 문자열이 필요합니다"))
}

fn count(args: &Value, name: &str, default: usize, min: usize, max: usize) -> usize {
    args[name]
        .as_u64()
        .and_then(|value| usize::try_from(value).ok())
        .unwrap_or(default)
        .clamp(min, max)
}

// 모델이 없는 환경에서도 한글과 코드 기호에 보수적인 본문 토큰 예산을 적용한다.
fn token_estimate(text: &str) -> usize {
    text.split_whitespace().map(token_cost).sum()
}

fn token_cost(word: &str) -> usize {
    word.chars()
        .map(|ch| if ch.is_ascii_alphanumeric() { 1 } else { 4 })
        .sum::<usize>()
        .div_ceil(4)
}

fn take_budget(text: &str, budget: usize) -> &str {
    let mut start = 0;
    let mut end = 0;
    let mut remaining = budget;
    for word in text.split_inclusive(char::is_whitespace) {
        start += word.len();
        let cost = token_cost(word.trim());
        if cost > remaining {
            if end == 0 {
                return word
                    .char_indices()
                    .nth(remaining)
                    .map_or(word, |(at, _)| &word[..at]);
            }
            break;
        }
        remaining -= cost;
        end = start;
    }
    text[..end].trim_end()
}

#[cfg(test)]
mod tests;
