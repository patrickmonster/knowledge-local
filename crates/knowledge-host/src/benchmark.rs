use super::*;
use sha2::{Digest, Sha256};
use std::collections::{HashMap, HashSet};
use std::time::{SystemTime, UNIX_EPOCH};

fn now() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs()
}

fn terms(text: &str) -> Vec<String> {
    let mut tokens = Vec::new();
    for word in text
        .split(|c: char| !c.is_alphanumeric())
        .filter(|s| !s.is_empty())
    {
        tokens.push(word.to_lowercase());
        let letters: Vec<_> = word.chars().collect();
        tokens.extend(
            letters
                .windows(2)
                .filter(|pair| pair.iter().all(|c| ('가'..='힣').contains(c)))
                .map(|pair| pair.iter().collect()),
        );
    }
    tokens
}

pub(super) fn rerank(query: &str, hits: &mut [Value], size: usize) {
    let query: HashSet<_> = terms(query).into_iter().collect();
    let mut passages = Vec::new();
    let mut frequency = HashMap::new();
    for (i, doc) in hits.iter().enumerate() {
        let body: Vec<_> = doc["body"].as_str().unwrap_or_default().chars().collect();
        let title = doc["title"].as_str().unwrap_or_default();
        let starts = (0..body.len().max(1)).step_by(size - size / 8);
        for start in starts {
            let text: String = body[start..(start + size).min(body.len())].iter().collect();
            let words = terms(&format!("{title} {text}"));
            let mut counts = HashMap::new();
            for term in &words {
                if query.contains(term) {
                    *counts.entry(term.clone()).or_insert(0usize) += 1;
                }
            }
            for term in counts.keys() {
                *frequency.entry(term.clone()).or_insert(0usize) += 1;
            }
            passages.push((i, words.len(), counts));
            if start + size >= body.len() {
                break;
            }
        }
    }
    let count = passages.len().max(1) as f64;
    let average = (passages.iter().map(|(_, n, _)| n).sum::<usize>() as f64 / count).max(1.0);
    let mut scores = vec![0.0f64; hits.len()];
    for (i, length, counts) in passages {
        let score = counts
            .iter()
            .map(|(term, &tf)| {
                let df = frequency[term] as f64;
                let idf = (1.0 + (count - df + 0.5) / (df + 0.5)).ln();
                let tf = tf as f64;
                idf * tf * 2.2 / (tf + 1.2 * (0.25 + 0.75 * length as f64 / average))
            })
            .sum();
        scores[i] = scores[i].max(score);
    }
    let mut order: Vec<_> = (0..hits.len()).collect();
    order.sort_by(|&a, &b| scores[b].total_cmp(&scores[a]));
    let ranked: Vec<_> = order.into_iter().map(|i| hits[i].clone()).collect();
    hits.clone_from_slice(&ranked);
}

fn configuration(value: &Value) -> Result<Value> {
    let mode = value["mode"].as_str().unwrap_or("keyword");
    let mode = if mode == "lexical" { "keyword" } else { mode };
    ensure!(
        matches!(mode, "keyword" | "semantic" | "hybrid"),
        "벤치마크 검색 방식 오류"
    );
    let size = match value["reranker"].as_str() {
        None => {
            ensure!(
                value["chunk_size"].is_null(),
                "청크 길이는 BM25와 함께 지정해야 합니다"
            );
            None
        }
        Some("bm25") => {
            let size = value["chunk_size"]
                .as_u64()
                .filter(|n| matches!(n, 800 | 1600 | 3200))
                .context("벤치마크 청크 길이 오류")?;
            Some(size)
        }
        _ => anyhow::bail!("지원하지 않는 재정렬 방식"),
    };
    Ok(json!({"mode":mode,"no_synonyms":value["no_synonyms"]==true,
        "reranker":size.map(|_|"bm25"),"chunk_size":size}))
}

