use super::*;
use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};

fn rows(value: &Value) -> impl Iterator<Item = &Value> {
    value.as_array().into_iter().flatten()
}

pub(super) fn superseded(graph: &Value) -> HashSet<String> {
    let active: HashSet<_> = rows(&graph["documents"])
        .filter(|doc| doc["status"] == "active")
        .filter_map(|doc| doc["id"].as_str())
        .collect();
    rows(&graph["edges"])
        .filter(|edge| edge["kind"] == "supersedes")
        .filter(|edge| {
            edge["source"]
                .as_str()
                .is_some_and(|id| active.contains(id))
        })
        .filter_map(|edge| edge["target"].as_str().map(str::to_owned))
        .collect()
}

pub(super) fn expand_graph(
    graph: &Value,
    hits: &[Value],
    query: &str,
    expanded: &[String],
    args: &Value,
) -> Value {
    let hit_ids: HashSet<_> = hits
        .iter()
        .filter_map(|hit| hit["document_id"].as_str())
        .collect();
    let seeds: Vec<_> = hits
        .iter()
        .filter_map(|hit| hit["document_id"].as_str())
        .take(5)
        .collect();
    let mut paths = BTreeMap::<&str, Vec<Value>>::new();
    for edge in rows(&graph["edges"]) {
        let (Some(source), Some(target)) = (edge["source"].as_str(), edge["target"].as_str())
        else {
            continue;
        };
        for (seed, candidate, direction) in
            [(source, target, "outgoing"), (target, source, "incoming")]
        {
            if seeds.contains(&seed) && !hit_ids.contains(candidate) {
                paths
                    .entry(candidate)
                    .or_default()
                    .push(json!({"kind":"link","relation":edge["kind"],
                    "document_id":seed,"direction":direction}));
            }
        }
    }
    let query = query.to_lowercase();
    let aliases = expanded.join(" ").to_lowercase();
    let seed_concepts: BTreeMap<_, _> = rows(&graph["documents"])
        .filter(|doc| doc["revision"] == doc["extracted_revision"])
        .filter_map(|doc| {
            let id = doc["id"].as_str()?;
            seeds.contains(&id).then_some((id, &doc["concepts"]))
        })
        .flat_map(|(id, concepts)| {
            rows(concepts)
                .filter_map(move |concept| Some((concept_key(concept["name"].as_str()?), id)))
        })
        .collect();
    let mut names = BTreeSet::new();
    for document in rows(&graph["documents"]) {
        let Some(id) = document["id"].as_str() else {
            continue;
        };
        if hit_ids.contains(id) {
            continue;
        }
        for concept in rows(&document["concepts"]) {
            let Some(name) = concept["name"].as_str() else {
                continue;
            };
            let normalized = concept_key(name);
            let seed = seed_concepts.get(&normalized);
            if normalized.chars().count() < 2
                || (!super::search::mentions(&query, &normalized)
                    && !super::search::mentions(&aliases, &normalized)
                    && seed.is_none())
            {
                continue;
            }
            if names.len() >= 10 && !names.contains(&normalized) {
                continue;
            }
            names.insert(normalized);
            paths.entry(id).or_default().push(json!({"kind":"concept","name":name,
                "document_id":seed,"evidence":concept["evidence"],"stale":document["revision"]!=document["extracted_revision"]}));
        }
    }
    let replaced = superseded(graph);
    let mut related: Vec<_> = rows(&graph["documents"]).filter_map(|doc| {
        let id = doc["id"].as_str()?;
        let status = args["status"].as_str().unwrap_or("active");
        if (status != "any" && doc["status"] != status)
            || (args["kind"].is_string() && doc["kind"] != args["kind"]) { return None; }
        Some(json!({"id":id,"title":doc["title"],"via":paths.remove(id)?,"superseded":replaced.contains(id)}))
    }).collect();
    related.sort_by(|a, b| {
        (a["superseded"] == true)
            .cmp(&(b["superseded"] == true))
            .then_with(|| rows(&b["via"]).count().cmp(&rows(&a["via"]).count()))
            .then_with(|| a["id"].as_str().cmp(&b["id"].as_str()))
    });
    let limit = args["graph_limit"].as_u64().unwrap_or(8).clamp(1, 20) as usize;
    let truncated = related.len() > limit;
    related.truncate(limit);
    json!({"seeds":seeds,"concepts":names,"related":related,"truncated":truncated})
}

fn concept_key(name: &str) -> String {
    name.trim()
        .chars()
        .map(|c| match c {
            '\u{ff01}'..='\u{ff5e}' => char::from_u32(c as u32 - 0xfee0).unwrap(),
            '\u{3000}' => ' ',
            _ => c,
        })
        .flat_map(char::to_lowercase)
        .collect()
}

