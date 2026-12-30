use super::*;
use std::io::Write;

const START: &str = "<!-- knowledge-local:begin -->";
const END: &str = "<!-- knowledge-local:end -->";

fn merge(prior: &str, body: &str) -> Result<String> {
    ensure!(
        !body.contains(START) && !body.contains(END),
        "관리 영역 표시가 본문에 들어 있습니다"
    );
    let block = format!("{START}\n{body}\n{END}");
    let starts = prior.matches(START).count();
    let ends = prior.matches(END).count();
    if starts == 0 && ends == 0 {
        return Ok(format!(
            "{prior}{}{block}\n",
            if prior.is_empty() { "" } else { "\n\n" }
        ));
    }
    ensure!(
        starts == 1 && ends == 1,
        "기존 관리 영역이 중복되었거나 불완전합니다"
    );
    let (head, rest) = prior.split_once(START).context("시작 표시 누락")?;
    let (_, tail) = rest.split_once(END).context("종료 표시 누락")?;
    Ok(format!("{head}{block}{tail}"))
}
impl Host {
    pub(super) async fn guides(&self, args: Value) -> Result<Value> {
        let p = self.0.store.call("get_project", args.clone()).await?;
        let dir = PathBuf::from(p["path"].as_str().context("프로젝트 경로 누락")?);
        ensure!(dir.canonicalize()? == dir, "경로 변경을 확인해주세요");
        let mut body = String::from("## 프로젝트 규칙\n");
        let rows = self
            .0
            .store
            .call(
                "list_entries",
                json!({"project_id":p["id"],"kind":"rule","status":"active","limit":1000}),
            )
            .await?;
        for rule in rows.as_array().context("규칙을 불러오지 못했습니다")? {
            body.push_str(&format!(
                "\n### {}\n{}\n",
                rule["title"].as_str().unwrap_or_default(),
                rule["body"].as_str().unwrap_or_default()
            ));
        }
        let files = ["AGENTS.md", "CLAUDE.md"];
        let mut pending = Vec::new();
        for name in files {
            let path = dir.join(name);
            let original = match path.symlink_metadata() {
                Ok(meta) => {
                    ensure!(
                        meta.is_file() && meta.len() <= 2_000_000,
                        "기존 가이드 형식을 확인해주세요"
                    );
                    Some(fs::read_to_string(&path)?)
                }
                Err(e) if e.kind() == std::io::ErrorKind::NotFound => None,
                Err(e) => return Err(e.into()),
            };
            let text = merge(original.as_deref().unwrap_or_default(), &body)?;
            if original.as_deref() == Some(text.as_str()) {
                continue;
            }
            let mut tmp = tempfile::NamedTempFile::new_in(&dir)?;
            tmp.write_all(text.as_bytes())?;
            tmp.as_file().sync_all()?;
            pending.push((tmp, path, original));
        }
        for (tmp, path, original) in pending {
            if let Some(before) = original {
                ensure!(
                    !path.is_symlink() && fs::read_to_string(&path)? == before,
                    "저장 도중 외부에서 가이드가 변경됐습니다"
                );
                fs::set_permissions(tmp.path(), path.metadata()?.permissions())?;
                tmp.persist(path)?;
            } else {
                tmp.persist_noclobber(path)?;
            }
        }
        Ok(json!({"files":files}))
    }
}

#[test]
fn preserve_edits() {
    let before = "사용자 규칙\n";
    let first = merge(before, "기본 규칙").unwrap() + "사용자 메모";
    let second = merge(&first, "새 규칙").unwrap();
    assert!(
        second.starts_with(before)
            && second.ends_with("사용자 메모")
            && !second.contains("기본 규칙")
    );
    assert_eq!(merge(&second, "새 규칙").unwrap(), second);
    assert!(merge(START, "본문").is_err());
}