fn score(relevant: &HashSet<String>, hits: &[Value]) -> (f64, f64) {
    let mut seen = HashSet::new();
    let mut first = 0.0;
    for (i, hit) in hits.iter().take(5).enumerate() {
        if let Some(id) = hit["document_id"].as_str()
            && relevant.contains(id)
            && seen.insert(id)
            && first == 0.0
        {
            first = 1.0 / (i + 1) as f64;
        }
    }
    (seen.len() as f64 / relevant.len().max(1) as f64, first)
}

impl Host {
    pub(super) async fn benchmark_case(
        &self,
        project: &Value,
        sample: &Value,
        config: &Value,
    ) -> Result<Value> {
        let relevant = sample["relevant"]
            .as_array()
            .context("평가 문서가 필요합니다")?;
        ensure!((1..=50).contains(&relevant.len()), "평가 문서 수 오류");
        let mut expected = HashSet::new();
        for item in relevant {
            let id = item["document_id"]
                .as_str()
                .context("문서 ID가 필요합니다")?;
            let document = self
                .0
                .store
                .call("get_document", json!({"project_id":project,"id":id}))
                .await?;
            let revision = item["revision"]
                .as_i64()
                .or_else(|| item["current_revision"].as_i64());
            ensure!(
                revision.is_some()
                    && document["revision"].as_i64() == revision
                    && document["status"] == "active"
                    && document["deleted_at"].is_null()
                    && expected.insert(id.to_owned()),
                "평가 문서 버전을 확인하세요"
            );
        }
        if config["mode"] != "keyword" {
            let engine = self
                .0
                .engine
                .call("get_index_status", json!({"project_id":project}))
                .await?;
            let vectors = self
                .0
                .vectors
                .call("get_embedding_status", json!({"project_id":project}))
                .await?;
            ensure!(
                vectors["ready"] == true
                    && engine["chunks"].is_u64()
                    && engine["chunks"] == vectors["indexed_chunks"],
                "벤치마크 실행 전에 임베딩 색인을 완료하세요"
            );
        }
        let report = self
            .search_report(
                json!({"project_id":project,"query":sample["query"],
            "mode":config["mode"],"no_synonyms":config["no_synonyms"],"bm25":config["chunk_size"],
            "limit":15,"documents_only":true,"status":"active"}),
                false,
            )
            .await?;
        ensure!(
            report["actual_mode"] == config["mode"],
            "벤치마크 실행에 임베딩이 필요합니다"
        );
        let (recall, mrr) = score(
            &expected,
            report["hits"].as_array().context("평가 검색 결과 누락")?,
        );
        Ok(
            json!({"recall_at_5":recall,"mrr_at_5":mrr,"elapsed_ms":report["diagnostics"]["elapsed_ms"]}),
        )
    }

    async fn benchmark_dataset(
        &self,
        project: &Value,
        ids: Option<&Vec<Value>>,
    ) -> Result<Vec<Value>> {
        let dataset: Vec<Value> = serde_json::from_value(
            self.0
                .store
                .call(
                    "retrieval_dataset",
                    json!({"project_id":project,"sample_ids":ids}),
                )
                .await?,
        )?;
        if let Some(ids) = ids {
            return ids
                .iter()
                .map(|id| {
                    dataset
                        .iter()
                        .find(|row| row["id"] == *id)
                        .cloned()
                        .context("기준 피드백이 변경되었습니다")
                })
                .collect();
        }
        Ok(dataset)
    }