fn distances(edges: &[Value], center: &str, depth: usize) -> HashMap<String, usize> {
    let mut visited = HashMap::from([(center.to_owned(), 0)]);
    let mut frontier = vec![center.to_owned()];
    for distance in 1..=depth {
        let mut next = Vec::new();
        for edge in edges {
            let (Some(a), Some(b)) = (edge["source"].as_str(), edge["target"].as_str()) else {
                continue;
            };
            for (from, to) in [(a, b), (b, a)] {
                if frontier.iter().any(|id| id == from) && !visited.contains_key(to) {
                    visited.insert(to.to_owned(), distance);
                    next.push(to.to_owned());
                }
            }
        }
        frontier = next;
        if frontier.is_empty() {
            break;
        }
    }
    visited
}

impl Host {
    pub(super) async fn document_graph(&self, args: Value) -> Result<Value> {
        let data = self
            .0
            .store
            .call("retrieval_graph_data", args.clone())
            .await?;
        let center = args["center_id"].as_str();
        let status = args["status"].as_str().unwrap_or("active");
        let query = args["query"].as_str().unwrap_or_default().to_lowercase();
        let mut docs: Vec<_> = rows(&data["documents"])
            .filter(|doc| {
                doc["id"].as_str() == center
                    || ((status == "any" || doc["status"] == status)
                        && args["kinds"]
                            .as_array()
                            .is_none_or(|kinds| kinds.contains(&doc["kind"]))
                        && doc["title"]
                            .as_str()
                            .unwrap_or_default()
                            .to_lowercase()
                            .contains(&query))
            })
            .collect();
        let eligible_ids: HashSet<_> = docs.iter().filter_map(|doc| doc["id"].as_str()).collect();
        let mut edges: Vec<_> = rows(&data["edges"])
            .filter(|edge| has_endpoints(edge, &eligible_ids))
            .cloned()
            .collect();
        let distance = center.map(|id| {
            distances(
                &edges,
                id,
                args["depth"].as_u64().unwrap_or(2).clamp(1, 3) as usize,
            )
        });
        if let Some(distance) = &distance {
            docs.retain(|doc| {
                doc["id"]
                    .as_str()
                    .is_some_and(|id| distance.contains_key(id))
            });
        }
        let mut degrees = HashMap::<&str, usize>::new();
        for edge in rows(&data["edges"]) {
            for key in ["source", "target"] {
                if let Some(id) = edge[key].as_str() {
                    *degrees.entry(id).or_default() += 1;
                }
            }
        }
        if args["isolated"] == true {
            docs.retain(|doc| {
                doc["id"]
                    .as_str()
                    .is_some_and(|id| !degrees.contains_key(id))
            });
        }
        docs.sort_by_key(|doc| {
            let id = doc["id"].as_str().unwrap();
            (
                distance
                    .as_ref()
                    .and_then(|d| d.get(id))
                    .copied()
                    .unwrap_or(0),
                !degrees.contains_key(id),
            )
        });
        let eligible = docs.len();
        docs.truncate(args["limit"].as_u64().unwrap_or(300).clamp(1, 500) as usize);
        let ids: HashSet<_> = docs.iter().filter_map(|doc| doc["id"].as_str()).collect();
        edges.retain(|edge| has_endpoints(edge, &ids));
        let replaced = superseded(&data);
        let mut relations = BTreeMap::<&str, usize>::new();
        for edge in &edges {
            *relations
                .entry(edge["kind"].as_str().unwrap_or("related"))
                .or_default() += 1;
        }
        let nodes: Vec<_> = docs.iter().map(|doc| {
            let id = doc["id"].as_str().unwrap();
            json!({"id":id,"label":doc["title"],"kind":"document","document_kind":doc["kind"],
                "document_id":id,"depth":distance.as_ref().and_then(|d| d.get(id)),"superseded":replaced.contains(id),
                "degree":degrees.get(id).copied().unwrap_or(0)})
        }).collect();
        let mut response = json!({"nodes":nodes,"edges":edges,"eligible":eligible,"truncated":eligible>nodes.len(),
            "isolated":nodes.iter().filter(|node| node["degree"] == 0).count(),"relations":relations});
        if args["suggest"] == true {
            let revisions: BTreeMap<_, _> = docs
                .iter()
                .filter_map(|doc| Some((doc["id"].as_str()?, doc["revision"].as_i64()?)))
                .collect();
            let value = self
                .0
                .vectors
                .call(
                    "vector_suggestions",
                    json!({"project_id":args["project_id"],
                "revisions":revisions,
                "min_similarity":args["min_similarity"],"edges":edges}),
                )
                .await?;
            response["suggestions"] = value["suggestions"].clone();
            response["suggestion_info"] = json!({"model":value["model"],"embedded":value["embedded"],
                "documents":nodes.len()});
        }
        Ok(response)
    }

