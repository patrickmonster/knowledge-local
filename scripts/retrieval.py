"""실제 번들의 검색 도구로 실행하는 소형 회귀 평가. 질문별 정답 문서 1건."""
import math
import statistics
import time

CASES = [
    ("계정 보안", "로그인 비밀번호를 재설정하는 방법", "How to reset my password?"),
    ("휴가", "바다에서 즐기는 여름 휴가", "여름 휴가"),
    ("자동 저장", "편집 중 30초마다 변경 내용을 임시 파일에 기록한다.", "How often are unsaved edits written to disk?"),
    ("복구 정책", "백업 사본을 복원하기 전에 현재 상태를 먼저 보관한다.", "백업"),
    ("문서 내보내기", "다른 PC로 문서를 옮길 때 JSON 형식을 사용한다.", "Moving documents to another computer"),
    ("배포 승인", "운영 환경 릴리스에는 담당자 두 명의 승인이 필요하다.", "배포 승인"),
    ("전송 방식", "The local bridge exchanges JSON messages over standard input and output.", "브리지가 통신하는 방법"),
    ("초대장", "Invite links expire after one day. Share new links with coworkers.", "만료된 동료 초대 링크"),
    ("미디어", "동영상은 최대 500MB까지 첨부할 수 있다.", "video attachment size limit"),
    ("로그 보존", "오류 로그는 14일이 지나면 자동 삭제한다.", "로그 보존"),
    ("프로젝트 등록", "Select a local folder to begin indexing its source files.", "소스 색인을 시작할 폴더 선택"),
    ("오프라인", "인터넷이 없는 장소에서도 로컬 검색을 이용할 수 있다.", "오프라인"),
    ("시각 테마", "저조도에서 눈의 피로를 줄이려면 다크 모드를 선택한다.", "다크 모드"),
    ("버전 충돌", "Simultaneous edits from two writers trigger a revision conflict.", "두 사람이 동시에 같은 문서를 수정할 때"),
    ("단축키", "Ctrl+K로 검색창을 연다.", "단축키"),
    ("한글 경로", "폴더명에 공백과 한글을 사용할 수 있다.", "한글 경로"),
]

def evaluate(search, tokenizer_path):
    from tokenizers import Tokenizer
    tokenizer = Tokenizer.from_file(str(tokenizer_path))
    tokenizer.no_padding()
    tokenizer.no_truncation()
    for mode in ("keyword", "semantic", "hybrid", "graph"):
        ranks, times, tokens = [], [], []
        for title, _, query in CASES:
            start = time.perf_counter()
            hits = search(mode, query)
            times.append(1000 * (time.perf_counter() - start))
            rank = next((n for n, hit in enumerate(hits, 1) if hit["title"] == title), 0)
            ranks.append(rank)
            context = "\n".join(hit["title"] + "\n" + (hit.get("excerpt") or hit.get("body") or "") for hit in hits)
            tokens.append(len(tokenizer.encode(context, add_special_tokens=False).ids))
        mean = statistics.mean
        print(mode, "순위", ranks, "R5 R10 MRR nDCG@10 미발견 평균ms P95ms 평균토큰",
              *[round(v, 4) for v in (
                mean(0 < r <= 5 for r in ranks), mean(0 < r <= 10 for r in ranks),
                mean(1/r if r else 0 for r in ranks),
                mean(1/math.log2(r+1) if 0 < r <= 10 else 0 for r in ranks),
                mean(r == 0 for r in ranks), mean(times),
                sorted(times)[math.ceil(.95*len(times))-1], mean(tokens))], flush=True)