    async fn benchmark_run(
        &self,
        project: &Value,
        dataset: &[Value],
        configs: &[Value],
        name: &str,
    ) -> Result<Value> {
        ensure!(!dataset.is_empty(), "평가에 사용할 피드백이 없습니다");
        let mut results = vec![Vec::new(); configs.len()];
        for (case, sample) in dataset.iter().enumerate() {
            for i in 0..configs.len() {
                let index = (i + case) % configs.len();
                results[index].push(
                    self.benchmark_case(project, sample, &configs[index])
                        .await?,
                );
            }
        }
        let metrics: Vec<_> = configs
            .iter()
            .zip(results)
            .map(|(config, rows)| {
                let average = |key: &str| {
                    rows.iter()
                        .map(|r| r[key].as_f64().unwrap_or_default())
                        .sum::<f64>()
                        / rows.len() as f64
                };
                let mut times: Vec<_> = rows
                    .iter()
                    .filter_map(|r| r["elapsed_ms"].as_f64())
                    .collect();
                times.sort_by(f64::total_cmp);
                let mut metric = config.clone();
                metric["recall_at_5"] = json!(average("recall_at_5"));
                metric["mrr_at_5"] = json!(average("mrr_at_5"));
                metric["mean_ms"] = json!(average("elapsed_ms"));
                metric["p95_ms"] = json!(times[(times.len() * 95).div_ceil(100) - 1]);
                metric
            })
            .collect();
        Ok(
            json!({"name":name,"dataset_hash":format!("{:x}",Sha256::digest(serde_json::to_vec(dataset)?)),
            "sample_count":dataset.len(),"metrics":metrics,"sample_ids":dataset.iter().map(|row| &row["id"]).collect::<Vec<_>>()}),
        )
    }

    async fn save_run(&self, project: &Value, mut run: Value) -> Result<Value> {
        let saved = self
            .0
            .store
            .call(
                "retrieval_save_run",
                json!({"project_id":project,"run":run}),
            )
            .await?;
        run["id"] = saved["id"].clone();
        Ok(run)
    }

    pub(super) async fn benchmark(&self, op: &str, args: Value) -> Result<Value> {
        let project = &args["project_id"];
        match op {
            "benchmark_retrieval" => {
                self.benchmark_case(project, &args, &configuration(&args)?)
                    .await
            }
            "run_retrieval_benchmark" => {
                let configs: Vec<_> = args["configurations"]
                    .as_array()
                    .context("평가 설정이 필요합니다")?
                    .iter()
                    .map(configuration)
                    .collect::<Result<_>>()?;
                ensure!(
                    (2..=6).contains(&configs.len())
                        && configs
                            .iter()
                            .map(Value::to_string)
                            .collect::<HashSet<_>>()
                            .len()
                            == configs.len(),
                    "서로 다른 평가 설정 2~6개가 필요합니다"
                );
                let name = args["name"]
                    .as_str()
                    .unwrap_or("Retrieval benchmark")
                    .trim();
                ensure!(
                    (1..=100).contains(&name.chars().count()),
                    "평가 이름 길이 오류"
                );
                let dataset = self.benchmark_dataset(project, None).await?;
                let run = self
                    .benchmark_run(project, &dataset, &configs, name)
                    .await?;
                self.save_run(project, run).await
            }
            "recommend_retrieval_settings" => self.recommend(project, &args).await,
            "set_benchmark_monitor" => {
                let _lock = self.0.retrieval_monitor.lock().await;
                let mut monitor = Value::Null;
                if args["enabled"] != false {
                    let run = self.baseline(project, &args["run_id"]).await?;
                    self.baseline_dataset(project, &run).await?;
                    let interval = args["interval_hours"].as_u64().unwrap_or(24);
                    let quality = args["quality_drop"].as_f64().unwrap_or(0.05);
                    let latency = args["latency_increase"].as_f64().unwrap_or(0.25);
                    ensure!(
                        (1..=8760).contains(&interval)
                            && quality > 0.0
                            && quality <= 1.0
                            && latency > 0.0
                            && latency <= 100.0,
                        "평가 주기 또는 허용 범위 오류"
                    );
                    monitor = json!({"baseline_id":run["id"],"interval_hours":interval,
                        "quality_drop":quality,"latency_increase":latency,"state":"scheduled","next_at":now()});
                }
                self.0
                    .store
                    .call(
                        "retrieval_save_monitor",
                        json!({"project_id":project,"monitor":monitor}),
                    )
                    .await?;
                Ok(monitor)
            }
            _ => unreachable!(),
        }
    }

    async fn historical_runs(&self, project: &Value) -> Result<Vec<Value>> {
        let mut history = Vec::new();
        loop {
            let page: Vec<Value> = serde_json::from_value(
                self.0
                    .store
                    .call(
                        "list_benchmark_runs",
                        json!({"project_id":project,"limit":100,"offset":history.len()}),
                    )
                    .await?,
            )?;
            let finished = page.len() < 100;
            history.extend(page);
            if finished {
                return Ok(history);
            }
        }
    }

