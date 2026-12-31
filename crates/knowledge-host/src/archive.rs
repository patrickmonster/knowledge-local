use super::*;
use std::io::{Cursor, Read, Write};
use zip::{ZipArchive, ZipWriter, write::SimpleFileOptions};

pub(crate) const LIMIT: u64 = 128 * 1024 * 1024;

/// Read just the interchange JSON. Markdown filenames never become local paths.
pub fn read_import(path: &Path) -> Result<Value> {
    ensure!(path.is_absolute(), "가져올 파일의 절대 경로가 필요합니다");
    let meta = path
        .symlink_metadata()
        .context("가져올 파일을 찾을 수 없습니다")?;
    ensure!(
        meta.is_file() && meta.len() <= LIMIT,
        "128MB 이하 일반 파일을 선택해주세요"
    );
    let mut file = fs::File::open(path)?;
    let mut magic = [0; 4];
    file.read_exact(&mut magic)?;
    std::io::Seek::rewind(&mut file)?;
    if magic == *b"PK\x03\x04" {
        let mut archive = ZipArchive::new(file)?;
        let entry = archive
            .by_name("export.json")
            .context("ZIP에 export.json이 없습니다")?;
        ensure!(entry.size() <= LIMIT, "export.json이 128MB를 넘습니다");
        return parse(entry);
    }
    parse(file)
}
fn parse(reader: impl Read) -> Result<Value> {
    let mut data = vec![];
    reader.take(LIMIT + 1).read_to_end(&mut data)?;
    ensure!(
        data.len() as u64 <= LIMIT,
        "가져올 데이터가 128MB를 넘습니다"
    );
    serde_json::from_slice(&data).context("JSON 형식의 가져오기 파일이 아닙니다")
}

pub fn export_bytes(bundle: &Value, markdown: bool) -> Result<Vec<u8>> {
    let data = serde_json::to_vec_pretty(bundle)?;
    ensure!(
        data.len() as u64 <= LIMIT,
        "내보내기 데이터가 128MB를 넘습니다"
    );
    if !markdown {
        return Ok(data);
    }
    let mut archive = ZipWriter::new(Cursor::new(Vec::new()));
    let options = SimpleFileOptions::default().compression_method(zip::CompressionMethod::Deflated);
    archive.start_file("export.json", options)?;
    archive.write_all(&data)?;
    for kind in ["documents", "entries"] {
        for (index, record) in bundle[kind].as_array().into_iter().flatten().enumerate() {
            let version = record["versions"]
                .as_array()
                .and_then(|v| v.last())
                .context("빈 이력")?;
            let title = version["title"].as_str().unwrap_or_default();
            let slug: String = title
                .chars()
                .filter(|c| c.is_alphanumeric() || " -_".contains(*c))
                .take(45)
                .collect();
            archive.start_file(format!("{kind}/{:05}-{slug}.md", index + 1), options)?;
            writeln!(
                archive,
                "# {title}\n\n{}",
                version["body"].as_str().unwrap_or_default()
            )?;
        }
    }
    let data = archive.finish()?.into_inner();
    ensure!(data.len() as u64 <= LIMIT, "압축 데이터가 128MB를 넘습니다");
    Ok(data)
}

#[test]
fn markdown_roundtrip() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let data =
        json!({"documents":[{"versions":[{"title":"../문서","body":"테스트"}]}],"entries":[]});
    let file = dir.path().join("내보내기.zip");
    fs::write(&file, export_bytes(&data, true)?)?;
    assert_eq!(read_import(&file)?, data);
    Ok(())
}
