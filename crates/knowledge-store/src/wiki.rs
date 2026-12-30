/// Markdown 본문에서 코드 및 이스케이프된 예시를 제외하고 위키 링크 대상을 찾는다.
pub(super) fn targets(body: &str) -> Vec<&str> {
    let mut fence = None;
    let mut links = Vec::new();
    let mut paragraph_start = 0;
    let mut offset = 0;
    for line in body.split_inclusive('\n') {
        let line_start = offset;
        offset += line.len();
        let line = line.trim_end_matches(['\r', '\n']);
        let trimmed = line.trim_start_matches(' ');
        let indent = line.len() - trimmed.len();
        let marker = run(trimmed).filter(|(_, length)| indent < 4 && *length >= 3);
        if let Some((marker, length)) = marker {
            let tail = &trimmed[length..];
            match fence {
                Some((opening, width))
                    if marker == opening && length >= width && tail.trim().is_empty() =>
                {
                    fence = None;
                    paragraph_start = offset;
                    continue;
                }
                None if marker != b'\x60' || !tail.contains('\x60') => {
                    scan(&body[paragraph_start..line_start], &mut links);
                    fence = Some((marker, length));
                    continue;
                }
                _ => {}
            }
        }
        if fence.is_none() && (line.trim().is_empty() || indent >= 4 || line.starts_with('\t')) {
            scan(&body[paragraph_start..line_start], &mut links);
            paragraph_start = offset;
        }
    }
    if fence.is_none() {
        scan(&body[paragraph_start..], &mut links);
    }
    links
}

fn run(text: &str) -> Option<(u8, usize)> {
    let marker = *text.as_bytes().first()?;
    if !b"~\x60".contains(&marker) {
        return None;
    }
    Some((
        marker,
        text.bytes().take_while(|byte| *byte == marker).count(),
    ))
}

fn scan<'a>(mut line: &'a str, links: &mut Vec<&'a str>) {
    while let Some(offset) = line.find(['[', '\\', '\x60']) {
        line = &line[offset..];
        match line.as_bytes()[0] {
            b'\\' => {
                line = line.get(1..).unwrap_or_default();
                if line.starts_with(['[', '\\', '\x60']) {
                    line = &line[1..];
                }
            }
            b'\x60' => {
                let length = line.bytes().take_while(|byte| *byte == b'\x60').count();
                line = &line[length..];
                if let Some(end) = end_code_span(line, length) {
                    line = &line[end..];
                }
            }
            _ if line.starts_with("[[") => {
                line = &line[2..];
                if let Some(end) = line.find("]]") {
                    let target = &line[..end];
                    if !target.contains(['[', ']', '\n', '\r']) {
                        let label = target.split(['|', '#']).next().unwrap_or_default().trim();
                        if !label.is_empty() {
                            links.push(label);
                        }
                        line = &line[end + 2..];
                    }
                }
            }
            _ => line = &line[1..],
        }
    }
}

fn end_code_span(mut line: &str, width: usize) -> Option<usize> {
    let mut consumed = 0;
    while let Some(offset) = line.find('\x60') {
        let closing = line[offset..]
            .bytes()
            .take_while(|byte| *byte == b'\x60')
            .count();
        let end = offset + closing;
        consumed += end;
        if closing == width {
            return Some(consumed);
        }
        line = &line[end..];
    }
    None
}

#[cfg(test)]
mod tests {
    use super::targets;

    #[test]
    fn skips_code_escapes_and_uses_wiki_targets_before_aliases() {
        let body = concat!(
            "# [[한글 문서#머리글|링크 이름]]\n",
            "\\[[이스케이프]] 및 \x60[[인라인 예시]]\x60\n",
            "\x60여러 줄 코드\n[[여러 줄 예시]]\x60\n",
            "  \x60\x60\x60markdown\n[[예시]]\n\x60\x60\x60\n",
            "~~~md\n[[또 다른 예시]]\n~~~~\n",
            "    [[코드 블록]]\n",
            "[[파손 [[정상]]\n",
            "\x60미완성 코드 시작 [[또 하나]]\n",
            "[[#내부 앵커]]\n",
        );
        assert_eq!(targets(body), ["한글 문서", "정상", "또 하나"]);
    }
}
