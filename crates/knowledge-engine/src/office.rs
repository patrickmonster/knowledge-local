//! 오피스 문서에는 내부 XML과 캐시된 셀 값만 읽는 경량 파서를 적용한다.

use std::collections::HashMap;
use std::io::{Cursor, Read};
use std::path::Path;

use anyhow::{Context, Result, bail, ensure};
use quick_xml::Reader;
use quick_xml::events::{BytesStart, Event};
use zip::ZipArchive;
use zip::result::ZipError;

use crate::chunk::{self, Passage};
use crate::model::{Chunk, Location, Node, Source, file_id, stable_id};
use crate::scan::contains_secrets;

pub(crate) const MAX_DOCUMENT_BYTES: u64 = 16 * 1024 * 1024;
const MAX_ARCHIVE_ENTRIES: usize = 4096;
const MAX_ARCHIVE_BYTES: u64 = 96 * 1024 * 1024;
const MAX_PART_BYTES: u64 = 12 * 1024 * 1024;
const PDF_STREAM_BYTES: usize = 4 * 1024 * 1024;
const MAX_EXTRACTED_BYTES: usize = 8 * 1024 * 1024;
const MAX_EXTRACTED_PARTS: usize = 25_000;

#[derive(Clone, Copy)]
pub(crate) enum Format {
    Pdf,
    Docx,
    Xlsx,
}

impl Format {
    pub fn from_path(path: &Path) -> Option<Self> {
        let extension = path.extension()?.to_str()?.to_ascii_lowercase();
        match extension.as_str() {
            "pdf" => Some(Self::Pdf),
            "docx" => Some(Self::Docx),
            "xlsx" => Some(Self::Xlsx),
            _ => None,
        }
    }

    pub fn extract(self, path: &str, bytes: &[u8], hash: &str) -> Result<Source> {
        let name = path.rsplit('/').next().unwrap_or(path);
        let file = Node {
            path: Some(path.into()),
            content_hash: Some(hash.into()),
            ..Node::new(file_id(path), name, "document")
        };
        let mut output = Output {
            file: &file,
            chunks: Vec::new(),
            fragments: 0,
            bytes: 0,
        };
        match self {
            Self::Pdf => pdf(bytes, &mut output)?,
            Self::Docx => docx(bytes, &mut output)?,
            Self::Xlsx => xlsx(bytes, &mut output)?,
        }
        let Output { chunks, .. } = output;
        ensure!(
            !chunks.is_empty(),
            "추가 문서 형식에 색인할 수 있는 텍스트가 없습니다"
        );
        Ok(Source {
            nodes: vec![file],
            chunks,
            ..Source::default()
        })
    }
}

struct Output<'a> {
    file: &'a Node,
    chunks: Vec<Chunk>,
    fragments: usize,
    bytes: usize,
}

impl Output<'_> {
    fn append(
        &mut self,
        text: &str,
        line: usize,
        section: Option<&str>,
        location: Location,
    ) -> Result<()> {
        let text = text.trim();
        if text.is_empty() || contains_secrets(text) {
            return Ok(());
        }
        self.fragments += 1;
        self.bytes += text.len();
        ensure!(
            self.fragments <= MAX_EXTRACTED_PARTS && self.bytes <= MAX_EXTRACTED_BYTES,
            "문서 내용 추출 크기 제한을 초과했습니다"
        );
        let mut chunks = chunk::split(Passage {
            node: self.file,
            text,
            line,
            scope: "document",
            document: None,
            section,
        });
        for (index, item) in chunks.iter_mut().enumerate() {
            item.id = stable_id("chunk", &format!("{}:{}:{index}", item.id, self.fragments));
            item.location = Some(location.clone());
        }
        self.chunks.extend(chunks);
        Ok(())
    }
}

fn pdf(bytes: &[u8], output: &mut Output<'_>) -> Result<()> {
    ensure!(bytes.starts_with(b"%PDF-"), "PDF 헤더가 없습니다");
    let options = lopdf::LoadOptions {
        strict: true,
        max_decompressed_size: Some(PDF_STREAM_BYTES),
        ..lopdf::LoadOptions::default()
    };
    let document = lopdf::Document::load_mem_with_options(bytes, options)?;
    ensure!(
        document.objects.len() <= 100_000,
        "PDF 개체 수 제한을 초과했습니다"
    );
    let pages = document.get_pages();
    ensure!(pages.len() <= 500, "PDF 페이지 수 제한을 초과했습니다");
    for page in pages.into_keys() {
        let content = document.extract_text_with_limit(&[page], PDF_STREAM_BYTES)?;
        output.append(
            &content,
            1,
            None,
            Location {
                page: Some(page),
                ..Location::default()
            },
        )?;
    }
    Ok(())
}

