use anyhow::Result;
use knowledge_embedding::Vectors;
use serde_json::json;
use std::time::Instant;

fn main() -> Result<()> {
    let home = tempfile::tempdir()?;
    std::fs::create_dir(home.path().join("models"))?;
    std::os::unix::fs::symlink(
        std::env::var("KL_TEST_MODEL")?,
        home.path().join("models/bge-m3"),
    )?;
    let mut vectors = Vectors::open(home.path(), std::env::var("KL_TEST_ORT")?.into())?;
    let start = Instant::now();
    assert_eq!(vectors.invoke("reload", json!({}))?, true);
    let loaded = start.elapsed();
    let items: Vec<_> = (0..128)
        .map(|i| {
            json!({
                "id": i.to_string(), "title": format!("계정 설정 {i}"),
                "body": "사용자 로그인과 비밀번호 초기화 방법을 안내합니다."
            })
        })
        .collect();
    let input = json!({"project_id":"one", "items":items});
    let start = Instant::now();
    assert_eq!(vectors.invoke("sync", input.clone())?["changed"], 128);
    let elapsed = start.elapsed();
    assert_eq!(vectors.invoke("sync", input)?["changed"], 0);
    println!(
        "로드 {loaded:?}, 128건 {elapsed:?}, 초당 {:.2}건",
        128.0 / elapsed.as_secs_f64()
    );
    Ok(())
}
