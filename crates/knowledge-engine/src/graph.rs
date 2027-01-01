use std::collections::{BTreeMap, BTreeSet, HashMap, VecDeque};

use anyhow::{Context, Result};
use petgraph::algo::{astar, is_cyclic_directed, kosaraju_scc, toposort};
use petgraph::graph::{DiGraph, EdgeIndex, NodeIndex};
use petgraph::visit::EdgeRef;
use petgraph::{Direction, Incoming, Outgoing};
use serde_json::{Value, json};

use crate::model::{Edge, Evidence, Node, Reference, Source, document_id, file_id, stable_id};
use crate::native::{advanced_language, normalize_name};

type ImportAliases = HashMap<(String, String), Vec<(String, Option<usize>)>>;

pub(crate) struct Graph {
    by_id: BTreeMap<String, NodeIndex>,
    pub graph: DiGraph<Node, Edge>,
}

#[derive(Clone)]
pub(crate) struct Visit {
    pub node: NodeIndex,
    pub previous_edge: Option<EdgeIndex>,
    pub previous_visit: Option<usize>,
    pub distance: usize,
}

impl Graph {
    pub fn from_sources(project_id: &str, sources: Vec<Source>, imports: Vec<Source>) -> Self {
        let mut graph = Self {
            by_id: BTreeMap::new(),
            graph: DiGraph::new(),
        };
        let root = format!("project:{project_id}");
        graph.node(Node::new(&root, project_id, "project"));
        let mut edges = Vec::new();
        let mut references = Vec::new();
        for source in sources {
            for node in source.nodes {
                if node.id.starts_with("file:")
                    && let Some(path) = &node.path
                {
                    let directory = graph.directory(&root, path, &mut edges);
                    edges.push(Edge::new(
                        &directory,
                        &node.id,
                        "contains",
                        Evidence::observed("filesystem", Some(path), None),
                    ));
                }
                graph.node(node);
            }
            edges.extend(source.edges);
            references.extend(source.references);
        }

        let mut unresolved = Vec::new();
        let resolver = Resolver::new(&graph, &references);
        for reference in references {
            let mut evidence = reference.evidence.clone();
            if reference.kind == "imports" {
                let targets = resolver.language_imports(&reference);
                if !targets.is_empty() {
                    edges.extend(targets.into_iter().map(|node| {
                        Edge::new(&reference.owner, &node.id, "imports", evidence.clone())
                    }));
                    continue;
                }
            }
            let target = resolver.resolve(&reference);
            let kind = if reference.kind == "base_type" {
                match target.and_then(|(id, _)| resolver.by_id.get(id)) {
                    Some(node) if node.kind == "interface" => "implements",
                    Some(_) => "extends",
                    None => "depends_on",
                }
            } else {
                &reference.kind
            };
            if let Some((target, inferred)) = target {
                if inferred {
                    evidence.infer(false);
                }
                edges.push(Edge::new(&reference.owner, target, kind, evidence));
            } else if evidence.method == "tree_sitter" {
                evidence.infer(true);
                let origin = evidence.path.as_deref().unwrap_or("");
                let id = stable_id(
                    "unresolved",
                    &format!("{origin}:{}:{}", reference.kind, reference.target),
                );
                let node = Node::new(&id, &reference.target, "unresolved");
                let mut edge = Edge::new(&reference.owner, &id, kind, evidence);
                edge.resolved = false;
                edges.push(edge);
                unresolved.push(node);
            }
        }
        drop(resolver);
        for node in unresolved {
            graph.node(node);
        }
        let mut aliases = HashMap::new();
        let alias_candidates = if imports.is_empty() {
            ImportAliases::new()
        } else {
            graph.alias_candidates()
        };
        for imported in imports {
            let import_path = imported
                .nodes
                .iter()
                .find_map(|node| {
                    node.sources
                        .first()
                        .and_then(|source| source.get("import_path"))
                        .and_then(Value::as_str)
                })
                .map(str::to_owned);
            let group = import_path.as_deref().map(|path| {
                let id = stable_id("graphify-import", path);
                let node = Node {
                    path: Some(path.into()),
                    ..Node::new(&id, path, "graphify_import")
                };
                graph.node(node);
                edges.push(Edge::new(
                    &root,
                    &id,
                    "contains",
                    Evidence::observed("graphify", Some(path), None),
                ));
                id
            });
            for node in imported.nodes {
                let old_id = node.id.clone();
                let matched = match_import(&node, &alias_candidates);
                let canonical = matched.clone().unwrap_or_else(|| {
                    stable_id(
                        "graphify",
                        &format!(
                            "{}\0{}\0{}\0{}",
                            node.path.as_deref().unwrap_or(""),
                            node.kind,
                            node.label.trim().to_lowercase(),
                            node.line.unwrap_or_default()
                        ),
                    )
                });
                if matched.is_none()
                    && let Some(group) = group.as_deref()
                {
                    edges.push(Edge::new(
                        group,
                        &canonical,
                        "contains",
                        Evidence::observed("graphify", import_path.as_deref(), None),
                    ));
                }
                aliases.insert(old_id, canonical.clone());
                graph.node(Node {
                    id: canonical,
                    ..node
                });
            }
            edges.extend(imported.edges);
        }

        drop(alias_candidates);
        let mut distinct = BTreeMap::new();
        for mut edge in edges {
            if let Some(source) = aliases.get(&edge.source) {
                edge.source.clone_from(source);
            }
            if let Some(target) = aliases.get(&edge.target) {
                edge.target.clone_from(target);
            }
            let key = (edge.source.clone(), edge.target.clone(), edge.kind.clone());
            match distinct.entry(key) {
                std::collections::btree_map::Entry::Vacant(entry) => {
                    entry.insert(edge);
                }
                std::collections::btree_map::Entry::Occupied(mut entry) => {
                    let previous: &mut Edge = entry.get_mut();
                    previous.evidence.extend(edge.evidence);
                    previous.resolved |= edge.resolved;
                }
            }
        }
        for edge in distinct.into_values() {
            if let (Some(source), Some(target)) =
                (graph.by_id.get(&edge.source), graph.by_id.get(&edge.target))
            {
                graph.graph.add_edge(*source, *target, edge);
            }
        }
        graph
    }