type Archive<'a> = ZipArchive<Cursor<&'a [u8]>>;

fn open_zip(bytes: &[u8]) -> Result<Archive<'_>> {
    let archive = ZipArchive::new(Cursor::new(bytes))?;
    ensure!(
        archive.len() <= MAX_ARCHIVE_ENTRIES,
        "문서의 ZIP 항목 수 제한을 초과했습니다"
    );
    let mut total = 0u64;
    for index in 0..archive.len() {
        let entry = archive.by_index_data(index)?;
        let name = entry.name()?;
        ensure!(
            entry.enclosed_name().is_some()
                && !name.starts_with('/')
                && !name.contains(['\\', ':'])
                && name.split('/').all(|part| !matches!(part, "." | ".."))
                && !entry.is_symlink()
                && !entry.encrypted(),
            "문서 패키지에 허용되지 않는 내부 경로 또는 항목이 있습니다"
        );
        total = total.saturating_add(entry.size());
        ensure!(
            total <= MAX_ARCHIVE_BYTES && entry.size() <= MAX_ARCHIVE_BYTES,
            "문서의 ZIP 압축 해제 크기 제한을 초과했습니다"
        );
    }
    Ok(archive)
}

fn read_part(archive: &mut Archive<'_>, path: &str) -> Result<Option<String>> {
    let part = match archive.by_name(path) {
        Ok(part) => part,
        Err(ZipError::FileNotFound) => return Ok(None),
        Err(error) => return Err(error.into()),
    };
    ensure!(
        part.size() <= MAX_PART_BYTES
            && (part.size() <= 256 * 1024
                || part.size() <= part.compressed_size().saturating_mul(1000)),
        "문서 내부 XML 크기 제한을 초과했습니다"
    );
    let mut bytes = Vec::with_capacity(part.size() as usize);
    part.take(MAX_PART_BYTES + 1).read_to_end(&mut bytes)?;
    ensure!(
        bytes.len() as u64 <= MAX_PART_BYTES,
        "문서 내부 XML 크기 제한을 초과했습니다"
    );
    Ok(Some(String::from_utf8(bytes).context(
        "문서 XML에 지원되지 않는 문자 인코딩이 있습니다",
    )?))
}

fn docx(bytes: &[u8], output: &mut Output<'_>) -> Result<()> {
    let mut package = open_zip(bytes)?;
    let xml = read_part(&mut package, "word/document.xml")?.context("Word 문서 본문이 없습니다")?;
    let mut xml = Xml::new(&xml);
    let mut paragraph = 0;
    let mut in_paragraph = false;
    let mut in_text = false;
    let mut heading = false;
    let mut current = String::new();
    let mut section = None::<String>;
    loop {
        match xml.read()? {
            Event::Start(element) => match element.local_name().as_ref() {
                "p" => {
                    paragraph += 1;
                    in_paragraph = true;
                    heading = false;
                    current.clear();
                }
                "pStyle" if in_paragraph => {
                    heading = attr(&element, "val")?.is_some_and(|style| {
                        let style = style.to_lowercase();
                        style.starts_with("heading") || style.starts_with("제목")
                    });
                }
                "t" if in_paragraph => in_text = true,
                "tab" | "br" | "cr" if in_paragraph => current.push(' '),
                _ => {}
            },
            Event::Text(text) if in_text => current.push_str(&text.xml10_content()),
            Event::CData(text) if in_text => current.push_str(&text.xml10_content()),
            Event::GeneralRef(reference) if in_text => {
                current.push_str(&reference_text(reference)?)
            }
            Event::End(element) => match element.local_name().as_ref() {
                "t" => in_text = false,
                "p" => {
                    in_paragraph = false;
                    if heading && !current.trim().is_empty() {
                        section = Some(current.trim().chars().take(200).collect());
                    }
                    output.append(
                        &current,
                        paragraph,
                        section.as_deref(),
                        Location {
                            paragraph: Some(paragraph),
                            ..Location::default()
                        },
                    )?;
                }
                _ => {}
            },
            Event::Eof => break,
            _ => {}
        }
    }
    Ok(())
}

