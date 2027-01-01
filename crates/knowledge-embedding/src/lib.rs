mod projection;
use anyhow::{Context, Result, anyhow, ensure};
use ort::{session::Session, value::Tensor};
use rusqlite::{Connection, params};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use std::{
    fs,
    io::{self, Write},
    path::{Path, PathBuf},
    time::Duration,
};
use tokenizers::{PaddingParams, Tokenizer, TruncationParams};
use ureq::tls::{TlsConfig, TlsProvider};

const REV: &str = "5617a9f61b028005a4858fdac845db406aefb181";
const FILES: [(&str, u64, &str); 4] = [
    (
        "model.onnx",
        724923,
        "f84251230831afb359ab26d9fd37d5936d4d9bb5d1d5410e66442f630f24435b",
    ),
    (
        "tokenizer.json",
        17082821,
        "6710678b12670bc442b99edc952c4d996ae309a7020c1fa0096dd245c2faf790",
    ),
    (
        "Constant_7_attr__value",
        65552,
        "cdf16f72c5d07b36484056e601ed9687f78477e5d85cee85a34f2406b7fb5906",
    ),
    (
        "model.onnx_data",
        2266820608,
        "1eebfb28493f67bba03ce0ef64bfdc7fc5a3bd9d7493f818bb1d78cd798416b4",
    ),
];
#[cfg(target_os = "macos")]
pub const RUNTIME: (&str, &str) = (
    "libonnxruntime.1.24.3.dylib",
    "76831409ce6eded92b4cb343cf422c458a60c1ea1d5f3cfa69692ab7fcc67f0f",
);
#[cfg(windows)]
pub const RUNTIME: (&str, &str) = (
    "onnxruntime.dll",
    "4bc168111012971ae1ffef36c1f29c06b026d17e9063bd17f6390359fbe32a84",
);

fn verify(path: &Path, hash: &str) -> Result<()> {
    let mut sha = Sha256::new();
    io::copy(&mut fs::File::open(path)?, &mut sha)?;
    ensure!(
        format!("{:x}", sha.finalize()) == hash,
        "파일 무결성 검사 실패: {}",
        path.display()
    );
    Ok(())
}

pub fn prepare(dir: &Path) -> Result<()> {
    fs::create_dir_all(dir)?;
    let client = ureq::config::Config::builder()
        .tls_config(
            TlsConfig::builder()
                .provider(TlsProvider::NativeTls)
                .root_certs(ureq::tls::RootCerts::PlatformVerifier)
                .build(),
        )
        .timeout_recv_body(Some(Duration::from_secs(7200)))
        .build()
        .new_agent();
    for (name, len, sha) in FILES {
        let path = dir.join(name);
        if verify(&path, sha).is_ok() {
            continue;
        }
        let tmp = dir.join(format!("{name}.part"));
        let mut offset = tmp.metadata().map_or(0, |m| m.len());
        if offset >= len {
            offset = 0
        }
        let mut request = client.get(format!(
            "https://huggingface.co/BAAI/bge-m3/resolve/{REV}/onnx/{name}"
        ));
        if offset > 0 {
            request = request.header("Range", format!("bytes={offset}-"));
        }
        let mut response = request
            .call()
            .map_err(|_| anyhow!("{name} 다운로드 실패. 네트워크와 저장 공간을 확인해주세요."))?;
        let append = offset > 0 && response.status() == 206;
        let mut out = fs::OpenOptions::new()
            .create(true)
            .write(true)
            .append(append)
            .truncate(!append)
            .open(&tmp)?;
        let mut reader = response.body_mut().with_config().limit(len + 1).reader();
        io::copy(&mut reader, &mut out)?;
        out.flush()?;
        drop(out);
        if let Err(error) = verify(&tmp, sha) {
            fs::remove_file(tmp)?;
            return Err(error);
        }
        fs::rename(tmp, path)?;
    }
    let manifest = json!({"model":"BAAI/bge-m3","revision":REV,"dimensions":1024,"runtime":"1.24.3","pooling":"sentence_embedding","normalization":"L2","precision":"FP32","license":"MIT","files":FILES});
    fs::write(
        dir.join("manifest.json"),
        serde_json::to_vec_pretty(&manifest)?,
    )?;
    Ok(())
}

