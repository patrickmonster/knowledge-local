use super::*;
use std::collections::HashMap;

pub(super) async fn pages(worker: &Worker, op: &str, mut input: Value) -> Result<Vec<Value>> {
    let mut all = Vec::new();
    input["limit"] = json!(500);
    loop {
        input["offset"] = json!(all.len());
        let page = worker.call(op, input.clone()).await?;
        let mut page: Vec<Value> = serde_json::from_value(page)?;
        if page.is_empty() {
            break;
        }
        let end = page.len() < 500;
        all.append(&mut page);
        if end {
            break;
        }
    }
    Ok(all)
}

impl Host {
    pub(super) async fn index(&self, id: &Value) -> Result<Value> {
        let _guard = self.0.indexing.lock().await;
        let key = id.as_str().context("프로젝트가 필요합니다")?;
        let attempts;
        let deferred;
        {
            let mut jobs = self.0.jobs.write().await;
            if let Some(job) = jobs.get(key)
                && matches!(job["state"].as_str(), Some("paused" | "cancelled"))
            {
                return Ok(job.clone());
            }
            let old = jobs.get(key).cloned().unwrap_or_default();
            deferred = (old["retries_exhausted"] == true
                || old["retry_at"]
                    .as_u64()
                    .is_some_and(|at| at > epoch_seconds()))
            .then_some(old.clone());
            attempts = old["embedding_attempts"].as_u64().unwrap_or(0);
            jobs.insert(
                key.to_string(),
                json!({"state":"indexing","files":0,"nodes":0,"edges":0,"symbols":0,"progress":0,"embedding_attempts":attempts}),
            );
        }
        let result = self.perform_index(id, key, deferred.is_some()).await;
        let mut jobs = self.0.jobs.write().await;
        if let Some(job) = jobs.get_mut(key)
            && !matches!(job["state"].as_str(), Some("paused" | "cancelled"))
        {
            if let Err(error) = &result {
                job["state"] = json!("failed");
                job["error"] = json!(error.to_string());
                if error.to_string() == "임베딩 색인 실패" {
                    job["embedding_attempts"] = json!(attempts + 1);
                    if attempts < 5 {
                        let delay = 30 * (1 << attempts);
                        job["retry_at"] = json!(epoch_seconds() + delay);
                        let weak = Arc::downgrade(&self.0);
                        let id = key.to_owned();
                        tokio::spawn(async move {
                            tokio::time::sleep(Duration::from_secs(delay)).await;
                            if let Some(host) = weak.upgrade() {
                                let _ = host.dirty.send(id).await;
                            }
                        });
                    } else {
                        job["retries_exhausted"] = json!(true);
                    }
                }
            } else if let Some(previous) = deferred {
                *job = previous;
            } else {
                jobs.remove(key);
            }
        }
        result
    }
    async fn perform_index(&self, id: &Value, key: &str, skip_vectors: bool) -> Result<Value> {
        let input = json!({"project_id":id});
        let p = self.0.store.call("get_project", input.clone()).await?;
        let path = Path::new(p["path"].as_str().context("경로 없음")?);
        ensure!(
            path.canonicalize()? == path,
            "등록 이후 경로가 변경되었습니다"
        );
        let mut documents = pages(&self.0.store, "list_documents", input.clone()).await?;
        for kind in ["decision", "task", "issue", "memory"] {
            let mut items = pages(
                &self.0.store,
                "list_entries",
                json!({"project_id":id,"kind":kind}),
            )
            .await?;
            documents.append(&mut items);
        }
        let mut index = input.clone();
        index["path"] = p["path"].clone();
        index["documents"] = Value::Array(documents);
        let result = self.0.engine.call("index_project", index).await?;
        let status = self
            .0
            .vectors
            .call("get_embedding_status", json!({}))
            .await?;
        if !skip_vectors && status["installed"] == true {
            let mut offset = 0;
            let total = result["chunks"].as_u64().unwrap_or_default();
            let mut cursor = 0i64;
            'pages: loop {
                let page = self
                    .0
                    .engine
                    .call("chunk_page", json!({"project_id":id,"after":cursor}))
                    .await?;
                let items = page["items"].as_array().context("청크 누락")?;
                cursor = page["cursor"].as_i64().context("청크 순서 누락")?;
                // 각 배치가 끝날 때 검색, 정지 및 취소 요청이 먼저 처리될 수 있게 한다.
                for batch in items
                    .chunks(8)
                    .chain(std::iter::once(&[][..]).filter(|_| items.is_empty()))
                {
                    {
                        let mut jobs = self.0.jobs.write().await;
                        let job = jobs.get_mut(key).context("색인 작업 없음")?;
                        if matches!(job["state"].as_str(), Some("paused" | "cancelled")) {
                            return Ok(job.clone());
                        }
                        let attempts = job["embedding_attempts"].clone();
                        *job = result.clone();
                        job["embedding_attempts"] = attempts;
                        job["state"] = json!("running");
                        job["progress"] = json!(offset * 100 / total.max(1));
                    }
                    let n = batch.len() as u64;
                    let last = n == 0 || offset + n >= total;
                    let sync = json!({"project_id":id,"first":offset==0,"last":last,"items":batch});
                    self.0
                        .vectors
                        .call("sync", sync)
                        .await
                        .context("임베딩 색인 실패")?;
                    if last {
                        break 'pages;
                    }
                    offset += n;
                }
            }
        }
        Ok(result)
    }
    pub(super) async fn retry_embeddings(&self, args: Value, rebuild: bool) -> Result<Value> {
        let id = &args["project_id"];
        self.0
            .store
            .call("get_project", json!({"project_id":id}))
            .await?;
        {
            let _guard = self.0.indexing.lock().await;
            let status = self
                .0
                .vectors
                .call("get_embedding_status", json!({}))
                .await?;
            ensure!(status["installed"] == true, "임베딩 모델을 설치해야 합니다");
            self.0.vectors.call("reload", json!({})).await?;
            if rebuild {
                self.0
                    .vectors
                    .call("clear_project", json!({"project_id":id}))
                    .await?;
            }
            self.0
                .jobs
                .write()
                .await
                .remove(id.as_str().context("프로젝트 누락")?);
        }
        self.index(id).await
    }

    pub(super) async fn search(&self, args: Value) -> Result<Value> {
        Ok(self.search_report(args, true).await?["hits"].take())
    }

    pub(super) async fn search_report(&self, args: Value, record: bool) -> Result<Value> {
        let started = std::time::Instant::now();
        let query = args["query"]
            .as_str()
            .filter(|q| !q.trim().is_empty() && q.len() < 16384)
            .context("유효한 검색어가 필요합니다")?;
        let mode = args["mode"].as_str().unwrap_or("hybrid");
        ensure!(
            matches!(mode, "keyword" | "semantic" | "hybrid" | "graph"),
            "지원하지 않는 검색 방식"
        );
        let project = &args["project_id"];
        let limit = args["limit"].as_u64().unwrap_or(20).clamp(1, 100) as usize;
        let thresholds = self
            .0
            .store
            .call("get_search_thresholds", json!({"project_id":project}))
            .await?;
        let requested_floor = args
            .get("min_score")
            .map(|value| {
                let floor = value.as_f64().context("검색 점수 하한은 숫자여야 합니다")?;
                ensure!((0.0..=2.0).contains(&floor), "검색 점수 하한 범위 오류");
                Ok::<_, anyhow::Error>(floor)
            })
            .transpose()?
            .unwrap_or_default();
        let min_score = requested_floor.max(thresholds["min_score"].as_f64().unwrap_or_default());
        let expanded = if args["no_synonyms"] == true {
            Vec::new()
        } else {
            expanded_terms(query, &self.glossary(project).await?)
        };
        let mut input = args.clone();
        input["limit"] = json!(limit.max(20));
        input["trash"] = json!(false);
        input["query"] = json!(
            std::iter::once(query)
                .chain(expanded.iter().map(String::as_str))
                .collect::<Vec<_>>()
                .join(" ")
        );
        let mut vector = Value::Null;
        let mut fallback = None;
        if mode != "keyword" {
            match self
                .0
                .vectors
                .call("query_diagnostics", input.clone())
                .await
            {
                Ok(value) if value.is_object() => {
                    if value["scanned_chunks"] == 0 {
                        fallback = Some("no_vectors");
                    }
                    vector = value;
                }
                Ok(_) => fallback = Some("model_unavailable"),
                Err(_) => fallback = Some("embedding_failed"),
            }
        }
        let scanned = vector["scanned_chunks"].as_u64();
        let coverage = if mode != "keyword" && vector["coverage"].is_null() {
            self.0
                .vectors
                .call("query_coverage", input.clone())
                .await
                .unwrap_or(Value::Null)
        } else {
            vector["coverage"].clone()
        };
        let mut actual = match (mode, fallback) {
            ("keyword", _) => "keyword",
            (_, Some(_)) => "keyword_fallback",
            ("graph", _) => "hybrid",
            _ => mode,
        };
        let lexical_started = std::time::Instant::now();
        let mut lexical = Vec::new();
        let mut code_error = false;
        for term in std::iter::once(query)
            .chain(expanded.iter().map(String::as_str))
            .filter(|_| actual != "semantic")
        {
            input["query"] = json!(term);
            let mut docs = self.0.store.call("search_documents", input.clone()).await?;
            for doc in docs.as_array_mut().context("검색 결과 누락")? {
                doc["document_id"] = doc["id"].clone();
                doc["source_type"] = json!("document");
            }
            lexical.push(docs);
            if args["documents_only"] != true {
                match self.0.engine.call("search_index", input.clone()).await {
                    Ok(items) => lexical.push(items),
                    Err(_) => code_error = true,
                }
            }
        }
        let lexical_ms =
            (actual != "semantic").then(|| lexical_started.elapsed().as_secs_f64() * 1000.0);
        let semantic = vector["hits"].take();
        let mut lists = if actual == "semantic" {
            Vec::new()
        } else {
            lexical
        };
        lists.push(semantic);
        let graph = if args["graph"] == true || mode == "graph" {
            self.0
                .store
                .call("retrieval_graph_data", json!({"project_id":project}))
                .await?
        } else {
            Value::Null
        };
        let mut ranked = fuse(&lists);
        if mode == "graph" {
            let mut graph_input = args.clone();
            graph_input["limit"] = input["limit"].clone();
            graph_input["seeds"] = json!(&ranked[..ranked.len().min(20)]);
            match self.0.engine.call("graph_search", graph_input).await {
                Ok(items) if items.as_array().is_some_and(|items| !items.is_empty()) => {
                    ranked = serde_json::from_value(items)?;
                    actual = "graph";
                }
                Err(_) => code_error = true,
                _ => {}
            }
        }
        let mut current = Vec::new();
        for mut item in ranked {
            if let Some(id) = item["document_id"].as_str() {
                let key = json!({"project_id":project,"id":id});
                match self.0.store.call("get_document", key.clone()).await {
                    Ok(doc) => {
                        if !doc["deleted_at"].is_null()
                            || doc["revision"] != item["revision"]
                            || (input["status"].is_string()
                                && input["status"] != "any"
                                && doc["status"] != input["status"])
                            || (input["kind"].is_string() && doc["kind"] != input["kind"])
                        {
                            continue;
                        }
                    }
                    Err(_) if args["documents_only"] == true => continue,
                    Err(_) => {
                        let Ok(entry) = self.0.store.call("get_entry", key).await else {
                            continue;
                        };
                        if entry["revision"] != item["revision"] {
                            continue;
                        }
                        item["entry_id"] = item["document_id"].take();
                        item["source_type"] = entry["kind"].clone();
                    }
                }
            } else if args["documents_only"] == true {
                continue;
            }
            item["project_id"] = project.clone();
            current.push(item);
        }
        if let Some(size) = args["bm25"].as_u64() {
            ensure!(matches!(size, 800 | 1600 | 3200), "벤치마크 청크 길이 오류");
            current.truncate(15);
            for item in &mut current {
                let doc = self
                    .0
                    .store
                    .call(
                        "get_document",
                        json!({"project_id":project,"id":item["document_id"]}),
                    )
                    .await?;
                item["body"] = doc["body"].clone();
            }
            super::benchmark::rerank(query, &mut current, size as usize);
        }
        let replaced: std::collections::HashSet<String> = serde_json::from_value(
            self.0
                .store
                .call("retrieval_superseded", json!({"project_id":project}))
                .await?,
        )?;
        for item in &mut current {
            item["superseded"] = json!(
                item["document_id"]
                    .as_str()
                    .is_some_and(|id| replaced.contains(id))
            );
        }
        let before_floor = current.len();
        current.retain(|item| {
            item["score"]
                .as_f64()
                .is_some_and(|score| score >= min_score)
        });
        let score_excluded = before_floor - current.len();
        current.sort_by_key(|item| item["superseded"] == true);
        current.truncate(limit);
        let related = if args["graph"] == true || mode == "graph" {
            super::retrieval::expand_graph(&graph, &current, query, &expanded, &args)
        } else {
            Value::Null
        };
        let elapsed_ms = started.elapsed().as_secs_f64() * 1000.0;
        let mut search_id = Value::Null;
        if record && let Ok(saved) = self.0.store.call("record_search", json!({
            "project_id":project,"query":query,"mode":mode,"result_count":current.len(),"elapsed_ms":elapsed_ms
        })).await {
            search_id = saved["id"].clone();
            for item in &mut current { item["search_id"] = search_id.clone(); }
        }
        Ok(
            json!({"hits":current,"search_id":search_id,"requested_mode":mode,"actual_mode":actual,
            "expanded_terms":expanded,"graph":related,"diagnostics":{"fallback":fallback,
            "code_index_error":code_error,"elapsed_ms":elapsed_ms,"lexical_ms":lexical_ms,
            "embed_ms":vector["embed_ms"],"vector_ms":vector["vector_ms"],"scanned_chunks":scanned,
            "total_chunks":coverage["total_chunks"],"unindexed_chunks":coverage["unindexed_chunks"],
            "indexed_chunks":coverage["indexed_chunks"],
            "min_score":min_score,"score_excluded":score_excluded,
            "vector_review":vector["vector_ms"].as_f64().zip(thresholds["vector_p95_ms"].as_f64()).is_some_and(|(n,t)| n>=t)
                || vector["scanned_chunks"].as_u64().zip(thresholds["scanned_chunks"].as_u64()).is_some_and(|(n,t)| n>=t)}}),
        )
    }

    pub(super) async fn glossary(&self, project: &Value) -> Result<Vec<Vec<String>>> {
        let rows: Vec<Value> = serde_json::from_value(
            self.0
                .store
                .call("retrieval_glossary", json!({"project_id":project}))
                .await?,
        )?;
        Ok(rows.iter().map(glossary_terms).collect())
    }

    pub(super) async fn search_projects(&self, args: Value, allowed: Vec<Value>) -> Result<Value> {
        let selected = args["project_ids"].as_array();
        if let Some(ids) = selected {
            ensure!(
                !ids.is_empty() && ids.iter().all(|id| allowed.iter().any(|p| p["id"] == *id)),
                "허용되지 않은 프로젝트입니다"
            );
        }
        let mut hits = Vec::new();
        let mut projects = Vec::new();
        for project in allowed
            .iter()
            .filter(|p| selected.is_none_or(|ids| ids.contains(&p["id"])))
        {
            let mut input = args.clone();
            input["project_id"] = project["id"].clone();
            let report = self.search_report(input, false).await?;
            for mut hit in serde_json::from_value::<Vec<Value>>(report["hits"].clone())? {
                hit["project_name"] = project["name"].clone();
                hits.push(hit);
            }
            projects.push(
                json!({"project_id":project["id"],"actual_mode":report["actual_mode"],
                "project_name":project["name"],"expanded_terms":report["expanded_terms"],
                "diagnostics":report["diagnostics"],"graph":report["graph"]}),
            );
        }
        hits.sort_by(|a, b| {
            (a["superseded"] == true)
                .cmp(&(b["superseded"] == true))
                .then_with(|| {
                    b["score"]
                        .as_f64()
                        .unwrap_or_default()
                        .total_cmp(&a["score"].as_f64().unwrap_or_default())
                })
                .then_with(|| a["project_id"].as_str().cmp(&b["project_id"].as_str()))
                .then_with(|| a["id"].as_str().cmp(&b["id"].as_str()))
        });
        hits.truncate(args["limit"].as_u64().unwrap_or(20).clamp(1, 100) as usize);
        Ok(
            json!({"hits":hits,"projects":projects,"requested_mode":args["mode"].as_str().unwrap_or("hybrid")}),
        )
    }
}