fn xlsx(bytes: &[u8], output: &mut Output<'_>) -> Result<()> {
    let mut package = open_zip(bytes)?;
    let workbook =
        read_part(&mut package, "xl/workbook.xml")?.context("Excel 통합 문서가 없습니다")?;
    let relationships = read_part(&mut package, "xl/_rels/workbook.xml.rels")?
        .context("Excel 시트 연결 정보가 없습니다")?;
    let sheet_paths = sheet_paths(&relationships)?;
    let strings = read_part(&mut package, "xl/sharedStrings.xml")?
        .map(|xml| shared_strings(&xml))
        .transpose()?
        .unwrap_or_default();
    let mut workbook = Xml::new(&workbook);
    let mut sheets = 0;
    loop {
        match workbook.read()? {
            Event::Start(element) if element.local_name().as_ref() == "sheet" => {
                let id = attr(&element, "id")?.context("Excel 시트 ID가 없습니다")?;
                let name = attr(&element, "name")?.context("Excel 시트 이름이 없습니다")?;
                let Some(path) = sheet_paths.get(&id) else {
                    continue;
                };
                if let Some(sheet) = read_part(&mut package, path)? {
                    sheets += 1;
                    ensure!(sheets <= 128, "Excel 시트 수 제한을 초과했습니다");
                    read_sheet(&sheet, &name, &strings, output)?;
                }
            }
            Event::Eof => break,
            _ => {}
        }
    }
    Ok(())
}

fn sheet_paths(xml: &str) -> Result<HashMap<String, String>> {
    let mut xml = Xml::new(xml);
    let mut result = HashMap::new();
    loop {
        match xml.read()? {
            Event::Start(element) if element.local_name().as_ref() == "Relationship" => {
                let link_type = attr(&element, "Type")?.unwrap_or_default();
                let external = attr(&element, "TargetMode")?
                    .is_some_and(|mode| mode.eq_ignore_ascii_case("external"));
                if external || !link_type.ends_with("/worksheet") {
                    continue;
                }
                let id = attr(&element, "Id")?.context("Excel 시트 연결 ID가 없습니다")?;
                let target = attr(&element, "Target")?.context("Excel 시트 경로가 없습니다")?;
                let path = target
                    .strip_prefix('/')
                    .map_or_else(|| format!("xl/{target}"), str::to_owned);
                ensure!(
                    path.starts_with("xl/")
                        && !path.contains(['\\', ':', '%'])
                        && path.split('/').all(|part| !matches!(part, "" | "." | "..")),
                    "Excel 시트가 패키지 밖을 참조합니다"
                );
                result.insert(id, path);
            }
            Event::Eof => break,
            _ => {}
        }
    }
    Ok(result)
}

fn shared_strings(xml: &str) -> Result<Vec<String>> {
    let mut xml = Xml::new(xml);
    let mut current = String::new();
    let mut in_text = false;
    let mut result = Vec::new();
    loop {
        match xml.read()? {
            Event::Start(element) if element.local_name().as_ref() == "t" => in_text = true,
            Event::Text(text) if in_text => current.push_str(&text.xml10_content()),
            Event::CData(text) if in_text => current.push_str(&text.xml10_content()),
            Event::GeneralRef(reference) if in_text => {
                current.push_str(&reference_text(reference)?)
            }
            Event::End(element) if element.local_name().as_ref() == "t" => in_text = false,
            Event::End(element) if element.local_name().as_ref() == "si" => {
                ensure!(
                    result.len() < 100_000,
                    "Excel 문자열 수 제한을 초과했습니다"
                );
                result.push(std::mem::take(&mut current));
            }
            Event::Eof => break,
            _ => {}
        }
    }
    Ok(result)
}