    pub(super) async fn concepts(&self, args: Value, detail: bool) -> Result<Value> {
        let data = self
            .0
            .store
            .call("retrieval_graph_data", args.clone())
            .await?;
        let glossary = self.glossary(&args["project_id"]).await?;
        let aliases: HashMap<_, _> = glossary
            .iter()
            .filter_map(|group| Some((group.first()?, group)))
            .flat_map(|(head, group)| {
                group
                    .iter()
                    .map(move |term| (concept_key(term), head.as_str()))
            })
            .collect();
        let canonical = |name: &str| {
            let key = concept_key(name);
            aliases.get(&key).map_or(key, |name| concept_key(name))
        };
        let mut nodes = BTreeMap::<String, Value>::new();
        let mut edges = BTreeMap::<(String, String, String), Vec<Value>>::new();
        let (mut extracted, mut stale, mut pending) = (0, 0, 0);
        for doc in rows(&data["documents"]).filter(|doc| doc["status"] == "active") {
            let changed = doc["revision"] != doc["extracted_revision"];
            if doc["extracted_revision"].is_null() {
                pending += 1;
            } else if changed {
                stale += 1;
            } else {
                extracted += 1;
            }
            if args["document_id"].is_string() && args["document_id"] != doc["id"] {
                continue;
            }
            for concept in rows(&doc["concepts"]) {
                if args["type"].is_string() && args["type"] != concept["type"] {
                    continue;
                }
                let Some(name) = concept["name"].as_str() else {
                    continue;
                };
                let key = canonical(name);
                let label = aliases.get(&concept_key(name)).copied().unwrap_or(name);
                let node = nodes.entry(key.clone()).or_insert_with(|| {
                    json!({"id":key,"label":label,
                    "kind":concept["type"].as_str().filter(|s| !s.is_empty()).unwrap_or("concept"),
                    "description":concept["description"],"sources":[]})
                });
                node["sources"].as_array_mut().unwrap().push(
                    json!({"document_id":doc["id"],"title":doc["title"],
                    "revision":doc["revision"],"extracted_revision":doc["extracted_revision"],
                    "evidence":concept["evidence"],"stale":changed}),
                );
            }
            for edge in rows(&doc["relations"]) {
                let source = canonical(edge["source"].as_str().unwrap_or_default());
                let target = canonical(edge["target"].as_str().unwrap_or_default());
                if source == target {
                    continue;
                }
                let relation = edge["relation"].as_str().unwrap_or_default().to_owned();
                edges.entry((source,target,relation)).or_default().push(json!({
                    "document_id":doc["id"],"title":doc["title"],"evidence":edge["evidence"],"stale":changed
                }));
            }
        }
        let edges: Vec<_> = edges.into_iter().filter(|((a,b,_),_)| nodes.contains_key(a)&&nodes.contains_key(b))
            .map(|((a,b,kind),sources)| json!({"source":a,"target":b,"kind":kind,"documents":sources.len(),"sources":sources})).collect();
        for node in nodes.values_mut() {
            node["documents"] = json!(rows(&node["sources"]).count());
            node["stale"] = json!(
                rows(&node["sources"])
                    .filter(|s| s["stale"] == true)
                    .count()
            );
        }
        let center = args["concept_id"].as_str().map(canonical);
        if detail {
            let id = center.context("개념이 필요합니다")?;
            let mut node = nodes.remove(&id).context("개념을 찾을 수 없습니다")?;
            node["relations"] = json!(
                edges
                    .iter()
                    .filter(|e| e["source"] == id || e["target"] == id)
                    .collect::<Vec<_>>()
            );
            return Ok(node);
        }
        let distance = center.map(|id| {
            distances(
                &edges,
                &id,
                args["depth"].as_u64().unwrap_or(2).clamp(1, 2) as usize,
            )
        });
        let mut nodes: Vec<_> = nodes
            .into_values()
            .filter(|n| {
                distance
                    .as_ref()
                    .is_none_or(|d| d.contains_key(n["id"].as_str().unwrap()))
            })
            .collect();
        nodes.sort_by_key(|n| {
            (
                distance
                    .as_ref()
                    .and_then(|d| d.get(n["id"].as_str().unwrap()))
                    .copied()
                    .unwrap_or(0),
                std::cmp::Reverse(n["documents"].as_u64().unwrap_or(0)),
            )
        });
        let eligible = nodes.len();
        nodes.truncate(args["limit"].as_u64().unwrap_or(200).clamp(1, 500) as usize);
        let ids: HashSet<_> = nodes.iter().filter_map(|n| n["id"].as_str()).collect();
        let edges: Vec<_> = edges
            .iter()
            .filter(|edge| has_endpoints(edge, &ids))
            .collect();
        Ok(
            json!({"nodes":nodes,"edges":edges,"truncated":eligible>nodes.len(),
            "stats":{"extracted":extracted,"stale":stale,"pending":pending}}),
        )
    }
}

fn has_endpoints(edge: &Value, ids: &HashSet<&str>) -> bool {
    ["source", "target"]
        .into_iter()
        .all(|key| edge[key].as_str().is_some_and(|id| ids.contains(id)))
}