    fn alias_candidates(&self) -> ImportAliases {
        let mut candidates: HashMap<_, Vec<_>> = HashMap::new();
        for node in self.graph.node_weights() {
            let Some(path) = &node.path else {
                continue;
            };
            candidates
                .entry((path.clone(), node.label.to_lowercase()))
                .or_default()
                .push((node.id.clone(), node.line));
            if node.id.starts_with("file:") && node.label != *path {
                candidates
                    .entry((path.clone(), path.to_lowercase()))
                    .or_default()
                    .push((node.id.clone(), node.line));
            }
        }
        candidates
    }

    fn node(&mut self, mut node: Node) {
        if let Some(index) = self.by_id.get(&node.id) {
            self.graph[*index].sources.append(&mut node.sources);
        } else {
            let id = node.id.clone();
            self.by_id.insert(id, self.graph.add_node(node));
        }
    }

    fn directory(&mut self, root: &str, file: &str, edges: &mut Vec<Edge>) -> String {
        let Some((path, _)) = file.rsplit_once('/') else {
            return root.into();
        };
        let mut current = String::new();
        let mut previous = root.to_owned();
        for part in path.split('/') {
            if !current.is_empty() {
                current.push('/');
            }
            current.push_str(part);
            let id = format!("directory:{current}");
            if !self.by_id.contains_key(&id) {
                let node = Node {
                    path: Some(current.clone()),
                    ..Node::new(&id, part, "directory")
                };
                self.node(node);
                edges.push(Edge::new(
                    &previous,
                    &id,
                    "contains",
                    Evidence::observed("filesystem", Some(&current), None),
                ));
            }
            previous = id;
        }
        previous
    }

    pub fn index(&self, id: &str) -> Option<NodeIndex> {
        self.by_id
            .get(id)
            .or_else(|| self.by_id.get(&document_id(id)))
            .or_else(|| self.by_id.get(&file_id(id)))
            .copied()
    }

