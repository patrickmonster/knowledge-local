use super::*;
use std::collections::HashMap;

async fn pages(worker: &Worker, op: &str, mut input: Value) -> Result<Vec<Value>> {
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
        {
            let mut jobs = self.0.jobs.write().await;
            if let Some(job) = jobs.get(key)
                && matches!(job["state"].as_str(), Some("paused" | "cancelled"))
            {
                return Ok(job.clone());
            }
            jobs.insert(
                key.to_string(),
                json!({"state":"indexing","files":0,"nodes":0,"edges":0,"symbols":0,"progress":0}),
            );
        }
        let result = self.perform_index(id, key).await;
        let mut jobs = self.0.jobs.write().await;
        if let Some(job) = jobs.get_mut(key)
            && !matches!(job["state"].as_str(), Some("paused" | "cancelled"))
        {
            if let Err(error) = &result {
                job["state"] = json!("failed");
                job["error"] = json!(error.to_string());
            } else {
                jobs.remove(key);
            }
        }
        result
    }
    async fn perform_index(&self, id: &Value, key: &str) -> Result<Value> {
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
        if status["ready"] == true {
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
                        *job = result.clone();
                        job["state"] = json!("running");
                        job["progress"] = json!(offset * 100 / total.max(1));
                    }
                    let n = batch.len() as u64;
                    let last = n == 0 || offset + n >= total;
                    let sync = json!({"project_id":id,"first":offset==0,"last":last,"items":batch});
                    if self.0.vectors.call("sync", sync).await.is_err() {
                        eprintln!("임베딩이 중단되어 키워드 검색을 사용합니다.");
                        break 'pages;
                    }
                    if last {
                        break 'pages;
                    }
                    offset += n;
                }
            }
        }
        Ok(result)
    }
    pub(super) async fn search(&self, args: Value) -> Result<Value> {
        let started = std::time::Instant::now();
        let results = self.retrieve(args.clone()).await?;
        let mut current = Vec::new();
        for mut item in serde_json::from_value::<Vec<Value>>(results)? {
            // 색인보다 원본 수정이 앞선 경우 과거 본문과 삭제한 기억을 다시 보여주지 않는다.
            if let Some(id) = item["document_id"].as_str() {
                let key = json!({"project_id":args["project_id"],"id":id});
                match self.0.store.call("get_document", key.clone()).await {
                    Ok(doc)
                        if !doc["deleted_at"].is_null() || doc["revision"] != item["revision"] =>
                    {
                        continue;
                    }
                    Ok(_) => {}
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
            }
            current.push(item);
        }
        let mut results = Value::Array(current);
        let record = json!({"project_id":args["project_id"],"query":args["query"],"mode":args["mode"].as_str().unwrap_or("hybrid"),"result_count":results.as_array().map_or(0,Vec::len),"elapsed_ms":started.elapsed().as_millis()});
        if let Ok(saved) = self.0.store.call("record_search", record).await
            && let Some(rows) = results.as_array_mut()
        {
            for item in rows {
                item["search_id"] = saved["id"].clone();
            }
        }
        Ok(results)
    }

    async fn retrieve(&self, mut args: Value) -> Result<Value> {
        ensure!(
            args["query"]
                .as_str()
                .is_some_and(|s| !s.trim().is_empty() && s.len() < 16384),
            "유효한 검색어가 필요합니다"
        );
        let mode = args["mode"].as_str().unwrap_or("hybrid").to_owned();
        ensure!(
            matches!(mode.as_str(), "keyword" | "semantic" | "hybrid" | "graph"),
            "지원하지 않는 검색 방식"
        );
        let mut docs = self.0.store.call("search_documents", args.clone()).await?;
        if let Some(items) = docs.as_array_mut() {
            for doc in items {
                doc["document_id"] = doc["id"].clone();
                doc["source_type"] = json!("document");
            }
        }
        let code = self
            .0
            .engine
            .call("search_index", args.clone())
            .await
            .unwrap_or_else(|_| json!([]));
        let vectors = if mode == "keyword" {
            json!([])
        } else {
            self.0
                .vectors
                .call("query", args.clone())
                .await
                .unwrap_or_else(|_| json!([]))
        };
        let ranked = if mode == "semantic" && vectors.as_array().is_some_and(|a| !a.is_empty()) {
            vectors
        } else {
            fuse([docs, code, vectors])
        };
        if mode == "graph" {
            args["seeds"] = ranked.clone();
            if let Ok(graph) = self.0.engine.call("graph_search", args).await
                && graph.as_array().is_some_and(|v| !v.is_empty())
            {
                return Ok(graph);
            }
        }
        Ok(ranked)
    }
}

fn fuse(lists: [Value; 3]) -> Value {
    let mut by_id = HashMap::new();
    for list in &lists {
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
    Value::Array(
        ranked
            .into_iter()
            .take(20)
            .map(|(_, (score, mut item))| {
                item["score"] = json!(score);
                item
            })
            .collect(),
    )
}
