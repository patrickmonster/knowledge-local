use super::encode;
use anyhow::Result;
use rusqlite::Connection;
use serde::Serialize;
use serde_json::Value;
use std::{
    collections::{BinaryHeap, HashMap, HashSet},
    hash::{DefaultHasher, Hash, Hasher},
};

const SHINGLE_WIDTH: usize = 5;
const SAMPLE_LIMIT: usize = 256;
const PROBE_LIMIT: usize = 16;
const POSTING_LIMIT: usize = 24;
const CANDIDATE_LIMIT: usize = 24;
const MIN_SIMILARITY: f64 = 0.68;

#[derive(Serialize)]
struct Summary {
    id: String,
    title: String,
    revision: i64,
}

struct Fingerprint {
    summary: Summary,
    shingles: Vec<u64>,
}

#[derive(Serialize)]
struct SimilarDocuments<'a> {
    score: f64,
    documents: [&'a Summary; 2],
}

pub(super) fn compare(connection: &Connection, project_id: &str, limit: usize) -> Result<Value> {
    let fingerprints = fingerprints(connection, project_id)?;

    // 흔한 상용구가 모든 문서 간 비교로 이어지지 않도록 각 문자열 조각별 후보를 제한한다.
    let mut postings: HashMap<u64, Vec<usize>> = HashMap::new();
    let mut pairs = Vec::new();
    for (index, fingerprint) in fingerprints.iter().enumerate() {
        let mut shared: HashMap<usize, usize> = HashMap::new();
        for shingle in fingerprint.shingles.iter().take(PROBE_LIMIT) {
            let previous = postings.entry(*shingle).or_default();
            for candidate in previous.iter() {
                *shared.entry(*candidate).or_default() += 1;
            }
            if previous.len() < POSTING_LIMIT {
                previous.push(index);
            }
        }

        let mut candidates: Vec<_> = shared
            .into_iter()
            .filter(|(_, count)| *count >= 2)
            .collect();
        candidates.sort_unstable_by(|(left, left_hits), (right, right_hits)| {
            right_hits.cmp(left_hits).then_with(|| left.cmp(right))
        });
        for (candidate, _) in candidates.into_iter().take(CANDIDATE_LIMIT) {
            let other = &fingerprints[candidate];
            let score = sample_jaccard(&fingerprint.shingles, &other.shingles);
            if score >= MIN_SIMILARITY {
                pairs.push(SimilarDocuments {
                    score,
                    documents: [&other.summary, &fingerprint.summary],
                });
            }
        }
    }

    pairs.sort_unstable_by(|left, right| {
        right
            .score
            .total_cmp(&left.score)
            .then_with(|| left.documents[0].id.cmp(&right.documents[0].id))
            .then_with(|| left.documents[1].id.cmp(&right.documents[1].id))
    });
    pairs.truncate(limit);
    encode(pairs)
}

fn fingerprints(connection: &Connection, project_id: &str) -> Result<Vec<Fingerprint>> {
    let mut statement = connection.prepare(
        "SELECT id, title, revision, body
         FROM documents WHERE project_id = ?1 AND deleted_at IS NULL
           AND status IN ('active', 'draft') AND length(body) >= 48
         ORDER BY id",
    )?;
    let mut rows = statement.query([project_id])?;
    let mut fingerprints = Vec::new();
    let mut seen = HashSet::new();
    while let Some(row) = rows.next()? {
        let body: String = row.get(3)?;
        let canonical = body.replace("\r\n", "\n");
        // 완전히 같은 문서는 중복 그룹에서 표시하므로 여기서는 한 문서만 대표로 사용한다.
        let mut hasher = DefaultHasher::new();
        canonical
            .trim_matches([' ', '\t', '\r', '\n'])
            .hash(&mut hasher);
        if !seen.insert(hasher.finish()) {
            continue;
        }
        let shingles = shingles(&canonical);
        if shingles.len() < SHINGLE_WIDTH * 4 {
            continue;
        }
        fingerprints.push(Fingerprint {
            summary: Summary {
                id: row.get(0)?,
                title: row.get(1)?,
                revision: row.get(2)?,
            },
            shingles,
        });
    }
    Ok(fingerprints)
}

fn shingles(body: &str) -> Vec<u64> {
    let mut sample = BinaryHeap::with_capacity(SAMPLE_LIMIT);
    let mut included = HashSet::with_capacity(SAMPLE_LIMIT);
    let mut window = [' '; SHINGLE_WIDTH];
    let mut length = 0;
    let mut previous = ' ';
    for character in body.chars().flat_map(char::to_lowercase).map(|character| {
        if character.is_alphanumeric() {
            character
        } else {
            ' '
        }
    }) {
        if character == ' ' && previous == ' ' {
            continue;
        }
        previous = character;
        let offset = length % SHINGLE_WIDTH;
        window[offset] = character;
        length += 1;
        if length >= SHINGLE_WIDTH {
            let mut hasher = DefaultHasher::new();
            window
                .iter()
                .cycle()
                .skip((offset + 1) % SHINGLE_WIDTH)
                .take(SHINGLE_WIDTH)
                .for_each(|item| {
                    item.hash(&mut hasher);
                });
            let hash = hasher.finish();
            let full = sample.len() >= SAMPLE_LIMIT;
            if full && sample.peek().is_some_and(|largest| hash >= *largest) {
                continue;
            }
            if included.insert(hash) {
                if full && let Some(removed) = sample.pop() {
                    included.remove(&removed);
                }
                sample.push(hash);
            }
        }
    }
    sample.into_sorted_vec()
}

// 합집합에서 가장 작은 고정 개수의 해시만 읽어 자카드 유사도를 추정한다.
fn sample_jaccard(left: &[u64], right: &[u64]) -> f64 {
    let (mut a, mut b) = (0, 0);
    let (mut shared, mut union) = (0, 0);
    while union < SAMPLE_LIMIT && (a < left.len() || b < right.len()) {
        match (left.get(a), right.get(b)) {
            (Some(x), Some(y)) if x == y => {
                a += 1;
                b += 1;
                shared += 1;
            }
            (Some(x), Some(y)) if x < y => a += 1,
            (_, Some(_)) => b += 1,
            (Some(_), None) => a += 1,
            (None, None) => break,
        }
        union += 1;
    }
    f64::from(shared) / union as f64
}