    pub fn matching_nodes(&self, query: &str, limit: usize) -> Vec<NodeIndex> {
        let words: Vec<_> = query.split_whitespace().map(str::to_lowercase).collect();
        if words.is_empty() {
            return self.graph.node_indices().take(limit).collect();
        }
        let mut matches: Vec<_> = self
            .graph
            .node_indices()
            .filter_map(|index| {
                let node = &self.graph[index];
                let label = node.label.to_lowercase();
                let qualified = node.qualified_name.as_deref().unwrap_or("").to_lowercase();
                let path = node.path.as_deref().unwrap_or("").to_lowercase();
                let score = words
                    .iter()
                    .map(|word| {
                        if label == *word {
                            6
                        } else if label.contains(word) {
                            4
                        } else if qualified.contains(word) {
                            2
                        } else {
                            u32::from(path.contains(word))
                        }
                    })
                    .sum::<u32>();
                (score > 0).then_some((std::cmp::Reverse(score), index))
            })
            .collect();
        matches.sort_unstable();
        matches
            .into_iter()
            .map(|(_, index)| index)
            .take(limit)
            .collect()
    }

    pub fn traverse(
        &self,
        start: &[NodeIndex],
        depth: usize,
        limit: usize,
        directions: &[Direction],
        accept: impl Fn(&Edge) -> bool,
    ) -> Vec<Visit> {
        let mut seen = BTreeSet::new();
        let mut pending = VecDeque::new();
        for &node in start.iter().take(limit) {
            if seen.insert(node) {
                pending.push_back(Visit {
                    node,
                    previous_edge: None,
                    previous_visit: None,
                    distance: 0,
                });
            }
        }
        let mut visits = Vec::new();
        while let Some(visit) = pending.pop_front() {
            let prev = visits.len();
            if visit.distance < depth {
                for &direction in directions {
                    let mut neighbors: Vec<_> = self
                        .graph
                        .edges_directed(visit.node, direction)
                        .filter(|edge| accept(edge.weight()))
                        .map(|edge| {
                            let target = match direction {
                                Incoming => edge.source(),
                                Outgoing => edge.target(),
                            };
                            (edge.weight().kind == "contains", target, edge.id())
                        })
                        .collect();
                    neighbors.sort_unstable();
                    for (_, node, edge) in neighbors {
                        if seen.len() == limit {
                            break;
                        }
                        if seen.insert(node) {
                            pending.push_back(Visit {
                                node,
                                previous_edge: Some(edge),
                                previous_visit: Some(prev),
                                distance: visit.distance + 1,
                            });
                        }
                    }
                }
            }
            visits.push(visit);
        }
        visits
    }

    pub fn subgraph(&self, selected: &[NodeIndex]) -> Value {
        let indexes: BTreeSet<_> = selected.iter().copied().collect();
        let nodes: Vec<_> = selected.iter().map(|&index| &self.graph[index]).collect();
        let edge_limit = (selected.len() * 16).max(32);
        let edges: Vec<_> = indexes
            .iter()
            .flat_map(|&index| self.graph.edges(index))
            .filter(|edge| indexes.contains(&edge.target()))
            .take(edge_limit + 1)
            .map(|edge| edge.weight())
            .collect();
        json!({ "nodes": nodes, "edges": &edges[..edges.len().min(edge_limit)], "edges_truncated": edges.len() > edge_limit })
    }

    pub fn trail(&self, visits: &[Visit], mut at: usize) -> (Vec<&str>, Vec<&Edge>) {
        let mut nodes = Vec::new();
        let mut edges = Vec::new();
        while let Some(entry) = visits.get(at) {
            nodes.push(self.graph[entry.node].id.as_str());
            if let Some(edge) = entry
                .previous_edge
                .and_then(|index| self.graph.edge_weight(index))
            {
                edges.push(edge);
            }
            let Some(prev) = entry.previous_visit else {
                break;
            };
            at = prev;
        }
        nodes.reverse();
        edges.reverse();
        (nodes, edges)
    }

