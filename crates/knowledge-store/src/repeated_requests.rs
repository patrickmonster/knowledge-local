//! Desktop-only recommendations. Recompute from saved user turns so deleting a chat
//! also removes its contribution. Never copy messages to indexes or project entries.
use super::portable::PortableText;
use anyhow::Result;
use regex::{Regex, RegexSet};
use rusqlite::{Connection, params};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use std::{
    collections::{HashMap, HashSet},
    path::Path,
    sync::LazyLock,
};

#[derive(Deserialize)]
pub(super) struct Request {
    project_id: String,
    // In chat only show suggestions applicable to its last saved question.
    chat_id: Option<String>,
}

static BREAK: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"[\r\n]+|[.!?。！？]+\s+").unwrap());
static POLITE: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"(?i)^(?:please |could you |can you |부탁인데 )|(?:\s*(?:주세요|줘요|줘|주십시오|줄래요?|주실래요)|,? please)$").unwrap()
});
static RULE: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(concat!(
        r"(?i)항상|앞으로|반드시|매번|무조건|절대|커밋하기\s*전|하지\s*마|금지|때마다|할\s*때|기본으로|끝나면|",
        r"(?:커밋|푸시|배포|작업)\s*(?:전|후|시)(?:에|에는|\s)|",
        r"(?:한국어|한글|영어|존댓말|반말)로\s*(?:답|대답|응답|말|작성|설명)|",
        r"\b(?:always|never|every time|from now on|by default|do not|don't|before committing|after each)\b"
    )).unwrap()
});
static IGNORE: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(concat!(
        r"(?i)https?://|@|비밀번호|비밀키|인증키|토큰\s*[:=]|\b(?:password|secret|api[_ -]?key|bearer)\b|",
        r"^(?:진행해|확인해|부탁해|알려|고마워요?|감사합니다|안녕하세요|알겠습니다|좋습니다|좋아요)$|",
        r"^(?:계속|다시|그대로|이어서|다음)(?:\s*(?:진행|작업|시도))?(?:\s*해)?$|",
        r"^(?:keep going|try again|continue|go ahead|thank you|do it again)$"
    )).unwrap()
});

fn normalized(text: &str) -> String {
    let line = text
        .trim()
        .trim_end_matches(['.', '!', '?', '。', '！', '？'])
        .trim();
    // Preserve the exact literals before candidate deduplication, including saved entries.
    let mut key = String::with_capacity(line.len());
    let mut end = 0;
    for literal in LITERALS.find_iter(line) {
        key.push_str(&line[end..literal.start()].to_lowercase());
        key.push_str(literal.as_str());
        end = literal.end();
    }
    key.push_str(&line[end..].to_lowercase());
    let key = key.split_whitespace().collect::<Vec<_>>().join(" ");
    let stripped = POLITE.replace_all(&key, "");
    match stripped.strip_suffix(" 해") {
        Some(stem) => format!("{stem}해"),
        None => stripped.into_owned(),
    }
}

#[derive(Serialize, Deserialize)]
struct Candidate {
    id: String,
    command: String,
    turns: Vec<i64>,
    in_scope: bool,
    saved: bool,
}

#[derive(Serialize, Deserialize, Default)]
pub struct RequestSet(Vec<Candidate>);

