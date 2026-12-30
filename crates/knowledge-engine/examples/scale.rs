//! 임시 저장소에 합성 문서와 소스를 만들고 실제 색인 및 재검색 비용을 측정한다.
use anyhow::Result;
use knowledge_engine::Engine;
use serde_json::json;
use std::{fs, time::Instant};

fn main() -> Result<()> {
    let workspace = tempfile::tempdir()?;
    let root = workspace.path().join("자료");
    fs::create_dir(&root)?;
    let mut engine = Engine::open(&workspace.path().join("db"))?;
    for size in [1_000, 10_000] {
        let docs=(0..size).map(|i|json!({"id":format!("doc-{i}"),"title":format!("계정 정책 {i}"),"body":format!("로그인 처리와 계정 복구 정책을 확인한다. loginPolicy{i}")})).collect::<Vec<_>>();
        let args = json!({"project_id":format!("docs{size}"),"path":root,"documents":docs});
        let now = Instant::now();
        let status = engine.call("index_project", args)?;
        let elapsed = now.elapsed();
        let mut timings = Vec::new();
        for n in 0..100 {
            let t = Instant::now();
            let hits = engine.call(
                "search_index",
                json!({"project_id":format!("docs{size}"),"query":format!("loginPolicy{}",n*7)}),
            )?;
            anyhow::ensure!(
                hits.as_array().is_some_and(|h| !h.is_empty()),
                "검색 결과가 누락되었습니다"
            );
            timings.push(t.elapsed().as_micros());
        }
        timings.sort_unstable();
        println!(
            "문서 {}건, 색인 {}ms, 검색 100건 평균 {}μs, P95 {}μs",
            status["documents"],
            elapsed.as_millis(),
            timings.iter().sum::<u128>() / 100,
            timings[94]
        );
    }
    for i in 0..10_000 {
        let source = (0..10)
            .map(|n| format!("fn handle_{i}_{n}() -> i64 {{ {n} }}\n"))
            .collect::<String>();
        fs::write(root.join(format!("module{i}.rs")), source)?;
    }
    let args = json!({"project_id":"code","path":root});
    let started = Instant::now();
    let stats = engine.call("index_project", args.clone())?;
    println!(
        "코드 {}건, 청크 {}, 노드 {}, 최초 색인 {}ms",
        stats["files"],
        stats["chunks"],
        stats["nodes"],
        started.elapsed().as_millis()
    );
    fs::write(root.join("module0.rs"), "fn changed() {}")?;
    let started = Instant::now();
    let delta = engine.call("index_project", args)?;
    println!(
        "변경 파일 {}건, 재색인 {}ms",
        delta["changed_files"],
        started.elapsed().as_millis()
    );
    anyhow::ensure!(delta["changed_files"] == 1 && stats["nodes"].as_u64().unwrap_or(0) >= 100_000);
    Ok(())
}
