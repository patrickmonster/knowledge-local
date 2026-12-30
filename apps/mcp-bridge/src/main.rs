//! stdio와 사용자 전용 IPC 사이에서 MCP 메시지만 중계한다.
use anyhow::{Context, Result};
use std::{path::Path, time::Duration};
use tokio::io::{AsyncRead, AsyncWrite, AsyncWriteExt};

async fn connect(root: &Path) -> Result<impl AsyncRead + AsyncWrite + Unpin> {
    #[cfg(unix)]
    {
        Ok(tokio::net::UnixStream::connect(root.join("mcp.sock")).await?)
    }
    #[cfg(windows)]
    {
        let name = std::fs::read_to_string(root.join("mcp.pipe"))?;
        anyhow::ensure!(
            name.starts_with(r"\\.\pipe\KnowledgeLocal-"),
            "브리지 주소가 올바르지 않습니다"
        );
        Ok(tokio::net::windows::named_pipe::ClientOptions::new().open(name)?)
    }
}

#[tokio::main(flavor = "current_thread")]
async fn main() -> Result<()> {
    let dir = directories::BaseDirs::new()
        .context("사용자 폴더 누락")?
        .data_local_dir()
        .join("Knowledge Local");
    let mut attempts = 0;
    let stream = loop {
        match connect(&dir).await {
            Ok(s) => break s,
            Err(err) if attempts >= 100 => return Err(err.context("Knowledge Local 연결 실패")),
            Err(_) => {
                if attempts == 0 {
                    let current = std::env::current_exe()?;
                    let app = current
                        .with_file_name(format!("knowledge-local{}", std::env::consts::EXE_SUFFIX));
                    let mut launch = std::process::Command::new(app);
                    use std::process::Stdio;
                    launch
                        .arg("--background")
                        .stdin(Stdio::null())
                        .stdout(Stdio::null())
                        .stderr(Stdio::null())
                        .spawn()
                        .context("Knowledge Local 자동 실행 실패")?;
                }
                attempts += 1;
                tokio::time::sleep(Duration::from_millis(150)).await;
            }
        }
    };
    let (mut reader, mut writer) = tokio::io::split(stream);
    let mut input = tokio::io::stdin();
    let mut output = tokio::io::stdout();
    tokio::select! {
        n=tokio::io::copy(&mut input,&mut writer)=>{n?;writer.shutdown().await?;
            let _=tokio::time::timeout(Duration::from_secs(2),tokio::io::copy(&mut reader,&mut output)).await;},
        n=tokio::io::copy(&mut reader,&mut output)=>{n?;}
    }
    output.flush().await?;
    Ok(())
}