    pub fn find_path(&self, from: &str, to: &str, directed: bool) -> Result<Value> {
        let from = self.index(from).context("시작 노드를 찾을 수 없습니다")?;
        let to = self.index(to).context("도착 노드를 찾을 수 없습니다")?;
        let weight = |edge: &Edge| match edge.kind.as_str() {
            "contains" => 3,
            _ if edge.evidence.iter().all(|evidence| evidence.inferred) => 2,
            _ => 1,
        };
        let best = if directed {
            astar(
                &self.graph,
                from,
                |node| node == to,
                |edge| weight(edge.weight()),
                |_| 0,
            )
        } else {
            // 방향이 다른 문서 링크도 따라갈 수 있게 탐색용 간선을 양쪽으로 구성한다.
            let mut mirrored = DiGraph::with_capacity(
                self.graph.node_count(),
                self.graph.edge_count().saturating_mul(2),
            );
            for index in self.graph.node_indices() {
                mirrored.add_node(index);
            }
            for edge in self.graph.edge_references() {
                let cost = weight(edge.weight());
                mirrored.add_edge(edge.source(), edge.target(), cost);
                mirrored.add_edge(edge.target(), edge.source(), cost);
            }
            astar(
                &mirrored,
                from,
                |node| node == to,
                |edge| *edge.weight(),
                |_| 0,
            )
        };
        let Some((cost, path)) = best else {
            return Ok(json!({"found": false, "path": [], "nodes": [], "edges": []}));
        };
        let nodes: Vec<_> = path.iter().map(|&index| &self.graph[index]).collect();
        let ids: Vec<_> = nodes.iter().map(|node| &node.id).collect();
        let edges: Vec<_> = path
            .windows(2)
            .filter_map(|pair| {
                let forward = self.graph.edges_connecting(pair[0], pair[1]);
                let reverse = self
                    .graph
                    .edges_connecting(pair[1], pair[0])
                    .filter(|_| !directed);
                forward
                    .chain(reverse)
                    .min_by_key(|edge| weight(edge.weight()))
                    .map(|edge| edge.weight())
            })
            .collect();
        Ok(
            json!({ "found": true, "distance": path.len().saturating_sub(1), "cost": cost, "path": ids, "nodes": nodes, "edges": edges }),
        )
    }

    pub fn architecture(&self, limit: usize) -> Value {
        let mut dependencies =
            DiGraph::with_capacity(self.graph.node_count(), self.graph.edge_count());
        for index in self.graph.node_indices() {
            dependencies.add_node(index);
        }
        for edge in self
            .graph
            .edge_references()
            .filter(|edge| dependency(edge.weight()))
        {
            dependencies.add_edge(edge.source(), edge.target(), ());
        }
        let cyclic = is_cyclic_directed(&dependencies);
        let cycles: Vec<_> = kosaraju_scc(&dependencies)
            .into_iter()
            .filter(|nodes| {
                nodes.len() > 1
                    || nodes
                        .first()
                        .is_some_and(|&node| dependencies.contains_edge(node, node))
            })
            .take(limit)
            .map(|nodes| {
                nodes
                    .into_iter()
                    .map(|node| &self.graph[node].id)
                    .collect::<Vec<_>>()
            })
            .collect();
        let order = toposort(&dependencies, None).ok().map(|nodes| {
            nodes
                .into_iter()
                .rev()
                .take(limit)
                .map(|node| &self.graph[node].id)
                .collect::<Vec<_>>()
        });
        let mut counts = BTreeMap::new();
        for node in self.graph.node_weights() {
            *counts.entry(node.kind.as_str()).or_insert(0usize) += 1;
        }
        json!({"nodes": self.graph.node_count(), "edges": self.graph.edge_count(), "node_kinds": counts, "cyclic": cyclic, "cycles": cycles, "dependency_order": order})
    }
}

fn match_import(node: &Node, candidates: &ImportAliases) -> Option<String> {
    let path = node.path.as_ref()?;
    let label = node
        .label
        .trim()
        .trim_end_matches("()")
        .rsplit("::")
        .next()?;
    let matches = candidates.get(&(path.clone(), label.to_lowercase()))?;
    match matches.as_slice() {
        [(id, _)] => Some(id.clone()),
        otherwise => {
            let mut exact = otherwise
                .iter()
                .filter(|(_, line)| line.is_some() && *line == node.line);
            let (id, _) = exact.next()?;
            exact.next().is_none().then(|| id.clone())
        }
    }
}