fn epoch_seconds() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs()
}

fn glossary_terms(doc: &Value) -> Vec<String> {
    let title = doc["title"].as_str().unwrap_or_default();
    let mut terms = vec![
        title
            .strip_prefix("용어:")
            .unwrap_or(title)
            .trim()
            .to_owned(),
    ];
    let mut section = false;
    for line in doc["body"]
        .as_str()
        .unwrap_or_default()
        .lines()
        .map(str::trim)
    {
        if let Some(heading) = line.strip_prefix('#') {
            section = matches!(
                heading
                    .trim_start_matches('#')
                    .trim()
                    .to_lowercase()
                    .as_str(),
                "동의어" | "synonyms"
            );
            continue;
        }
        let aliases = line
            .strip_prefix("동의어:")
            .or_else(|| line.strip_prefix("Synonyms:"))
            .or_else(|| section.then_some(line));
        if let Some(aliases) = aliases {
            terms.extend(
                aliases
                    .split(',')
                    .map(|term| term.trim().trim_start_matches(['-', '*']).trim())
                    .filter(|term| !term.is_empty() && term.chars().count() <= 120)
                    .take(20)
                    .map(str::to_owned),
            );
        }
        if terms.len() >= 21 {
            break;
        }
    }
    terms
}

pub(super) fn mentions(text: &str, term: &str) -> bool {
    if term.is_empty() {
        return false;
    }
    let hangul = |c: char| ('가'..='힣').contains(&c);
    let word = |c: char| c.is_alphanumeric() || c == '_';
    let korean = term.ends_with(hangul);
    text.match_indices(term).any(|(i, found)| {
        !text[..i].chars().next_back().is_some_and(word)
            && !text[i + found.len()..]
                .chars()
                .next()
                .is_some_and(|c| word(c) && !(korean && hangul(c)))
    })
}

