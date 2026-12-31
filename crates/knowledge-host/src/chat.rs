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

// File names are labels only. No archive member is ever written to a local path.
fn payload(title: &str, bytes: Vec<u8>) -> Value {
    if image_type(&bytes).is_some() {
        return json!({"title":title,"text":"[Image]","file":true,"image_base64":STANDARD.encode(bytes)});
    }
    // A failed document extraction must not discard the file or its siblings.
    if let Ok(text) = knowledge_engine::attachment_text(title, &bytes) {
        return json!({"title":title,"text":text,"file":true});
    }
    if let Ok(text) = std::str::from_utf8(&bytes)
        && !text.contains('\0')
    {
        return json!({"title":title,"text":text,"file":true});
    }
    json!({"title":title,"file":true,"text":format!("[Binary, {} bytes]",bytes.len()),
        "binary_base64":STANDARD.encode(bytes)})
}

fn is_bundle(title: &str, bytes: &[u8]) -> bool {
    Path::new(title).extension().is_some_and(|ext| {
        ext.eq_ignore_ascii_case("zip")
            || (ext.eq_ignore_ascii_case("skill")
                && (bytes.starts_with(b"PK\x03\x04") || bytes.starts_with(b"PK\x05\x06")))
    })
}

fn read_member(entry: impl Read, size: u64, available: &mut u64) -> Result<Vec<u8>> {
    ensure!(size <= *available, "압축을 풀 메모리가 부족합니다.");
    let mut bytes = Vec::new();
    bytes.try_reserve_exact(usize::try_from(size.saturating_add(1))?)?;
    entry.take(size.saturating_add(1)).read_to_end(&mut bytes)?;
    ensure!(
        bytes.len() as u64 == size,
        "ZIP에 기록된 크기와 파일이 일치하지 않습니다."
    );
    *available -= size;
    Ok(bytes)
}

fn bundle_files(name: &str, bytes: Vec<u8>) -> Result<Vec<Value>> {
    // Share the available RAM across nested archives. Never trust a ZIP size for an
    // unbounded read, or re-expand overlapping compressed blocks.
    let mut system = sysinfo::System::new();
    system.refresh_memory();
    let mut available = system.available_memory();
    let mut pending = vec![(name.to_owned(), bytes)];
    let mut files = Vec::new();
    while let Some((title, bytes)) = pending.pop() {
        let mut zip = match zip::ZipArchive::new(Cursor::new(bytes)) {
            Ok(zip) => zip,
            Err(e) => {
                files.push(json!({"error":format!("{title} · {e}")}));
                continue;
            }
        };
        match zip.has_overlapping_files() {
            Ok(false) => {}
            other => {
                let message = other
                    .err()
                    .map(|e| e.to_string())
                    .unwrap_or_else(|| "ZIP 항목 데이터가 서로 겹칩니다.".into());
                files.push(json!({"error":format!("{title} · {message}")}));
                continue;
            }
        }
        let before = files.len() + pending.len();
        for i in 0..zip.len() {
            let info = zip.by_index_data(i)?;
            if info.is_dir() {
                continue;
            }
            let Some(path) = info.enclosed_name().filter(|_| info.is_file()) else {
                files.push(json!({"error":format!("{title} · 안전하지 않은 경로나 링크를 제외했습니다. (#{})", i+1)}));
                continue;
            };
            // Archive member labels are persisted in chat history across platforms.
            let label = format!("{title} · {}", path.to_string_lossy().replace('\\', "/"));
            let size = info.size();
            let result = zip
                .by_index(i)
                .map_err(anyhow::Error::from)
                .and_then(|entry| read_member(entry, size, &mut available));
            match result {
                Ok(body) if is_bundle(&label, &body) => pending.push((label, body)),
                Ok(body) => files.push(payload(&label, body)),
                Err(e) => files.push(json!({"error":format!("{label} · {e}")})),
            }
        }
        if before == files.len() + pending.len() {
            files.push(json!({"error":format!("{title} · 비어 있는 압축 파일입니다.")}));
        }
    }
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
    attachment_bytes(name, fs::read(path)?)
}

// The webview supplies the clipboard bytes, never a path to open.
pub fn pasted_attachments(name: &str, data_base64: &str) -> Result<Vec<Value>> {
    ensure!(
        !name.trim().is_empty() && !name.contains(['/', '\\', '\0']) && !matches!(name, "." | ".."),
        "파일 이름을 확인하세요."
    );
    attachment_bytes(name, STANDARD.decode(data_base64)?)
}

fn attachment_bytes(name: &str, bytes: Vec<u8>) -> Result<Vec<Value>> {
    if is_bundle(name, &bytes) {
        return bundle_files(name, bytes)
            .with_context(|| format!("{name} 압축 파일을 읽을 수 없습니다."));
    }
    Ok(vec![payload(name, bytes)])
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn paste_uses_the_supplied_bytes_and_rejects_paths() -> Result<()> {
        let png = STANDARD.encode(b"\x89PNG\r\n\x1a\n");
        assert_eq!(
            pasted_attachments("image.png", &png)?[0]["image_base64"],
            png
        );
        assert_eq!(
            pasted_attachments("한글 파일.txt", &STANDARD.encode("내용"))?[0]["text"],
            "내용"
        );
        assert_eq!(
            pasted_attachments("sample.bin", "AP8=")?[0]["binary_base64"],
            "AP8="
        );
        for name in ["", "../private", r"C:\private.txt", "/tmp/file"] {
            assert!(pasted_attachments(name, &png).is_err());
        }
        assert!(pasted_attachments("file.txt", "invalid!").is_err());
        Ok(())
    }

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
