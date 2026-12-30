//! 합성 소스의 장시간 색인·검색을 재현하는 독립 엔진 부하.
use std::collections::BTreeMap;
use std::env;
use std::fs;
use std::io::{self, Write};
use std::path::{Path, PathBuf};
use std::thread;
use std::time::{Duration, Instant};

use anyhow::{Context, Result, ensure};
use knowledge_engine::Engine;
use serde_json::{Value, json};

const PROJECT: &str = "synthetic-soak";
const FUNCTIONS: usize = 10;

fn main() -> Result<()> {
    let mut args = env::args_os().skip(1);
    let workspace = PathBuf::from(args.next().context("새 임시 작업 경로가 필요합니다")?);
    let files = number(args.next(), "파일 수")?;
    let seconds = number(args.next(), "측정 시간")?;
    let interval = number(args.next(), "증분 간격")?;
    let pause = number(args.next(), "검색 간격")?;
    ensure!(
        args.next().is_none()
            && (4..=10_000).contains(&files)
            && (1..=3_600).contains(&seconds)
            && (1..=600).contains(&interval)
            && pause <= 1_000,
        "유효한 측정 인수가 필요합니다"
    );
    fs::create_dir(&workspace)?;
    let root = workspace.join("합성 저장소");
    fs::create_dir(&root)?;

    let started = Instant::now();
    for index in 0..files {
        write_source(&root, index, 0)?;
    }
    emit(json!({"event":"generated", "files":files, "wall_ms":ms(started.elapsed())}))?;
    let mut engine = Engine::open(&workspace.join("db"))?;
    let input = json!({"project_id":PROJECT,"path":root});
    let started = Instant::now();
    let indexed = engine.call("index_project", input.clone())?;
    let initial_ms = ms(started.elapsed());
    expect_size(&indexed, files)?;
    ensure!(
        indexed["changed_files"] == files,
        "최초 색인 건수가 예상과 다릅니다"
    );
    emit(json!({"event":"baseline", "wall_ms":initial_ms, "status":indexed}))?;

    let sample_file = 3;
    let sample_leaf = key(sample_file, 0);
    let leaf = exact(&mut engine, &sample_leaf, &relative(sample_file, 0))?;
    let entry = exact(&mut engine, &key(sample_file, 9), &relative(sample_file, 0))?;

    let start = Instant::now();
    let horizon = Duration::from_secs(seconds as u64);
    let interval = Duration::from_secs(interval as u64);
    let pause = Duration::from_millis(pause as u64);
    let mut next_delta = interval;
    let mut next_progress = Duration::from_secs(60);
    let mut round = 0;
    let mut queries = 0usize;
    let mut timings = BTreeMap::<&str, Vec<u64>>::new();
    while start.elapsed() < horizon {
        let elapsed = start.elapsed();
        if elapsed >= next_delta {
            round += 1;
            let operation = Instant::now();
            mutate(&root, round)?;
            let reindex_started = Instant::now();
            let indexed = engine.call("index_project", input.clone())?;
            let reindex = reindex_started.elapsed();
            expect_size(&indexed, files)?;
            ensure!(
                indexed["changed_files"] == 3 && indexed["removed_files"] == 2,
                "증분 색인 건수가 예상과 다릅니다"
            );
            verify_delta(&mut engine, round)?;
            let checked = operation.elapsed();
            timings
                .entry("incremental_index")
                .or_default()
                .push(us(reindex));
            timings
                .entry("incremental_with_checks")
                .or_default()
                .push(us(checked));
            emit(json!({
                "event":"incremental", "round":round, "elapsed_ms":ms(start.elapsed()),
                "index_ms":ms(reindex), "verified_ms":ms(checked), "status":indexed,
            }))?;
            next_delta = start.elapsed() + interval;
            continue;
        }

        let index = 3 + queries.wrapping_mul(7_919) % (files - 3);
        let target = key(index, (queries / 7) % 9);
        let operation = Instant::now();
        let kind = match queries % 50 {
            0 => {
                let result = engine.call(
                    "graph_search",
                    json!({
                        "project_id":PROJECT, "query":target, "limit":8, "budget":320
                    }),
                )?;
                ensure!(
                    result
                        .as_array()
                        .is_some_and(|items| items.iter().any(|item| {
                            item["title"] == target && item["path"] == relative(index, 0)
                        })),
                    "그래프 검색 출처를 찾을 수 없습니다"
                );
                "graph_search"
            }
            1 => {
                let result = engine.call(
                    "find_path",
                    json!({
                        "project_id":PROJECT, "source":entry, "target":leaf, "directed":true
                    }),
                )?;
                ensure!(
                    result["path"] == json!([entry, leaf]),
                    "호출 경로가 예상과 다릅니다"
                );
                "find_path"
            }
            2 => {
                let result = engine.call(
                    "search_code",
                    json!({
                        "project_id":PROJECT, "query":"steadycommon", "limit":10
                    }),
                )?;
                ensure!(
                    result.as_array().is_some_and(|items| !items.is_empty()),
                    "공통 검색 결과가 비었습니다"
                );
                "keyword_common"
            }
            _ => {
                exact(&mut engine, &target, &relative(index, 0))?;
                "keyword_exact"
            }
        };
        timings
            .entry(kind)
            .or_default()
            .push(us(operation.elapsed()));
        queries += 1;
        if start.elapsed() >= next_progress {
            emit(json!({
                "event":"progress", "elapsed_ms":ms(start.elapsed()),
                "queries":queries, "incremental_rounds":round,
            }))?;
            next_progress += Duration::from_secs(60);
        }
        thread::sleep(pause.min(horizon.saturating_sub(start.elapsed())));
    }
    let wall = start.elapsed();

    let restarted = Instant::now();
    drop(engine);
    let mut reopened = Engine::open(&workspace.join("db"))?;
    let final_status = reopened.call("get_index_status", json!({"project_id":PROJECT}))?;
    expect_size(&final_status, files)?;
    if round > 0 {
        verify_delta(&mut reopened, round)?;
    }
    exact(&mut reopened, &sample_leaf, &relative(sample_file, 0))?;
    let mut metrics = BTreeMap::new();
    for (name, mut samples) in timings {
        samples.sort_unstable();
        metrics.insert(name, json!({
            "count":samples.len(),
            "mean_us":samples.iter().map(|&sample| u128::from(sample)).sum::<u128>() / samples.len() as u128,
            "p50_us":percentile(&samples, 50),
            "p95_us":percentile(&samples, 95),
            "max_us":samples.last(),
        }));
    }
    emit(json!({
        "event":"complete", "steady_wall_ms":ms(wall), "initial_index_ms":initial_ms,
        "reopen_wall_ms":ms(restarted.elapsed()), "queries":queries, "incremental_rounds":round,
        "latencies":metrics, "final_status":final_status,
    }))?;
    Ok(())
}