fn expanded_terms(query: &str, glossary: &[Vec<String>]) -> Vec<String> {
    let query = query.to_lowercase();
    let mut seen = std::collections::HashSet::new();
    glossary
        .iter()
        .filter(|terms| {
            terms
                .iter()
                .any(|term| mentions(&query, &term.to_lowercase()))
        })
        .flatten()
        .filter(|term| {
            let term = term.to_lowercase();
            !mentions(&query, &term) && seen.insert(term)
        })
        .take(20)
        .cloned()
        .collect()
}

fn fuse(lists: &[Value]) -> Vec<Value> {
    let mut by_id = HashMap::new();
    for list in lists {
        let Some(rows) = list.as_array() else {
            continue;
        };
        let mut seen = std::collections::HashSet::new();
        for (i, r) in rows.iter().enumerate() {
            let Some(id) = ["document_id", "node_id", "id"]
                .iter()
                .find_map(|key| r[key].as_str())
            else {
                continue;
            };
            if !seen.insert(id) {
                continue;
            }
            let (score, _) = by_id.entry(id).or_insert_with(|| (0f64, r.clone()));
            *score += 1. / (61. + i as f64);
        }
    }
    let mut ranked: Vec<_> = by_id.into_iter().collect();
    ranked.sort_by(|a, b| b.1.0.total_cmp(&a.1.0).then(a.0.cmp(b.0)));
    ranked
        .into_iter()
        .map(|(_, (score, mut item))| {
            item["score"] = json!(score);
            item
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn glossary_supports_korean_suffix_and_english_boundaries() {
        let terms = glossary_terms(
            &json!({"title":"용어: 결제","body":"## 동의어\n- PG, checkout\n## 설명\nnot an alias"}),
        );
        assert_eq!(
            expanded_terms("결제를 처리", std::slice::from_ref(&terms)),
            ["PG", "checkout"]
        );
        assert_eq!(expanded_terms("upgrade", &[terms]), Vec::<String>::new());
    }
}