pub(crate) fn dependency(edge: &Edge) -> bool {
    edge.resolved
        && matches!(
            edge.kind.as_str(),
            "calls"
                | "imports"
                | "exports"
                | "depends_on"
                | "implements"
                | "extends"
                | "references"
                | "documents"
                | "affects"
                | "reads"
                | "writes"
                | "modifies"
        )
}

struct Resolver<'a> {
    files: HashMap<&'a str, &'a Node>,
    symbols: HashMap<String, Vec<&'a Node>>,
    documents: HashMap<String, Vec<&'a Node>>,
    by_id: HashMap<&'a str, &'a Node>,
    imports: HashMap<&'a str, BTreeSet<&'a str>>,
    qualified: HashMap<&'a str, Vec<&'a Node>>,
    aliases: HashMap<&'a str, HashMap<String, String>>,
    sql_symbols: HashMap<String, Vec<&'a Node>>,
}

impl<'a> Resolver<'a> {
    fn new(graph: &'a Graph, references: &[Reference]) -> Self {
        let mut resolver = Self {
            files: HashMap::new(),
            symbols: HashMap::new(),
            documents: HashMap::new(),
            by_id: HashMap::new(),
            imports: HashMap::new(),
            qualified: HashMap::new(),
            aliases: HashMap::new(),
            sql_symbols: HashMap::new(),
        };
        if references.is_empty() {
            return resolver;
        }
        for node in graph.graph.node_weights() {
            resolver.by_id.insert(node.id.as_str(), node);
            if node.id.starts_with("file:")
                && let Some(path) = &node.path
            {
                resolver.files.insert(path, node);
            }
            if node.id.starts_with("symbol:")
                && let Some(qualified) = node.qualified_name.as_deref()
            {
                resolver
                    .symbols
                    .entry(node.label.clone())
                    .or_default()
                    .push(node);
                resolver.qualified.entry(qualified).or_default().push(node);
                if node.language.as_deref() == Some("sql") {
                    resolver
                        .sql_symbols
                        .entry(node.label.to_lowercase())
                        .or_default()
                        .push(node);
                }
            }
            if node.document_id.is_some() || node.kind == "document" {
                resolver
                    .documents
                    .entry(node.label.to_lowercase())
                    .or_default()
                    .push(node);
            }
        }
        for import in references
            .iter()
            .filter(|reference| reference.kind == "imports")
        {
            let Some(path) = import
                .evidence
                .path
                .as_deref()
                .and_then(|path| resolver.files.get(path))
                .and_then(|file| file.path.as_deref())
            else {
                continue;
            };
            let mut imported = resolver.language_imports(import);
            if imported.is_empty() {
                imported.extend(resolver.import(&import.target, Some(path)));
            }
            resolver
                .imports
                .entry(path)
                .or_default()
                .extend(imported.into_iter().filter_map(|node| node.path.as_deref()));
            if let Some(alias) = &import.alias {
                resolver
                    .aliases
                    .entry(path)
                    .or_default()
                    .insert(alias.clone(), normalize_name(&import.target));
            }
        }
        resolver
    }