fn number(arg: Option<std::ffi::OsString>, label: &str) -> Result<usize> {
    arg.and_then(|value| value.into_string().ok())
        .and_then(|value| value.parse().ok())
        .with_context(|| format!("유효한 {label} 인수가 필요합니다"))
}

fn relative(index: usize, round: usize) -> String {
    let suffix = if matches!(index, 1 | 2) && round % 2 == 1 {
        "변경"
    } else {
        "기본"
    };
    format!("구역{:03}/파일{index:05}-{suffix}.rs", index / 100)
}

fn key(index: usize, slot: usize) -> String {
    format!("steadykey{index:05}k{slot:02}")
}

fn marker(index: usize, round: usize) -> String {
    format!("soakmarker{index:02}r{round:04}")
}

fn source(index: usize, round: usize) -> String {
    let mut lines = Vec::with_capacity(FUNCTIONS);
    for slot in 0..9 {
        let name = if slot == 0 && matches!(index, 0 | 2) {
            marker(index, round)
        } else {
            key(index, slot)
        };
        let common = if index % 100 == 3 && slot == 5 {
            " // steadycommon"
        } else {
            ""
        };
        lines.push(format!("pub fn {name}() -> usize {{ {slot} }}{common}"));
    }
    let called = if matches!(index, 0 | 2) {
        marker(index, round)
    } else {
        key(index, 0)
    };
    lines.push(format!(
        "pub fn {}() -> usize {{ {called}() }}",
        key(index, 9)
    ));
    lines.join("\n")
}

fn write_source(root: &Path, index: usize, round: usize) -> Result<()> {
    let path = root.join(relative(index, round));
    fs::create_dir_all(path.parent().context("소스 폴더가 필요합니다")?)?;
    fs::write(path, source(index, round))?;
    Ok(())
}

fn mutate(root: &Path, round: usize) -> Result<()> {
    write_source(root, 0, round)?;
    fs::rename(
        root.join(relative(1, round - 1)),
        root.join(relative(1, round)),
    )?;
    fs::remove_file(root.join(relative(2, round - 1)))?;
    write_source(root, 2, round)?;
    Ok(())
}

fn verify_delta(engine: &mut Engine, round: usize) -> Result<()> {
    for index in [0, 2] {
        let _ = exact(engine, &marker(index, round), &relative(index, round))?;
        let obsolete = engine.call(
            "search_code",
            json!({
                "project_id":PROJECT, "query":marker(index, round - 1), "limit":1,
            }),
        )?;
        ensure!(obsolete == json!([]), "이전 청크가 검색되었습니다");
    }
    let _ = exact(engine, &key(1, 0), &relative(1, round))?;
    let obsolete = engine.call(
        "get_file_context",
        json!({
            "project_id":PROJECT, "path":relative(1, round - 1),
        }),
    );
    ensure!(obsolete.is_err(), "이동 이전 경로가 그래프에 남았습니다");
    Ok(())
}

fn exact(engine: &mut Engine, query: &str, path: &str) -> Result<String> {
    let result = engine.call(
        "search_code",
        json!({
            "project_id":PROJECT,"query":query,"limit":4
        }),
    )?;
    let hit = &result[0];
    ensure!(
        hit["title"] == query && hit["path"] == path,
        "정확 검색의 제목 또는 출처가 예상과 다릅니다 ({query} · {path})"
    );
    Ok(hit["node_id"]
        .as_str()
        .context("검색 결과에 엔진 노드 ID가 없습니다")?
        .to_owned())
}

fn expect_size(status: &Value, files: usize) -> Result<()> {
    let nodes = status["nodes"].as_u64().unwrap_or_default() as usize;
    ensure!(
        status["files"] == files
            && status["symbols"] == files * FUNCTIONS
            && status["chunks"].as_u64().unwrap_or_default() >= (files * FUNCTIONS) as u64
            && nodes >= files * (FUNCTIONS + 1),
        "색인 크기가 예상과 다릅니다 ({status})"
    );
    ensure!(
        status["syntax_errors"] == 0 && status["unresolved_relationships"] == 0,
        "합성 코드 분석 중 오류가 발생했습니다"
    );
    Ok(())
}

fn emit(value: Value) -> Result<()> {
    let mut stdout = io::stdout().lock();
    writeln!(stdout, "{value}")?;
    stdout.flush()?;
    Ok(())
}

fn percentile(sorted: &[u64], percentage: usize) -> u64 {
    sorted[(sorted.len() * percentage).div_ceil(100) - 1]
}

fn ms(duration: Duration) -> u64 {
    duration.as_millis() as u64
}

fn us(duration: Duration) -> u64 {
    duration.as_micros() as u64
}
