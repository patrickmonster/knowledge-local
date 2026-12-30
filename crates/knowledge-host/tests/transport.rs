use anyhow::{Context, Result};
use knowledge_host::Host;
use serde_json::{Value, json};
use std::{path::PathBuf, time::Duration};
use tokio::io::{AsyncBufReadExt, AsyncReadExt, AsyncWriteExt, BufReader};

fn init() -> Value {
    json!({"jsonrpc":"2.0","id":1,"method":"initialize","params":{"protocolVersion":"2025-03-26","capabilities":{},"clientInfo":{"name":"verification","version":"1"}}})
}
async fn http(message: &Value, auth: &str, origin: &str) -> Result<String> {
    let mut stream = tokio::net::TcpStream::connect("127.0.0.1:8765").await?;
    let body = message.to_string();
    let request = format!(
        "POST /mcp HTTP/1.1\r\nHost: 127.0.0.1:8765\r\nAuthorization: Bearer {auth}\r\n{origin}Content-Type: application/json\r\nAccept: application/json, text/event-stream\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
        body.len()
    );
    stream.write_all(request.as_bytes()).await?;
    let mut data = String::new();
    tokio::time::timeout(Duration::from_secs(5), stream.read_to_string(&mut data)).await??;
    Ok(data)
}

#[tokio::test]
#[ignore = "8765 포트와 실제 브리지 바이너리가 필요한 전송 검사"]
async fn transports() -> Result<()> {
    let bridge = PathBuf::from(std::env::var("KL_TEST_BRIDGE")?);
    #[cfg(windows)]
    let temp = tempfile::tempdir()?;
    #[cfg(unix)]
    let temp = tempfile::tempdir_in("/tmp")?;
    let home = temp.path();
    #[cfg(unix)]
    let root = home.join("Library/Application Support/Knowledge Local");
    #[cfg(windows)]
    let root = knowledge_host::data_dir()?;
    #[cfg(windows)]
    anyhow::ensure!(
        !root.exists(),
        "기존 사용자 데이터가 없는 테스트 계정이 필요합니다"
    );
    let host = Host::open(root.clone(), home.to_owned(), bridge.clone())?;
    let token = host.dispatch("get_mcp_status", json!({})).await?["token"]
        .as_str()
        .context("토큰 누락")?
        .to_owned();
    let service = host.clone();
    let task = tokio::spawn(async move { service.serve().await });
    for _ in 0..100 {
        if host.dispatch("get_mcp_status", json!({})).await?["enabled"] == true {
            break;
        }
        if task.is_finished() {
            task.await??;
            anyhow::bail!("서버 종료")
        }
        tokio::time::sleep(Duration::from_millis(25)).await;
    }
    assert_eq!(
        host.dispatch("get_mcp_status", json!({})).await?["enabled"],
        true
    );
    assert!(
        http(&init(), "wrong", "")
            .await?
            .starts_with("HTTP/1.1 401")
    );
    assert!(
        http(&init(), &token, "Origin: https://example.com\r\n")
            .await?
            .starts_with("HTTP/1.1 403")
    );
    let result = http(&init(), &token, "").await?;
    assert!(
        result.starts_with("HTTP/1.1 200") && result.contains("knowledge-local"),
        "{result}"
    );
    let list = json!({"jsonrpc":"2.0","id":2,"method":"tools/list","params":{}});
    let read = http(&list, &token, "").await?;
    assert!(
        read.contains("list_projects") && !read.contains("start_task"),
        "{read}"
    );
    host.dispatch(
        "set_mcp_access",
        json!({"read_only":false,"project_id":null}),
    )
    .await?;
    let p = home.join("테스트");
    std::fs::create_dir_all(&p)?;
    let project = host.register(p).await?;
    let message = json!({"jsonrpc":"2.0","id":3,"method":"tools/call","params":{"name":"create_document","arguments":{"project_id":project["id"],"title":"HTTP Test","body":"shared-data"}}});
    let wrote = http(&message, &token, "").await?;
    assert!(wrote.contains("shared-data"), "{wrote}");
    let mut clients = Vec::new();
    for _ in 0..2 {
        let mut child = tokio::process::Command::new(&bridge)
            .env("HOME", home)
            .stdin(std::process::Stdio::piped())
            .stdout(std::process::Stdio::piped())
            .kill_on_drop(true)
            .spawn()?;
        let mut input = child.stdin.take().unwrap();
        let mut lines = BufReader::new(child.stdout.take().unwrap()).lines();
        for req in [
            init(),
            json!({"jsonrpc":"2.0","method":"notifications/initialized"}),
            list.clone(),
            json!({"jsonrpc":"2.0","id":4,"method":"tools/call","params":{"name":"list_documents","arguments":{"project_id":project["id"]}}}),
        ] {
            input.write_all(format!("{req}\n").as_bytes()).await?;
            if req["id"].is_null() {
                continue;
            }
            let line = tokio::time::timeout(Duration::from_secs(8), lines.next_line())
                .await??
                .context("MCP 연결이 끊겼습니다")?;
            let resp: Value = serde_json::from_str(&line)?;
            assert_eq!(resp["id"], req["id"]);
            assert!(resp["error"].is_null(), "{line}");
            if req["id"] == 2 {
                assert!(line.contains("start_task"));
            }
            if req["id"] == 4 {
                assert!(line.contains("shared-data"), "{line}");
            }
        }
        clients.push((child, input));
    }
    for (mut child, input) in clients {
        drop(input);
        assert!(
            tokio::time::timeout(Duration::from_secs(5), child.wait())
                .await??
                .success()
        );
    }
    task.abort();
    Ok(())
}