    async fn baseline(&self, project: &Value, id: &Value) -> Result<Value> {
        self.historical_runs(project)
            .await?
            .into_iter()
            .find(|run| id.is_null() || run["id"] == *id)
            .context("기준 평가를 찾을 수 없습니다")
    }

    async fn recommend(&self, project: &Value, args: &Value) -> Result<Value> {
        let history = self.historical_runs(project).await?;
        let Some(index) = history
            .iter()
            .position(|run| args["run_id"].is_null() || run["id"] == args["run_id"])
        else {
            return Ok(json!({"status":"no_runs","options":[]}));
        };
        let baseline = &history[index];
        let keys = |run: &Value| -> Result<HashSet<String>> {
            run["metrics"]
                .as_array()
                .context("평가 지표 누락")?
                .iter()
                .map(|m| Ok(configuration(m)?.to_string()))
                .collect()
        };
        let configs = keys(baseline)?;
        let mut totals = HashMap::<String, (Value, usize, [f64; 4])>::new();
        for run in history.iter().skip(index) {
            if run["dataset_hash"] != baseline["dataset_hash"]
                || run["sample_count"] != baseline["sample_count"]
                || keys(run)? != configs
            {
                continue;
            }
            for metric in run["metrics"].as_array().unwrap() {
                let config = configuration(metric)?;
                let (_, count, sums) = totals
                    .entry(config.to_string())
                    .or_insert((config, 0, [0.0; 4]));
                *count += 1;
                for (i, key) in ["recall_at_5", "mrr_at_5", "mean_ms", "p95_ms"]
                    .iter()
                    .enumerate()
                {
                    let n = metric[key].as_f64().unwrap_or_default();
                    if i == 3 {
                        sums[i] = sums[i].max(n);
                    } else {
                        sums[i] += n;
                    }
                }
            }
        }
        let budget = args["max_p95_ms"].as_f64().unwrap_or(0.0);
        let mut options: Vec<_> = totals
            .into_values()
            .map(|(mut config, count, sums)| {
                let [recall, mrr, mean, p95] = sums;
                let recall = recall / count as f64;
                let mrr = mrr / count as f64;
                config["runs"] = json!(count);
                config["recall_at_5"] = json!(recall);
                config["mrr_at_5"] = json!(mrr);
                config["mean_ms"] = json!(mean / count as f64);
                config["p95_ms"] = json!(p95);
                config["quality"] = json!((recall + mrr) / 2.0);
                config["excluded"] = if recall == 0.0 || mrr == 0.0 {
                    json!("no_hits")
                } else if budget > 0.0 && p95 > budget {
                    json!("over_budget")
                } else {
                    Value::Null
                };
                config
            })
            .collect();
        let rank = |v: &Value| {
            let n = |key: &str| v[key].as_f64().unwrap_or_default();
            if args["priority"] == "speed" {
                [n("p95_ms"), n("mean_ms"), -n("quality")]
            } else {
                [-n("quality"), n("p95_ms"), n("mean_ms")]
            }
        };
        options.sort_by(|a, b| {
            (!a["excluded"].is_null())
                .cmp(&(!b["excluded"].is_null()))
                .then_with(|| {
                    rank(a)
                        .partial_cmp(&rank(b))
                        .unwrap_or(std::cmp::Ordering::Equal)
                })
                .then_with(|| a.to_string().cmp(&b.to_string()))
        });
        let best = options
            .first()
            .filter(|v| v["excluded"].is_null())
            .map(rank);
        for option in &mut options {
            option["recommended"] =
                json!(option["excluded"].is_null() && best == Some(rank(option)));
        }
        Ok(
            json!({"status":if best.is_some() {"recommended"} else {"no_eligible"},"options":options}),
        )
    }

