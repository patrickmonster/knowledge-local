//! Desktop-only chat inputs. Neither the picker nor project context is an MCP tool.
use super::*;
use base64::{Engine as _, engine::general_purpose::STANDARD};
use std::io::Read;

const MAX_IMAGE: u64 = 8 * 1024 * 1024;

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
    ensure!(raw.len() as u64 <= MAX_IMAGE.div_ceil(3) * 4, "aiInvalid");
    let bytes = STANDARD.decode(raw)?;
    ensure!(bytes.len() as u64 <= MAX_IMAGE, "aiInvalid");
    Ok((image_type(&bytes).context("aiInvalid")?, bytes))
}

pub fn attachment(path: &Path, allow_image: bool) -> Result<Value> {
    ensure!(
        path.is_absolute() && path.symlink_metadata()?.is_file(),
        "일반 파일을 선택하세요."
    );
    let file = fs::File::open(path)?;
    let mut bytes = Vec::new();
    file.take(MAX_IMAGE + 1).read_to_end(&mut bytes)?;
    ensure!(
        bytes.len() as u64 <= MAX_IMAGE,
        "8 MiB 이하의 파일을 선택하세요."
    );
    let name = path
        .file_name()
        .and_then(|s| s.to_str())
        .context("파일 이름을 읽을 수 없습니다.")?;
    let title: String = name.chars().take(200).collect();
    if image_type(&bytes).is_some() {
        ensure!(allow_image, "이미지 첨부는 Codex에서 지원합니다.");
        return Ok(
            json!({"title":title,"text":"[Image]","file":true,"image_base64":STANDARD.encode(bytes)}),
        );
    }
    let text = knowledge_engine::attachment_text(name, &bytes)
        .context("텍스트, PDF, DOCX, XLSX 또는 지원되는 이미지 파일을 선택하세요.")?;
    let end = text.floor_char_boundary(32_000.min(text.len()));
    Ok(json!({"title":title,"text":&text[..end],"truncated":end<text.len(),"file":true}))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn files_are_bounded_and_never_include_parent_paths() -> Result<()> {
        let dir = tempfile::tempdir()?;
        let path = dir.path().join("text.md");
        fs::write(&path, "파일".repeat(10000))?;
        let text = attachment(&path, false)?;
        assert_eq!(text["title"], "text.md");
        assert_eq!(text["truncated"], true);
        assert!(text["text"].as_str().unwrap().len() <= 32000);
        let png = b"\x89PNG\r\n\x1a\n";
        fs::write(&path, png)?;
        assert!(attachment(&path, false).is_err());
        let image = attachment(&path, true)?;
        assert_eq!(
            decode_image(image["image_base64"].as_str().unwrap())?.1,
            png
        );
        assert!(decode_image("YWJj").is_err());
        Ok(())
    }
}