pub(super) fn collect(db: &Connection, dir: &Path, input: Request) -> Result<RequestSet> {
    let project = input.project_id;
    let privacy = PortableText::new(db, dir, &project)?;
    let mut stmt = db.prepare(
        "SELECT t.seq, t.chat_id, t.question FROM ai_turns t JOIN ai_chats c ON c.id=t.chat_id
         WHERE c.project_id=?1 ORDER BY t.seq DESC LIMIT 200",
    )?;
    let mut rows = stmt.query(params![project])?;
    let mut candidates = HashMap::new();
    let mut seen_chat = false;
    while let Some(row) = rows.next()? {
        let seq: i64 = row.get(0)?;
        let chat = row.get_ref(1)?.as_str()?;
        let in_scope = input
            .chat_id
            .as_deref()
            .is_none_or(|id| id == chat && !seen_chat);
        seen_chat |= in_scope;
        let question = row.get_ref(2)?.as_str()?;
        if question.len() > 4096 || question.contains("```") || privacy.clean(question) != question
        {
            continue;
        }
        let mut seen = HashSet::new();
        for sentence in BREAK.split(question).take(12) {
            let command = sentence.trim().trim_start_matches("- ").trim();
            if command.chars().count() > 240 || command.starts_with(['>', '#', '{', '[']) {
                continue;
            }
            let key = normalized(command);
            if key.chars().filter(|c| c.is_alphabetic()).count() < 3
                || IGNORE.is_match(&key)
                || !seen.insert(key.clone())
            {
                continue;
            }
            let entry = candidates.entry(key).or_insert_with_key(|key| Candidate {
                id: format!("{:x}", Sha256::digest(format!("{project}\0{key}"))),
                command: command.to_string(),
                turns: Vec::new(),
                saved: false,
                in_scope: false,
            });
            entry.turns.push(seq);
            if in_scope && !entry.in_scope {
                entry.command = command.to_string();
                entry.in_scope = true;
            }
        }
    }
    if !candidates.values().any(|item| item.in_scope)
        || candidates
            .values()
            .flat_map(|item| &item.turns)
            .collect::<HashSet<_>>()
            .len()
            < 3
    {
        return Ok(RequestSet::default());
    }
    // Include archived items to avoid prompting to re-enable a deliberate archive.
    let mut existing = db.prepare(
        "SELECT title, substr(body,1,1024), metadata ->> '$.trigger' FROM entries
         WHERE project_id=?1 AND kind IN ('skill','rule')",
    )?;
    let mut rows = existing.query([&project])?;
    while let Some(row) = rows.next()? {
        for index in 0..3 {
            if let Ok(value) = row.get_ref(index)?.as_str() {
                for sentence in BREAK.split(value) {
                    if let Some(item) = candidates.get_mut(&normalized(sentence)) {
                        item.saved = true;
                    }
                }
            }
        }
    }
    let mut items: Vec<_> = candidates.into_values().collect();
    items.sort_by(|a, b| b.turns[0].cmp(&a.turns[0]).then(a.id.cmp(&b.id)));
    Ok(RequestSet(items))
}

// High cosine scores alone can conflate opposite instructions or different constraints.
static CONSTRAINTS: LazyLock<RegexSet> = LazyLock::new(|| {
    RegexSet::new([
        r"(?i)지\s*(?:마|말|않)|금지|안\s*(?:해|하|돼|되)|제외|생략|없이|빼고|비활성|끄기|꺼\s*줘|\b(?:not|never|don't|avoid|skip|without|exclude|disable|no)\b",
        r"(?i)(?:하기|커밋|푸시|배포|실행|작업)\s*전|\b전(?:에|에는)?\b|\bbefore\b",
        r"(?i)(?:하고|커밋|푸시|배포|실행|작업)\s*후|\b후(?:에|에는)?\b|끝나면|\bafter\b",
        r"(?i)(?:한국어|한글)로|\b(?:into|to) korean\b",
        r"(?i)(?:영어|영문)로|\b(?:into|to) english\b",
        r"(?i)한국어|한글|\bkorean\b",
        r"(?i)영어|영문|\benglish\b",
        r"(?i)일본어|일어로|\bjapanese\b",
        r"(?i)중국어|\bchinese\b",
        r"(?i)운영\s*(?:서버|환경)|\b(?:prod|production)\b",
        r"(?i)커밋|\bcommit(?:ting)?\b",
        r"(?i)푸시|\bpush(?:ing)?\b",
        r"(?i)배포|\bdeploy(?:ment|ing)?\b",
        r"(?i)스테이징|\bstaging\b",
    ]).unwrap()
});
static LITERALS: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"`[^`]+`|[\w/-]+\.[a-zA-Z]{1,8}\b|\d+(?:\.\d+)?").unwrap());
static ACTIONS: LazyLock<RegexSet> = LazyLock::new(|| {
    RegexSet::new([
        r"(?i)요약|정리|간략|간단히|핵심|\b(?:summari[sz]e|recap|sum up)\b",
        r"(?i)검토|리뷰|\breview\b",
        r"(?i)번역|옮겨|\btranslate\b",
        r"(?i)작성해|만들어|생성해|\b(?:write|create|generate)\b",
        r"(?i)삭제|지워|\b(?:delete|remove)\b",
        r"(?i)복구|복원|되돌려|\b(?:restore|revert)\b",
        r"(?i)수정해|고쳐|\b(?:fix|modify|edit)\b",
        r"(?i)실행|수행|돌려|\b(?:run|execute)\b",
    ])
    .unwrap()
});