    async fn baseline_dataset(&self, project: &Value, baseline: &Value) -> Result<Vec<Value>> {
        let ids = baseline["sample_ids"]
            .as_array()
            .context("평가 표본 누락")?;
        let dataset = self.benchmark_dataset(project, Some(ids)).await?;
        ensure!(
            baseline["dataset_hash"]
                == format!("{:x}", Sha256::digest(serde_json::to_vec(&dataset)?)),
            "기준 피드백이 변경되었습니다"
        );
        Ok(dataset)
    }

    async fn monitor_run(&self, project: &Value, monitor: &Value) -> Result<(Value, bool)> {
        let baseline = self.baseline(project, &monitor["baseline_id"]).await?;
        let dataset = self.baseline_dataset(project, &baseline).await?;
        let metrics = baseline["metrics"].as_array().context("기준 지표 누락")?;
        let configurations = metrics
            .iter()
            .map(configuration)
            .collect::<Result<Vec<_>>>()?;
        let run = self
            .benchmark_run(project, &dataset, &configurations, "Scheduled benchmark")
            .await?;
        let quality = monitor["quality_drop"].as_f64().unwrap_or(0.05);
        let latency = monitor["latency_increase"].as_f64().unwrap_or(0.25);
        let degraded =
            metrics
                .iter()
                .zip(run["metrics"].as_array().unwrap())
                .any(|(before, after)| {
                    ["recall_at_5", "mrr_at_5"].iter().any(|key| {
                        before[key].as_f64().unwrap_or_default()
                            - after[key].as_f64().unwrap_or_default()
                            >= quality
                    }) || ["mean_ms", "p95_ms"].iter().any(|key| {
                        let baseline = before[key].as_f64().unwrap_or_default();
                        baseline > 0.0
                            && after[key].as_f64().unwrap_or_default() / baseline - 1.0 >= latency
                    })
                });
        Ok((run, degraded))
    }

    async fn tick_benchmark_monitors(&self) {
        let Ok(projects) = self.projects().await else {
            return;
        };
        for p in projects {
            let project = &p["id"];
            let key = json!({"project_id":project});
            let Ok(mut monitor) = self
                .0
                .store
                .call("retrieval_monitor_state", key.clone())
                .await
            else {
                continue;
            };
            if monitor["next_at"].as_u64().is_none_or(|time| time > now()) {
                continue;
            }
            let result = self.monitor_run(project, &monitor).await;
            let _lock = self.0.retrieval_monitor.lock().await;
            if self
                .0
                .store
                .call("retrieval_monitor_state", key)
                .await
                .ok()
                .as_ref()
                != Some(&monitor)
            {
                continue;
            }
            let previous = monitor["state"].clone();
            match result {
                Ok((run, degraded)) => {
                    if let Ok(saved) = self.save_run(project, run).await {
                        monitor["last_run_id"] = saved["id"].clone();
                        monitor["state"] = json!(if degraded { "degraded" } else { "healthy" });
                    } else {
                        monitor["state"] = json!("failed");
                    }
                }
                Err(_) => {
                    monitor["state"] = json!("failed");
                }
            }
            if previous != monitor["state"] {
                monitor["transition"] = json!(if monitor["state"] == "healthy"
                    && (previous == "degraded" || previous == "failed")
                {
                    "recovered"
                } else {
                    monitor["state"].as_str().unwrap_or("failed")
                });
                monitor["transition_at"] = json!(now());
            }
            monitor["last_at"] = json!(now());
            monitor["next_at"] =
                json!(now() + 3600 * monitor["interval_hours"].as_u64().unwrap_or(24));
            if self
                .0
                .store
                .call(
                    "retrieval_save_monitor",
                    json!({"project_id":project,"monitor":monitor}),
                )
                .await
                .is_ok()
            {
                self.0
                    .changes
                    .fetch_add(1, std::sync::atomic::Ordering::Relaxed);
            }
        }
    }
}