    fn resolve(&self, reference: &Reference) -> Option<(&str, bool)> {
        let target = reference.target.as_str();
        let path = reference.evidence.path.as_deref();
        if matches!(reference.kind.as_str(), "imports" | "exports") {
            return self
                .import(target, path)
                .map(|node| (node.id.as_str(), false));
        }
        if let Some(node) = self
            .by_id
            .get(target)
            .or_else(|| self.by_id.get(document_id(target).as_str()))
        {
            return Some((&node.id, false));
        }
        if matches!(reference.evidence.method.as_str(), "markdown" | "user") {
            let bare_path = target.split('#').next().unwrap_or(target);
            let relative = path
                .and_then(|path| path.rsplit_once('/').map(|(dir, _)| dir))
                .unwrap_or("");
            if let Some(node) = virtual_path(relative, bare_path)
                .and_then(|path| self.files.get(path.as_str()))
                .or_else(|| self.files.get(bare_path))
            {
                return Some((&node.id, false));
            }
            if let Some([node]) = self
                .documents
                .get(&target.to_lowercase())
                .map(Vec::as_slice)
            {
                return Some((&node.id, false));
            }
        }
        if reference.evidence.method == "tree_sitter"
            && let Some(file) = path.and_then(|path| self.files.get(path))
            && advanced_language(file.language.as_deref())
        {
            return self
                .language_target(reference, file)
                .map(|(node, inferred)| (node.id.as_str(), inferred));
        }
        let name = target.rsplit(['.', ':']).next()?.trim_end_matches("()");
        let candidates = self.symbols.get(name)?.as_slice();
        let qualified = target.replace('.', "::");
        if qualified.contains("::")
            && let Some(node) = unique(
                candidates
                    .iter()
                    .copied()
                    .filter(|node| node.qualified_name.as_deref() == Some(&qualified)),
            )
        {
            return Some((&node.id, false));
        }
        if let Some(path) = path {
            let local = candidates
                .iter()
                .copied()
                .filter(|node| node.path.as_deref() == Some(path));
            if let Some(node) = unique(local) {
                return Some((&node.id, target.contains('.') || target.contains("::")));
            }
            if let Some(imported) = self.imports.get(path)
                && let Some(node) = unique(candidates.iter().copied().filter(|node| {
                    node.path
                        .as_deref()
                        .is_some_and(|path| imported.contains(path))
                }))
            {
                return Some((&node.id, true));
            }
        }
        // 다른 모듈의 동명 심볼을 임의로 선택하지 않는다.
        match candidates {
            [node] => Some((&node.id, reference.evidence.method != "user")),
            _ => None,
        }
    }

