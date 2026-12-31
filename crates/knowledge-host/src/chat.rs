//! Desktop-only chat inputs. Neither the picker nor project context is an MCP tool.
use super::*;
use base64::{Engine as _, engine::general_purpose::STANDARD};
use std::io::{Cursor, Read};

impl Host {
    /// Provider input can choose a skill or a query, never a project, write operation or file.
    pub async fn chat_tool(&self, project: &str, name: &str, input: &Value) -> Result<Value> {
        let mut args = json!({"project_id":project});
        match name {
            "list_rules" | "list_skills" => {
                args["status"] = json!("active");
                args["limit"] = json!(1000);
            }
            "get_skill" => {
                args["id"] = json!(
                    input["id"]
                        .as_str()
                        .filter(|id| !id.is_empty() && id.len() <= 128)
                        .context("스킬 누락")?
                );
            }
            "search_knowledge" => {
                args["query"] = json!(
                    input["query"]
                        .as_str()
                        .filter(|q| !q.trim().is_empty() && q.len() <= 512)
                        .context("검색어 오류")?
                );
                args["limit"] = json!(4);
                args["status"] = json!("active");
            }
            _ => bail!("채팅에 허용되지 않은 도구"),
        }
        let result = self.tool(name, args).await?;
        let items = if name == "get_skill" {
            json!([result])
        } else {
            result
        };
        let safe = self
            .0
            .store
            .call(
                "ai_tool_output",
                json!({"project_id":project,"tool":name,"items":items}),
            )
            .await?;
        ensure!(
            name != "get_skill" || safe[0].is_object(),
            "활성 스킬을 찾을 수 없습니다"
        );
        Ok(safe)
    }

    pub async fn chat_context(&self, project: &str, question: &str) -> Result<Value> {
        let input = json!({"project_id":project});
        self.0.store.call("get_project", input.clone()).await?;
        let mut outline = self.0.engine.call("chat_outline", input.clone()).await?;
        if outline.as_array().is_some_and(Vec::is_empty) {
            let status = self
                .0
                .engine
                .call("get_index_status", input.clone())
                .await?;
            if status["updated_at"].is_null() {
                // A project registered moments ago may still be waiting on the file watcher.
                let _ = self.index(&input["project_id"]).await;
                outline = self.0.engine.call("chat_outline", input.clone()).await?;
            }
        }
        let matches=self.0.engine.call("search_code",json!({"project_id":project,"query":question.chars().take(512).collect::<String>(),"limit":4})).await.unwrap_or(json!([]));
        self.0.store.call("ai_context",json!({"project_id":project,"question":question,"outline":outline,"matches":matches})).await
    }
}

fn image_type(data: &[u8]) -> Option<&'static str> {
    if data.starts_with(b"\x89PNG\r\n\x1a\n") {
        Some("png")
    } else if data.starts_with(b"\xff\xd8\xff") {
        Some("jpg")
    } else if data.starts_with(b"RIFF") && data.get(8..12) == Some(b"WEBP") {
        Some("webp")
    } else {
        None
    }
}

pub fn decode_image(raw: &str) -> Result<(&'static str, Vec<u8>)> {
    let bytes = STANDARD.decode(raw)?;
    Ok((image_type(&bytes).context("aiInvalid")?, bytes))
}

// Skill bundles are ZIPs. Read definitions in memory, never extract or execute package files.
fn skill_files(bytes: &[u8], name: &str) -> Result<Vec<Value>> {
    let mut zip =
        zip::ZipArchive::new(Cursor::new(bytes)).context("스킬 패키지를 열 수 없습니다.")?;
    let mut files = Vec::new();
    let mut remaining = archive::LIMIT;
    for i in 0..zip.len() {
        let entry = zip.by_index(i)?;
        let Some(path) = entry.enclosed_name() else {
            continue;
        };
        if !entry.is_file()
            || entry.is_symlink()
            || path.starts_with("__MACOSX")
            || !path
                .file_name()
                .is_some_and(|n| n.eq_ignore_ascii_case("SKILL.md"))
        {
            continue;
        }
        let package = path
            .parent()
            .and_then(Path::file_name)
            .or_else(|| Path::new(name).file_stem())
            .and_then(|s| s.to_str())
            .unwrap_or(name);
        let mut body = Vec::new();
        entry.take(remaining + 1).read_to_end(&mut body)?;
        remaining = remaining
            .checked_sub(body.len() as u64)
            .context("스킬 패키지의 압축 해제 용량이 너무 큽니다.")?;
        let text = knowledge_engine::attachment_text("SKILL.md", &body)?;
        files.push(json!({"title":format!("{name} · {package}/SKILL.md"),"text":text,"file":true}));
    }
    ensure!(
        !files.is_empty(),
        "스킬 패키지 안에서 SKILL.md를 찾지 못했습니다."
    );
    Ok(files)
}

pub fn attachments(path: &Path) -> Result<Vec<Value>> {
    ensure!(
        path.is_absolute() && path.symlink_metadata()?.is_file(),
        "일반 파일을 선택하세요."
    );
    let name = path
        .file_name()
        .and_then(|s| s.to_str())
        .context("파일 이름을 읽을 수 없습니다.")?;
    let bytes = fs::read(path)?;
    if bytes.starts_with(b"PK\x03\x04")
        && path
            .extension()
            .is_some_and(|ext| ext.eq_ignore_ascii_case("skill") || ext.eq_ignore_ascii_case("zip"))
    {
        return skill_files(&bytes, name);
    }
    if image_type(&bytes).is_some() {
        return Ok(vec![
            json!({"title":name,"text":"[Image]","file":true,"image_base64":STANDARD.encode(bytes)}),
        ]);
    }
    let text = knowledge_engine::attachment_text(name, &bytes)
        .with_context(|| format!("{name} 파일에서 텍스트를 읽을 수 없습니다."))?;
    Ok(vec![json!({"title":name,"text":text,"file":true})])
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn files_keep_all_text_and_never_include_parent_paths() -> Result<()> {
        let dir = tempfile::tempdir()?;
        let path = dir.path().join("text.md");
        fs::write(&path, "파일".repeat(10000))?;
        let text = attachments(&path)?.remove(0);
        assert_eq!(text["title"], "text.md");
        assert_eq!(text["text"], "파일".repeat(10000));
        let png = b"\x89PNG\r\n\x1a\n";
        fs::write(&path, png)?;
        let image = attachments(&path)?.remove(0);
        assert_eq!(
            decode_image(image["image_base64"].as_str().unwrap())?.1,
            png
        );
        assert!(decode_image("YWJj").is_err());
        Ok(())
    }
}