pub(super) fn start(host: &Host) {
    let weak = Arc::downgrade(&host.0);
    tokio::spawn(async move {
        loop {
            tokio::time::sleep(std::time::Duration::from_secs(60)).await;
            let Some(inner) = weak.upgrade() else {
                break;
            };
            let host = Host(inner);
            host.tick_benchmark_monitors().await;
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;
    #[tokio::test]
    async fn scheduled_evaluation_records_degradation_recovery_and_stale_baseline() -> Result<()> {
        let temp = tempfile::tempdir()?;
        let root = temp.path();
        let path = root.join("project");
        std::fs::create_dir(&path)?;
        let host = Host::open(root.join("data"), root.join("resources"), root.join("mcp"))?;
        let project = host.register(path).await?["id"].clone();
        host.dispatch("save_settings", json!({"search_log_queries":true}))
            .await?;
        let doc = host
            .tool(
                "create_document",
                json!({
                    "project_id":project,"title":"Reconciliation","body":"Settlement evidence"
                }),
            )
            .await?;
        let search = host
            .dispatch(
                "search_report",
                json!({
                    "project_id":project,"query":"unmatched keyword","mode":"keyword"
                }),
            )
            .await?;
        host.tool(
            "submit_feedback",
            json!({
                "project_id":project,"search_id":search["search_id"],"helpful":true,
                "document_id":doc["id"],"revision":doc["revision"]
            }),
        )
        .await?;
        let dataset = host.benchmark_dataset(&project, None).await?;
        let configs = [configuration(&json!({"mode":"keyword"}))?];
        let healthy = host
            .benchmark_run(&project, &dataset, &configs, "Fixture")
            .await?;
        let mut baseline = healthy.clone();
        // Simulate a historical run whose ranking was better than the current corpus.
        baseline["metrics"][0]["recall_at_5"] = json!(1.0);
        baseline["metrics"][0]["mrr_at_5"] = json!(1.0);
        baseline["metrics"][0]["mean_ms"] = json!(0.0);
        baseline["metrics"][0]["p95_ms"] = json!(0.0);
        let saved = host.save_run(&project, baseline).await?;
        let mut monitor = host
            .tool(
                "set_benchmark_monitor",
                json!({
                    "project_id":project,"run_id":saved["id"],"interval_hours":1
                }),
            )
            .await?;
        host.tick_benchmark_monitors().await;
        let state = || host.tool("get_benchmark_monitor", json!({"project_id":project}));
        let status = state().await?;
        assert_eq!(status["state"], "degraded");
        assert!(status["last_run_id"].is_string());
        assert!(status["next_at"].as_u64().unwrap() > status["last_at"].as_u64().unwrap());
        // Inject a healthy reference while retaining the degraded state to test the next tick.
        let mut healthy = healthy;
        healthy["metrics"][0]["mean_ms"] = json!(0.0);
        healthy["metrics"][0]["p95_ms"] = json!(0.0);
        let saved = host.save_run(&project, healthy).await?;
        monitor["baseline_id"] = saved["id"].clone();
        monitor["state"] = json!("degraded");
        monitor["next_at"] = json!(0);
        host.0
            .store
            .call(
                "retrieval_save_monitor",
                json!({"project_id":project,"monitor":monitor}),
            )
            .await?;
        host.tick_benchmark_monitors().await;
        let mut status = state().await?;
        assert_eq!(status["state"], "healthy");
        assert_eq!(status["transition"], "recovered");

        host.tool("update_document",json!({
            "project_id":project,"id":doc["id"],"revision":doc["revision"],"body":"Revised evidence"
        })).await?;
        status["next_at"] = json!(0);
        host.0
            .store
            .call(
                "retrieval_save_monitor",
                json!({"project_id":project,"monitor":status}),
            )
            .await?;
        host.tick_benchmark_monitors().await;
        assert_eq!(state().await?["state"], "failed");
        Ok(())
    }

    #[test]
    fn ranking_metrics_and_passage_reranker() {
        let mut hits = vec![
            json!({"document_id":"a","body":"different words"}),
            json!({"document_id":"b","body":"rare 결제"}),
            json!({"document_id":"c","body":"another page"}),
        ];
        let relevant = HashSet::from(["b".into(), "missing".into()]);
        assert_eq!(score(&relevant, &hits), (0.5, 0.5));
        rerank("rare 결제", &mut hits, 800);
        assert_eq!(score(&relevant, &hits), (0.5, 1.0));
    }
}