// Conservative full-sentence equivalents also work on installations without BGE-M3.
static EQUIVALENTS: LazyLock<RegexSet> = LazyLock::new(|| {
    RegexSet::new([
        r"^(?:항상|앞으로|매번|반드시|모든)*(?:(?:답변|대답|응답|답)(?:은|을|는|를)?)?(?:한국어|한글|영어|영문)로(?:만)?(?:답변|대답|응답|답|말|작성)?(?:해|부탁해)?$",
        r"^(?:이번)?(?:변경(?:된|한)?|바뀐|수정(?:된|한)?)(?:사항|부분|내용|내역|점|분)(?:을|를)?(?:간단히|간략하게)?(?:정리|요약)(?:해|부탁해)?$",
        r"^(?:회의록|회의내용|미팅내용)(?:을|를)?(?:간단히|간략하게)?(?:정리|요약)(?:해|부탁해)?$",
        r"^(?:전체)?테스트(?:를)?(?:실행|수행|돌려|돌려봐|진행)?(?:해|부탁해)?$",
        r"^(?:소스)?코드(?:를)?(?:리뷰|검토)(?:해|부탁해)?$",
        r"^커밋(?:하기)?전(?:에|에는)?(?:꼭|반드시)?테스트(?:를)?(?:꼭|반드시)?(?:실행|수행|돌려|진행)?(?:해|부탁해)?$",
        r"^(?:run|execute)(?:the)?tests$",
        r"^(?:summarize|summarise|recap)(?:the)?changes$",
    ]).unwrap()
});

struct Intent {
    constraints: Vec<usize>,
    literals: Vec<String>,
    action: Option<usize>,
    equivalent: Option<usize>,
    rule: bool,
}

impl Intent {
    fn new(command: &str) -> Self {
        let key = normalized(command);
        let equivalent = EQUIVALENTS.matches(&key.replace(' ', "")).iter().next();
        Self {
            constraints: CONSTRAINTS.matches(&key).iter().collect(),
            literals: LITERALS
                .find_iter(command)
                .map(|m| m.as_str().to_string())
                .collect(),
            action: ACTIONS.matches(&key).iter().next(),
            equivalent,
            rule: equivalent == Some(0) || RULE.is_match(&key),
        }
    }

    fn matches(&self, other: &Self, a: Option<&Vec<f32>>, b: Option<&Vec<f32>>) -> bool {
        if self.constraints != other.constraints || self.literals != other.literals {
            return false;
        }
        if self.equivalent.is_some() && self.equivalent == other.equivalent {
            return true;
        }
        if self.rule != other.rule || self.action.zip(other.action).is_some_and(|(x, y)| x != y) {
            return false;
        }
        let (Some(a), Some(b)) = (a, b) else {
            return false;
        };
        // Vectors from Model::encode are unit-normalized. Require a stronger match
        // when one or both verbs are unknown.
        let threshold = if self.action.is_some() && self.action == other.action {
            0.82
        } else {
            0.86
        };
        a.iter().zip(b).map(|(x, y)| x * y).sum::<f32>() >= threshold
    }
}