struct Model {
    session: Session,
    tokenizer: Tokenizer,
}
impl Model {
    fn open(dir: &Path, library: &Path, performance: Performance) -> Result<Self> {
        verify(library, RUNTIME.1).context("ONNX Runtime을 확인해주세요")?;
        for (name, _, hash) in FILES {
            verify(&dir.join(name), hash)?;
        }
        ort::init_from(library)?.commit();
        let session = Session::builder()
            .map_err(|e| anyhow!(e.to_string()))?
            .with_intra_threads(performance.threads)
            .map_err(|e| anyhow!(e.to_string()))?
            // 저메모리 모드에서는 FP32 가중치의 연산용 복사본을 따로 보관하지 않는다.
            .with_prepacking(performance.prepack)
            .map_err(|e| anyhow!(e.to_string()))?
            .commit_from_file(dir.join("model.onnx"))?;
        let mut tokenizer =
            Tokenizer::from_file(dir.join("tokenizer.json")).map_err(|e| anyhow!(e))?;
        tokenizer
            .with_truncation(Some(TruncationParams {
                max_length: 512,
                ..Default::default()
            }))
            .map_err(|e| anyhow!(e))?;
        tokenizer.with_padding(Some(PaddingParams {
            pad_id: 1,
            pad_token: "<pad>".into(),
            ..Default::default()
        }));
        Ok(Self { session, tokenizer })
    }
    fn encode(&mut self, texts: &[&str]) -> Result<Vec<Vec<u8>>> {
        let enc = self
            .tokenizer
            .encode_batch(texts.to_vec(), true)
            .map_err(|e| anyhow!(e))?;
        let shape = [enc.len(), enc.first().context("빈 배치")?.len()];
        let ids = enc
            .iter()
            .flat_map(|v| v.get_ids().iter().map(|&v| i64::from(v)))
            .collect::<Vec<_>>();
        let mask = enc
            .iter()
            .flat_map(|v| v.get_attention_mask().iter().map(|&v| i64::from(v)))
            .collect::<Vec<_>>();
        let out=self.session.run(ort::inputs!["input_ids"=>Tensor::from_array((shape,ids))?,"attention_mask"=>Tensor::from_array((shape,mask))?])?;
        let (dims, values) = out
            .get("sentence_embedding")
            .context("문장 출력 없음")?
            .try_extract_tensor::<f32>()?;
        ensure!(
            dims[..] == [texts.len() as i64, 1024],
            "벡터 차원이 다릅니다"
        );
        values
            .as_chunks::<1024>()
            .0
            .iter()
            .map(|row| {
                let norm = row.iter().map(|x| x * x).sum::<f32>().sqrt();
                ensure!(norm.is_finite() && norm > 0., "잘못된 임베딩입니다");
                Ok(row.iter().flat_map(|x| (x / norm).to_le_bytes()).collect())
            })
            .collect()
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Performance {
    threads: usize,
    prepack: bool,
    batch_size: usize,
    idle_seconds: u64,
}

impl Performance {
    pub fn from_settings(settings: &Value) -> Result<Self> {
        let number = |name: &str, default: usize, max: usize| -> Result<usize> {
            let Some(value) = settings.get(name) else {
                return Ok(default);
            };
            let n = value.as_u64().context("성능 설정에는 정수가 필요합니다")?;
            ensure!(
                (1..=max as u64).contains(&n),
                "{name} 값은 1~{max} 범위여야 합니다"
            );
            Ok(n as usize)
        };
        let mode = match settings.get("performance_mode") {
            None => "balanced",
            Some(value) => value.as_str().context("성능 모드가 올바르지 않습니다")?,
        };
        let (threads, batch_size, idle_seconds) = match mode {
            "power_saver" => (1, 2, 300),
            "low_memory" => (2, 1, 60),
            "balanced" => (3, 4, 600),
            "high_performance" => (6, 8, 1200),
            "custom" => (
                number("inference_threads", 3, 16)?,
                number("embedding_batch_size", 4, 8)?,
                600,
            ),
            _ => anyhow::bail!("지원하지 않는 성능 모드입니다"),
        };
        Ok(Self {
            threads,
            prepack: mode != "low_memory",
            batch_size,
            idle_seconds,
        })
    }
}

pub struct Vectors {
    performance: Performance,
    // 반복 질의의 벡터만 메모리에 보관한다. 결과 목록은 매번 현재 DB에서 조회한다.
    query_cache: std::collections::VecDeque<([u8; 32], Vec<u8>)>,
    // Chat embeddings are never written to the document index or used by search.
    request_cache: std::collections::VecDeque<([u8; 32], Vec<f32>)>,
    dir: PathBuf,
    library: PathBuf,
    conn: Connection,
    model: Option<Model>,
    error: Option<String>,
    last_use: std::time::Instant,
}
// Chunk IDs encode the passage text and its position. Titles affect embeddings
// independently, and document revisions distinguish otherwise identical snapshots.
const CURRENT_CHUNK_JOIN: &str = "
    FROM content_index.chunks c
    LEFT JOIN vectors v ON v.project=c.project_id AND v.id=c.chunk_id
        AND json_extract(v.payload,'$.title') = json_extract(c.payload,'$.title')
        AND json_extract(v.payload,'$.revision') IS json_extract(c.payload,'$.revision')
    WHERE c.project_id=?1 AND (NOT ?2 OR c.source_scope='document')";

impl Vectors {
    pub fn attach_content_index(&self, path: &Path) -> Result<()> {
        self.conn.execute(
            "ATTACH DATABASE ?1 AS content_index",
            [path.to_str().context("색인 데이터베이스 경로 오류")?],
        )?;
        Ok(())
    }

    fn query_coverage(&self, args: &Value) -> Result<Value> {
        let project = args["project_id"].as_str().context("프로젝트 누락")?;
        let (total, indexed): (i64, i64) = self.conn.query_row(
            &format!("SELECT count(c.chunk_id),count(v.id) {CURRENT_CHUNK_JOIN}"),
            params![project, args["documents_only"] == true],
            |row| Ok((row.get(0)?, row.get(1)?)),
        )?;
        Ok(json!({"total_chunks":total,"indexed_chunks":indexed,"unindexed_chunks":total-indexed}))
    }

    pub fn open(root: &Path, library: PathBuf) -> Result<Self> {
        // sqlite-vec가 문서화한 정적 엔트리 포인트를 SQLite의 확장 초기화 시그니처로 연결한다.
        unsafe {
            let init = std::mem::transmute::<
                *const (),
                unsafe extern "C" fn(
                    *mut rusqlite::ffi::sqlite3,
                    *mut *mut std::ffi::c_char,
                    *const rusqlite::ffi::sqlite3_api_routines,
                ) -> std::ffi::c_int,
            >(sqlite_vec::sqlite3_vec_init as *const ());
            ensure!(
                rusqlite::ffi::sqlite3_auto_extension(Some(init)) == 0,
                "sqlite-vec 초기화 실패"
            );
        }
        let conn = Connection::open(root.join("vectors.db"))?;
        conn.busy_timeout(Duration::from_secs(5))?;
        conn.execute_batch("CREATE TABLE IF NOT EXISTS vectors(project TEXT NOT NULL, id TEXT NOT NULL, hash TEXT NOT NULL, payload TEXT NOT NULL, embedding BLOB NOT NULL, PRIMARY KEY(project,id));
        CREATE TEMP TABLE live(id TEXT PRIMARY KEY);")?;
        Ok(Self {
            performance: Performance::from_settings(&json!({}))?,
            query_cache: Default::default(),
            request_cache: Default::default(),
            dir: root.join("models/bge-m3"),
            library,
            conn,
            model: None,
            error: None,
            last_use: std::time::Instant::now(),
        })
    }
    fn installed(&self) -> bool {
        self.library.is_file()
            && FILES.iter().all(|(name, size, _)| {
                self.dir
                    .join(name)
                    .metadata()
                    .is_ok_and(|m| m.len() == *size)
            })
    }
    pub fn unload(&mut self) {
        self.model = None;
        self.query_cache.clear();
        self.request_cache.clear();
    }
    fn model(&mut self) -> Result<&mut Model> {
        self.last_use = std::time::Instant::now();
        if self.model.is_none() {
            self.model = Some(Model::open(&self.dir, &self.library, self.performance)?);
        }
        self.model.as_mut().context("모델 로딩 실패")
    }
    pub fn invoke(&mut self, op: &str, args: Value) -> Result<Value> {
        if op == "configure" {
            let performance = Performance::from_settings(&args)?;
            if self.performance.threads != performance.threads
                || self.performance.prepack != performance.prepack
            {
                self.unload();
            }
            self.performance = performance;
            return Ok(Value::Null);
        }
        if op == "idle" {
            let remaining = Duration::from_secs(self.performance.idle_seconds)
                .saturating_sub(self.last_use.elapsed());
            if remaining.is_zero() {
                self.unload();
            }
            // 다음 확인은 해제 시점까지 기다린다. 설정 변경과 새 세션은 1분 안에 확인한다.
            let delay = if self.model.is_some() {
                remaining.as_millis().clamp(1, 60_000) as u64
            } else {
                60_000
            };
            return Ok(json!(delay));
        }
        if op == "reset" {
            self.query_cache.clear();
            self.request_cache.clear();
            self.conn.execute("DELETE FROM vectors", [])?;
            return Ok(Value::Null);
        }
        if matches!(
            op,
            "vector_projection" | "vector_neighbors" | "vector_suggestions"
        ) {
            return projection::inspect(&self.conn, op, args);
        }
        if op == "request_vectors" {
            if !self.installed() || self.error.is_some() {
                return Ok(json!([]));
            }
            return self.request_vectors(args);
        }
        if op == "clear_project" {
            self.request_cache.clear();
            self.conn.execute(
                "DELETE FROM vectors WHERE project=?1",
                [args["project_id"].as_str().context("프로젝트 누락")?],
            )?;
            return Ok(Value::Null);
        }
        if op == "query_coverage" {
            return self.query_coverage(&args);
        }
        if op == "get_embedding_status" {
            let ready = self.installed() && self.error.is_none();
            let message = self.error.as_deref().unwrap_or(if ready {
                "BGE-M3 · CPU · 1024차원"
            } else if !self.library.is_file() {
                "ONNX Runtime이 없습니다. 키워드 검색을 사용합니다."
            } else {
                "모델 미설치 · 키워드 검색 사용 중"
            });
            let indexed = args["project_id"]
                .as_str()
                .map(|project| {
                    self.conn.query_row(
                        "SELECT count(*) FROM vectors WHERE project=?1",
                        [project],
                        |row| row.get::<_, i64>(0),
                    )
                })
                .transpose()?;
            return Ok(
                json!({"ready":ready,"installed":self.installed(),"indexed_chunks":indexed,"message":message,"model_dir":self.dir,"loaded":self.model.is_some(),"inference_threads":self.performance.threads,"embedding_batch_size":self.performance.batch_size}),
            );
        }
        if op == "reload" {
            self.unload();
            self.error = None;
        }
        if !self.installed() {
            return Ok(json!([]));
        }
        let result = self.execute(op, args);
        self.error = result.as_ref().err().map(|e| format!("{e:#}"));
        result
    }
    fn request_vectors(&mut self, args: Value) -> Result<Value> {
        let texts: Vec<String> = serde_json::from_value(args)?;
        ensure!(texts.len() <= 8, "요청 배치가 너무 큽니다");
        self.last_use = std::time::Instant::now();
        let mut result = vec![Vec::new(); texts.len()];
        let mut missing = Vec::new();
        for (i, text) in texts.iter().enumerate() {
            let key: [u8; 32] = Sha256::digest(text.as_bytes()).into();
            if let Some(index) = self.request_cache.iter().position(|(hash, _)| *hash == key) {
                let cached = self.request_cache.remove(index).unwrap();
                result[i] = cached.1.clone();
                self.request_cache.push_front(cached);
            } else {
                missing.push((i, key, text.as_str()));
            }
        }
        for batch in missing.chunks(self.performance.batch_size) {
            let inputs = batch.iter().map(|item| item.2).collect::<Vec<_>>();
            let vectors = self.model()?.encode(&inputs)?;
            for (&(i, key, _), bytes) in batch.iter().zip(vectors) {
                result[i] = bytes
                    .as_chunks::<4>()
                    .0
                    .iter()
                    .map(|x| f32::from_le_bytes(*x))
                    .collect();
                self.request_cache.push_front((key, result[i].clone()));
            }
            self.request_cache.truncate(512);
        }
        Ok(serde_json::to_value(result)?)
    }

    fn execute(&mut self, op: &str, args: Value) -> Result<Value> {
        if op == "reload" {
            self.model()?;
            return Ok(json!(true));
        }
        let project = args["project_id"].as_str().context("프로젝트 누락")?;
        if op == "sync" {
            let items = args["items"].as_array().context("색인 누락")?;
            let mut changed = Vec::new();
            let tx = self.conn.transaction()?;
            if args["first"] != false {
                tx.execute("DELETE FROM live", [])?;
            }
            for item in items {
                let id = item["id"].as_str().context("청크 ID 누락")?;
                let text = format!(
                    "{}\n{}",
                    item["title"].as_str().unwrap_or_default(),
                    item["body"].as_str().unwrap_or_default()
                );
                let hash = format!("{:x}", Sha256::digest(text.as_bytes()));
                tx.execute("INSERT OR IGNORE INTO live VALUES(?)", [id])?;
                if tx.execute(
                    "UPDATE vectors SET payload=? WHERE project=? AND id=? AND hash=?",
                    params![item.to_string(), project, id, hash],
                )? == 0
                {
                    tx.execute(
                        "DELETE FROM vectors WHERE project=? AND id=?",
                        params![project, id],
                    )?;
                    changed.push((id, text, hash, item));
                }
            }
            if args["last"] != false {
                tx.execute(
                    "DELETE FROM vectors WHERE project=? AND id NOT IN(SELECT id FROM live)",
                    [project],
                )?;
            }
            tx.commit()?;
            for batch in changed.chunks(self.performance.batch_size) {
                let inputs = batch.iter().map(|x| x.1.as_str()).collect::<Vec<_>>();
                let values = self.model()?.encode(&inputs)?;
                let tx = self.conn.transaction()?;
                for ((id, _, hash, item), vec) in batch.iter().zip(values) {
                    tx.execute(
                        "INSERT OR REPLACE INTO vectors VALUES (?,?,?,?,?)",
                        params![project, id, hash, item.to_string(), vec],
                    )?;
                }
                tx.commit()?;
            }
            return Ok(json!({"changed":changed.len()}));
        }
        let diagnostics = op == "query_diagnostics";
        let coverage = if diagnostics {
            let coverage = self.query_coverage(&args)?;
            if coverage["indexed_chunks"] == 0 {
                return Ok(json!({"hits":[],"scanned_chunks":0,"coverage":coverage}));
            }
            coverage
        } else {
            Value::Null
        };
        let query = args["query"].as_str().context("검색어 누락")?;
        let embed_started = std::time::Instant::now();
        let key: [u8; 32] = Sha256::digest(query.as_bytes()).into();
        self.last_use = std::time::Instant::now();
        let q = if let Some(i) = self.query_cache.iter().position(|(hash, _)| *hash == key) {
            self.query_cache.remove(i).context("벡터 캐시 오류")?.1
        } else {
            self.model()?.encode(&[query])?.remove(0)
        };
        self.query_cache.push_front((key, q.clone()));
        self.query_cache.truncate(64);
        let embed_ms = embed_started.elapsed().as_secs_f64() * 1000.0;
        let vector_started = std::time::Instant::now();
        let limit = args["limit"].as_u64().unwrap_or(20).clamp(1, 100) as i64;
        let documents_only = args["documents_only"] == true;
        let sql = if diagnostics {
            format!(
                "SELECT v.payload,1-vec_distance_cosine(v.embedding,?3) AS score
                {CURRENT_CHUNK_JOIN} AND v.id IS NOT NULL ORDER BY score DESC,c.chunk_id LIMIT ?4"
            )
        } else {
            "SELECT payload,1-vec_distance_cosine(embedding,?3) AS score FROM vectors
             WHERE project=?1 AND (NOT ?2 OR json_extract(payload,'$.document_id') IS NOT NULL)
             ORDER BY score DESC,id LIMIT ?4"
                .into()
        };
        let mut sql = self.conn.prepare(&sql)?;
        let mut rows = sql.query(params![project, documents_only, q, limit])?;
        let mut results = Vec::new();
        while let Some(row) = rows.next()? {
            let mut item: Value = serde_json::from_str(&row.get::<_, String>(0)?)?;
            item["score"] = json!(row.get::<_, f64>(1)?);
            results.push(item);
        }
        if diagnostics {
            return Ok(
                json!({"hits":results,"embed_ms":embed_ms,"scanned_chunks":coverage["indexed_chunks"],
                "coverage":coverage,"vector_ms":vector_started.elapsed().as_secs_f64()*1000.0}),
            );
        }
        Ok(Value::Array(results))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn only_low_memory_disables_prepacking() -> Result<()> {
        for mode in [
            "balanced",
            "power_saver",
            "high_performance",
            "custom",
            "low_memory",
        ] {
            let settings = json!({"performance_mode":mode,"inference_threads":2});
            assert_eq!(
                Performance::from_settings(&settings)?.prepack,
                mode != "low_memory"
            );
        }
        Ok(())
    }

    #[test]
    fn coverage_excludes_missing_and_stale_vectors() -> Result<()> {
        let root = tempfile::tempdir()?;
        let index = root.path().join("test-index.sqlite3");
        let db = Connection::open(&index)?;
        db.execute_batch("CREATE TABLE chunks(project_id,chunk_id,source_scope,payload)")?;
        let mut vectors = Vectors::open(root.path(), root.path().join("unused"))?;
        vectors.attach_content_index(&index)?;
        for (id, scope, revision, indexed) in [
            ("current", "document", Some(2), Some(2)),
            ("old-revision", "document", Some(2), Some(1)),
            ("missing", "document", Some(1), None),
            ("file", "file", None, None),
        ] {
            db.execute(
                "INSERT INTO chunks VALUES('one',?1,?2,?3)",
                params![
                    id,
                    scope,
                    json!({"title":id,"revision":revision}).to_string()
                ],
            )?;
            if let Some(revision) = indexed {
                vectors.conn.execute(
                    "INSERT INTO vectors VALUES('one',?1,'',?2,x'0000803F')",
                    params![id, json!({"title":id,"revision":revision}).to_string()],
                )?;
            }
        }
        vectors.conn.execute(
            "INSERT INTO vectors VALUES('one','deleted','', '{}',x'0000803F')",
            [],
        )?;
        assert_eq!(
            vectors.invoke("query_coverage", json!({"project_id":"one"}))?,
            json!({"total_chunks":4,"indexed_chunks":1,"unindexed_chunks":3})
        );
        assert_eq!(
            vectors.invoke(
                "query_coverage",
                json!({"project_id":"one","documents_only":true})
            )?,
            json!({"total_chunks":3,"indexed_chunks":1,"unindexed_chunks":2})
        );
        let key: [u8; 32] = Sha256::digest(b"sample").into();
        vectors
            .query_cache
            .push_front((key, 1f32.to_le_bytes().to_vec()));
        let report = vectors.execute(
            "query_diagnostics",
            json!({"project_id":"one","query":"sample"}),
        )?;
        assert_eq!(report["scanned_chunks"], 1);
        let hits = report["hits"].as_array().unwrap();
        assert_eq!(hits.len(), 1);
        assert_eq!(hits[0]["title"], "current");
        Ok(())
    }

    #[test]
    fn missing_model_and_corruption() {
        let root = tempfile::tempdir().unwrap();
        let mut v = Vectors::open(root.path(), root.path().join("missing")).unwrap();
        assert_eq!(
            v.invoke("get_embedding_status", json!({})).unwrap()["ready"],
            false
        );
        assert_eq!(v.invoke("query", json!({})).unwrap(), json!([]));
        let bad = root.path().join("bad");
        fs::write(&bad, b"abc").unwrap();
        assert!(verify(&bad, FILES[0].2).is_err());
    }

    #[test]
    #[ignore = "실제 BGE-M3 가중치와 네이티브 런타임 필요"]
    fn real_model() -> Result<()> {
        let root = tempfile::tempdir()?;
        let mut v = Vectors::open(root.path(), std::env::var("KL_TEST_ORT")?.into())?;
        v.dir = std::env::var("KL_TEST_MODEL")?.into();
        ensure!(v.installed(), "실제 모델 파일이 필요합니다");
        let items = json!({"project_id":"one","items":[{"id":"a","title":"계정 보안","body":"사용자 로그인 및 비밀번호 초기화 방법"},{"id":"b","title":"여행","body":"바다에서 수영하고 바닷가에서 여름 휴가를 보냈습니다."}]});
        assert_eq!(v.invoke("sync", items.clone())?["changed"], 2);
        assert_eq!(v.invoke("sync", items)?["changed"], 0);
        let hits = v.invoke(
            "query",
            json!({"project_id":"one","query":"How to reset my password?"}),
        )?;
        println!("{hits}");
        assert_eq!(hits[0]["id"], "a");
        let repeated = json!({"project_id":"two","query":"How to reset my password?"});
        assert_eq!(v.invoke("query", repeated.clone())?, json!([]));
        assert_eq!(v.query_cache.len(), 1);
        v.invoke("configure", json!({"performance_mode":"low_memory"}))?;
        assert!(v.model.is_none() && v.query_cache.is_empty());
        let mut reloaded = repeated;
        reloaded["project_id"] = json!("one");
        assert_eq!(v.invoke("query", reloaded)?[0]["id"], "a");
        assert_eq!(
            v.invoke("query", json!({"project_id":"two","query":"로그인"}))?,
            json!([])
        );
        v.last_use = std::time::Instant::now() - Duration::from_secs(50);
        let delay = v.invoke("idle", json!({}))?.as_u64().unwrap();
        assert!((1..=10_000).contains(&delay));
        assert!(v.model.is_some());
        v.last_use -= Duration::from_secs(11);
        v.invoke("idle", json!({}))?;
        assert!(v.model.is_none() && v.query_cache.is_empty());
        v.invoke("sync", json!({"project_id":"one","items":[]}))?;
        assert_eq!(
            v.invoke("query", json!({"project_id":"one","query":"로그인"}))?,
            json!([])
        );
        Ok(())
    }
}

#[cfg(test)]
#[test]
#[ignore = "참조 모델 FP32 결과와 ONNX 파일이 필요합니다"]
fn pytorch_parity() -> Result<()> {
    check_parity("balanced")
}

#[cfg(test)]
#[test]
#[ignore = "참조 모델 FP32 결과와 ONNX 파일이 필요합니다"]
fn low_memory_pytorch_parity() -> Result<()> {
    check_parity("low_memory")
}

#[cfg(test)]
fn check_parity(mode: &str) -> Result<()> {
    let mut model = Model::open(
        Path::new(&std::env::var("KL_TEST_MODEL")?),
        Path::new(&std::env::var("KL_TEST_ORT")?),
        Performance::from_settings(&json!({"performance_mode":mode}))?,
    )?;
    let reference: Value = serde_json::from_slice(&fs::read(std::env::var("KL_TEST_REFERENCE")?)?)?;
    let texts: Vec<String> = serde_json::from_value(reference["texts"].clone())?;
    let expected: Vec<Vec<f32>> = serde_json::from_value(reference["vectors"].clone())?;
    let inputs = texts.iter().map(String::as_str).collect::<Vec<_>>();
    let mut got = Vec::new();
    for batch in inputs.chunks(if mode == "low_memory" {
        1
    } else {
        inputs.len()
    }) {
        got.extend(model.encode(batch)?);
    }
    ensure!(
        got.len() == expected.len() && got.len() >= 6,
        "참조 배치 크기 오류"
    );
    for (index, (bytes, reference)) in got.iter().zip(expected).enumerate() {
        ensure!(
            reference.len() == 1024 && bytes.len() == 4096,
            "벡터 차원이 다릅니다"
        );
        let actual = bytes
            .as_chunks::<4>()
            .0
            .iter()
            .map(|b| f32::from_le_bytes([b[0], b[1], b[2], b[3]]));
        let similarity = actual.zip(reference).map(|(a, b)| a * b).sum::<f32>();
        println!("FP32 {} = {:.8}", index + 1, similarity);
        ensure!(similarity >= 0.999, "참조 임베딩과의 오차가 큽니다");
    }
    Ok(())
}