fn read_sheet(xml: &str, sheet: &str, shared: &[String], output: &mut Output<'_>) -> Result<()> {
    let mut xml = Xml::new(xml);
    let mut cells = Vec::new();
    let mut row_bytes = 0;
    let mut row = 0;
    let mut in_value = false;
    let mut cell = String::new();
    let mut cell_type = String::new();
    let mut column = String::new();
    loop {
        match xml.read()? {
            Event::Start(element) => match element.local_name().as_ref() {
                "row" => {
                    row = attr(&element, "r")?
                        .and_then(|row| row.parse::<usize>().ok())
                        .unwrap_or(row + 1);
                    ensure!(
                        (1..=1_048_576).contains(&row),
                        "Excel 행 위치가 범위를 벗어났습니다"
                    );
                    cells.clear();
                    row_bytes = 0;
                }
                "c" => {
                    cell.clear();
                    cell_type = attr(&element, "t")?.unwrap_or_default();
                    column = attr(&element, "r")?.unwrap_or_default();
                }
                "v" | "t" => in_value = true,
                _ => {}
            },
            Event::Text(text) if in_value => cell.push_str(&text.xml10_content()),
            Event::CData(text) if in_value => cell.push_str(&text.xml10_content()),
            Event::GeneralRef(reference) if in_value => cell.push_str(&reference_text(reference)?),
            Event::End(element) => match element.local_name().as_ref() {
                "v" | "t" => in_value = false,
                "c" => {
                    let value = if cell_type == "s" {
                        cell.trim()
                            .parse::<usize>()
                            .ok()
                            .and_then(|index| shared.get(index))
                            .map_or("", String::as_str)
                    } else {
                        cell.as_str()
                    };
                    if !value.trim().is_empty() {
                        row_bytes += value.len() + column.len().min(16);
                        ensure!(row_bytes <= 256 * 1024, "Excel 행 크기 제한을 초과했습니다");
                        ensure!(
                            value.len() <= 128 * 1024 && cells.len() < 1024,
                            "Excel 셀 크기 제한을 초과했습니다"
                        );
                        if column.len() <= 16
                            && column.bytes().all(|ch| ch.is_ascii_alphanumeric())
                            && !column.is_empty()
                        {
                            cells.push(format!("{column}: {}", value.replace(['\n', '\r'], " ")));
                        } else {
                            cells.push(value.replace(['\n', '\r'], " "));
                        }
                    }
                }
                "row" => {
                    let text = cells.join(" | ");
                    output.append(
                        &text,
                        row,
                        Some(sheet),
                        Location {
                            sheet: Some(sheet.into()),
                            row: Some(row),
                            ..Location::default()
                        },
                    )?;
                }
                _ => {}
            },
            Event::Eof => break,
            _ => {}
        }
    }
    Ok(())
}

struct Xml<'a> {
    reader: Reader<&'a [u8]>,
    depth: usize,
}

impl<'a> Xml<'a> {
    fn new(text: &'a str) -> Self {
        let mut reader = Reader::from_str(text);
        reader.config_mut().expand_empty_elements = true;
        Self { reader, depth: 0 }
    }

    fn read(&mut self) -> Result<Event<'a>> {
        let event = self.reader.read_event()?;
        match event {
            Event::Start(_) => {
                self.depth += 1;
                ensure!(self.depth <= 128, "문서 XML 요소 깊이 제한을 초과했습니다");
            }
            Event::End(_) => {
                self.depth = self
                    .depth
                    .checked_sub(1)
                    .context("문서 XML 태그가 올바르지 않습니다")?;
            }
            Event::DocType(_) => bail!("문서 XML의 외부 선언을 허용하지 않습니다"),
            Event::Eof => ensure!(self.depth == 0, "문서 XML이 완전하지 않습니다"),
            _ => {}
        }
        Ok(event)
    }
}

fn attr(element: &BytesStart<'_>, key: &str) -> Result<Option<String>> {
    for attribute in element.attributes() {
        let attribute = attribute?;
        if attribute.key.local_name().as_ref() == key {
            return Ok(Some(
                attribute
                    .normalized_value(quick_xml::XmlVersion::Implicit1_0)?
                    .into_owned(),
            ));
        }
    }
    Ok(None)
}

fn reference_text(reference: quick_xml::events::BytesRef<'_>) -> Result<String> {
    if let Some(ch) = reference.resolve_char_ref()? {
        return Ok(ch.to_string());
    }
    let name = reference.xml10_content();
    quick_xml::escape::resolve_predefined_entity(&name)
        .map(str::to_owned)
        .context("문서 XML에 정의되지 않은 엔터티가 있습니다")
}