impl RequestSet {
    pub fn texts(&self) -> Vec<&str> {
        if self.0.len() < 2 {
            return vec![];
        }
        self.0
            .iter()
            .take(200)
            .map(|item| item.command.as_str())
            .collect()
    }

    pub fn recommend(&self, vectors: &[Vec<f32>]) -> Value {
        let intents = self
            .0
            .iter()
            .map(|item| Intent::new(&item.command))
            .collect::<Vec<_>>();
        let mut groups: Vec<Vec<usize>> = Vec::new();
        for (i, intent) in intents.iter().enumerate() {
            // Complete linkage prevents a vague middle sentence from joining unrelated requests.
            let group = groups.iter_mut().find(|members| {
                members
                    .iter()
                    .all(|&j| intent.matches(&intents[j], vectors.get(i), vectors.get(j)))
            });
            if let Some(group) = group {
                group.push(i);
            } else {
                groups.push(vec![i]);
            }
        }
        let mut result = vec![];
        for members in groups {
            let items = members.iter().map(|&i| &self.0[i]).collect::<Vec<_>>();
            if items.iter().any(|item| item.saved) {
                continue;
            }
            let Some(primary) = items.iter().find(|item| item.in_scope) else {
                continue;
            };
            let count = items
                .iter()
                .flat_map(|item| &item.turns)
                .collect::<HashSet<_>>()
                .len();
            if count < 3 {
                continue;
            }
            let ids = items.iter().map(|it| &it.id).collect::<Vec<_>>();
            let variants = items
                .iter()
                .filter(|it| it.id != primary.id)
                .take(4)
                .map(|it| &it.command)
                .collect::<Vec<_>>();
            result.push((
                count,
                json!({
                    "id": primary.id, "ids": ids, "variants": variants,
                    "kind": if intents[members[0]].rule { "rule" } else { "skill" },
                    "command": primary.command, "count": count,
                }),
            ));
        }
        result.sort_by_key(|(count, _)| std::cmp::Reverse(*count));
        Value::Array(result.into_iter().map(|(_, v)| v).collect())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rejects_conflicts_even_when_the_model_scores_them_as_identical() {
        let vector = vec![1.0];
        for (a, b) in [
            ("항상 테스트해줘", "항상 테스트하지 마"),
            ("커밋 전에 테스트해줘", "커밋 후에 테스트해줘"),
            ("한글로 답해줘", "영어로 답해줘"),
            ("한국어를 영어로 번역해줘", "영어를 한국어로 번역해줘"),
            ("3줄로 정리해줘", "5줄로 정리해줘"),
            ("회의록을 요약해줘", "회의록을 작성해줘"),
            ("Delete notes.md", "Restore notes.md"),
            ("Review notes.md", "Review index.md"),
        ] {
            assert!(
                !Intent::new(a).matches(&Intent::new(b), Some(&vector), Some(&vector)),
                "{a} / {b}"
            );
        }
    }

    #[test]
    fn rejects_a_chain_of_only_pairwise_neighbors() {
        let items = RequestSet(
            [
                "설계 도면 분석해줘",
                "구조를 파악해줘",
                "팀 구성을 조사해줘",
            ]
            .into_iter()
            .enumerate()
            .map(|(i, command)| Candidate {
                id: i.to_string(),
                command: command.to_string(),
                turns: vec![i as i64],
                in_scope: true,
                saved: false,
            })
            .collect(),
        );
        // Each endpoint is close to the middle sentence, but far from the other endpoint.
        assert_eq!(
            items.recommend(&[vec![0.9, 0.436], vec![1., 0.], vec![0.9, -0.436]]),
            json!([])
        );
        assert_eq!(
            items.recommend(&[vec![1.], vec![1.], vec![1.]])[0]["count"],
            3
        );
    }
}