    fn language_imports(&self, reference: &Reference) -> Vec<&'a Node> {
        let Some(path) = reference.evidence.path.as_deref() else {
            return Vec::new();
        };
        let Some(file) = self.files.get(path) else {
            return Vec::new();
        };
        let raw = reference.target.trim();
        match file.language.as_deref() {
            Some("c" | "cpp") => {
                let name = raw.trim_matches(['"', '<', '>']).replace('\\', "/");
                if (!raw.starts_with('"') && !raw.starts_with('<'))
                    || name.starts_with('/')
                    || name.contains(':')
                {
                    return Vec::new();
                }
                let folder = path.rsplit_once('/').map_or("", |(dir, _)| dir);
                if raw.starts_with('"')
                    && let Some(file) =
                        virtual_path(folder, &name).and_then(|path| self.files.get(path.as_str()))
                {
                    return vec![file];
                }
                if name.split('/').any(|part| matches!(part, "." | "..")) {
                    return Vec::new();
                }
                unique(self.files.iter().filter_map(|(path, node)| {
                    (*path == name
                        || path
                            .strip_suffix(name.as_str())
                            .is_some_and(|prefix| prefix.ends_with('/')))
                    .then_some(*node)
                }))
                .into_iter()
                .collect()
            }
            Some(language @ ("java" | "csharp")) => {
                let name = normalize_name(raw.trim_start_matches("static ").trim_end_matches(".*"));
                let qualifier =
                    (language == "java" && raw.starts_with("static ") && !raw.ends_with(".*"))
                        .then(|| name.rsplit_once("::").map(|(scope, _)| scope))
                        .flatten();
                let mut paths = BTreeSet::new();
                for scope in std::iter::once(name.as_str()).chain(qualifier) {
                    if let Some(nodes) = self.qualified.get(scope) {
                        paths.extend(
                            nodes
                                .iter()
                                .filter(|node| node.language.as_deref() == Some(language))
                                .filter_map(|node| node.path.as_deref()),
                        );
                    }
                    if !paths.is_empty() {
                        break;
                    }
                }
                paths
                    .into_iter()
                    .take(200)
                    .filter_map(|path| self.files.get(path).copied())
                    .collect()
            }
            _ => Vec::new(),
        }
    }

    fn language_target(&self, reference: &Reference, file: &Node) -> Option<(&'a Node, bool)> {
        let language = file.language.as_deref()?;
        let path = file.path.as_deref()?;
        let sql = language == "sql";
        let managed = matches!(language, "java" | "csharp");
        let call = reference.kind == "calls";
        let datatype = matches!(
            reference.kind.as_str(),
            "depends_on" | "extends" | "implements" | "base_type"
        );
        let normalized = normalize_name(&reference.target);
        let target = if sql {
            normalized.to_lowercase()
        } else {
            normalized
        };
        let (qualifier, label) = target
            .rsplit_once("::")
            .map_or(("", target.as_str()), |(scope, name)| (scope, name));
        if matches!(qualifier, "super" | "base" | "?") {
            return None;
        }
        let aliases = self.aliases.get(path);
        let mapped = aliases.and_then(|aliases| aliases.get(qualifier));
        let qualifier = mapped.map_or(qualifier, String::as_str);
        let constructor = label == "new" && !qualifier.is_empty();
        let label = if constructor {
            qualifier.rsplit("::").next()?
        } else {
            label
        };
        let type_alias = (!call && qualifier.is_empty())
            .then(|| aliases.and_then(|aliases| aliases.get(label)))
            .flatten();
        let label = type_alias
            .and_then(|alias| alias.rsplit("::").next())
            .unwrap_or(label);
        let candidates = if sql {
            self.sql_symbols.get(label)?
        } else {
            self.symbols.get(label)?
        };
        let caller = self
            .by_id
            .get(reference.owner.as_str())?
            .qualified_name
            .as_deref()
            .unwrap_or("");
        let caller_scope = caller
            .rsplit_once("::")
            .map_or(caller, |(prefix, _)| prefix);
        let imported = self.imports.get(path);
        let mut ranked = Vec::new();
        for &node in candidates {
            let node_language = node.language.as_deref()?;
            if node_language != language
                && !matches!((language, node_language), ("c" | "cpp", "c" | "cpp"))
            {
                continue;
            }
            let ty = is_type(node);
            let callable = matches!(
                node.kind.as_str(),
                "constructor" | "method" | "function" | "macro" | "prototype" | "procedure"
            );
            if (datatype && !ty)
                || (call && !(callable || constructor && ty))
                || (constructor && managed && node.kind != "constructor" && !ty)
                || (sql && !call && !matches!(node.kind.as_str(), "table" | "view"))
                || (call
                    && reference
                        .arity
                        .zip(node.arity)
                        .is_some_and(|(given, expected)| given != expected))
            {
                continue;
            }
            let qualified = node.qualified_name.as_deref()?;
            let lower;
            let qualified = if sql {
                lower = qualified.to_lowercase();
                &lower
            } else {
                qualified
            };
            if type_alias.is_some_and(|alias| alias != qualified) {
                continue;
            }
            let scope = if constructor && ty {
                qualified
            } else {
                qualified.rsplit_once("::").map_or("", |(scope, _)| scope)
            };
            let exact = !qualifier.is_empty() && scope == qualifier;
            let suffix = !qualifier.is_empty()
                && scope
                    .strip_suffix(qualifier)
                    .is_some_and(|prefix| prefix.ends_with("::"));
            if !qualifier.is_empty() && !(exact || suffix) {
                continue;
            }
            let local = node.path.as_deref() == Some(path);
            let lexical = !scope.is_empty()
                && (scope == caller_scope
                    || caller_scope
                        .strip_prefix(scope)
                        .is_some_and(|rest| rest.starts_with("::")));
            let imported = node
                .path
                .as_deref()
                .is_some_and(|file| imported.is_some_and(|imports| imports.contains(file)));
            if managed && call && qualifier.is_empty() && !lexical && !imported {
                continue;
            }
            let score = 100 * u16::from(exact)
                + 80 * u16::from(suffix)
                + 40 * u16::from(lexical)
                + 12 * u16::from(local)
                + 6 * u16::from(imported)
                + 30 * u16::from(call && node.kind != "prototype" && callable)
                + 4 * u16::from(call && reference.arity.is_some() && reference.arity == node.arity);
            ranked.push((score, node, !(exact || lexical)));
        }
        ranked.sort_unstable_by_key(|item| std::cmp::Reverse(item.0));
        let (score, node, inferred) = *ranked.first()?;
        if ranked.get(1).is_some_and(|other| other.0 == score) {
            return None;
        }
        Some((node, inferred))
    }

    fn import(&self, target: &str, from: Option<&str>) -> Option<&'a Node> {
        let from = from?;
        let folder = from.rsplit_once('/').map_or("", |(dir, _)| dir);
        let extension = from.rsplit_once('.').map_or("", |(_, ext)| ext);
        match extension {
            "js" | "jsx" | "mjs" | "cjs" | "ts" | "tsx" | "mts" | "cts"
                if target.starts_with('.') =>
            {
                let path = virtual_path(folder, target)?;
                self.file_candidates(
                    &path,
                    &["ts", "tsx", "js", "jsx", "mjs", "cjs", "mts", "cts"],
                    &["index"],
                )
                .or_else(|| {
                    path.strip_suffix(".js")
                        .and_then(|stem| self.file_candidates(stem, &["ts", "tsx"], &[]))
                })
            }
            "py" | "pyi" => {
                let relative = target.bytes().take_while(|&ch| ch == b'.').count();
                let mut base = if relative == 0 {
                    String::new()
                } else {
                    folder.to_owned()
                };
                for _ in 1..relative {
                    base = base
                        .rsplit_once('/')
                        .map_or("", |(parent, _)| parent)
                        .into();
                }
                let path = virtual_path(&base, &target[relative..].replace('.', "/"))?;
                self.file_candidates(&path, &["py", "pyi"], &["__init__"])
            }
            "rs" => {
                let source = target.split(['{', ' ', ';']).next()?.trim_end_matches("::");
                let (base, module) = if let Some(module) = source.strip_prefix("crate::") {
                    let path = from.rsplit_once("/src/").map_or(
                        if from.starts_with("src/") {
                            "src".into()
                        } else {
                            folder.into()
                        },
                        |(crate_dir, _)| format!("{crate_dir}/src"),
                    );
                    (path, module)
                } else if let Some(module) = source.strip_prefix("super::") {
                    (
                        folder
                            .rsplit_once('/')
                            .map_or("", |(parent, _)| parent)
                            .into(),
                        module,
                    )
                } else {
                    (
                        folder.into(),
                        source.strip_prefix("self::").unwrap_or(source),
                    )
                };
                let mut modules: Vec<_> = module.split("::").collect();
                while !modules.is_empty() {
                    let path = virtual_path(&base, &modules.join("/"))?;
                    if let Some(file) = self.file_candidates(&path, &["rs"], &["mod", "lib"]) {
                        return Some(file);
                    }
                    modules.pop();
                }
                None
            }
            "go" => {
                let package = target.split('/').next_back()?;
                unique(self.files.iter().filter_map(|(path, node)| {
                    let (dir, _) = path.rsplit_once('/')?;
                    (path.ends_with(".go") && dir.rsplit('/').next() == Some(package))
                        .then_some(*node)
                }))
            }
            _ => None,
        }
    }

    fn file_candidates(
        &self,
        path: &str,
        extensions: &[&str],
        defaults: &[&str],
    ) -> Option<&'a Node> {
        if let Some(&exact) = self.files.get(path) {
            return Some(exact);
        }
        for extension in extensions {
            if let Some(&exact) = self.files.get(format!("{path}.{extension}").as_str()) {
                return Some(exact);
            }
            for name in defaults {
                if let Some(&exact) = self
                    .files
                    .get(format!("{path}/{name}.{extension}").as_str())
                {
                    return Some(exact);
                }
            }
        }
        None
    }
}

fn is_type(node: &Node) -> bool {
    matches!(
        node.kind.as_str(),
        "class" | "interface" | "record" | "struct" | "union" | "enum" | "type" | "delegate"
    )
}

fn unique<T>(mut values: impl Iterator<Item = T>) -> Option<T> {
    let value = values.next()?;
    values.next().is_none().then_some(value)
}

fn virtual_path(folder: &str, target: &str) -> Option<String> {
    let target = target.replace('\\', "/").replace("%20", " ");
    if target.starts_with('/') || target.contains(':') {
        return None;
    }
    let mut parts: Vec<_> = folder.split('/').filter(|part| !part.is_empty()).collect();
    for part in target.split('/') {
        match part {
            "" | "." => {}
            ".." => {
                parts.pop()?;
            }
            part => parts.push(part),
        }
    }
    (!parts.is_empty()).then(|| parts.join("/"))
}
