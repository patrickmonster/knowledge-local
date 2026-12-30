# 데스크톱 성능 보조 측정

2026-12-30, Apple M4, 16 GiB, macOS 26.5.1, Knowledge Local 0.1.2 릴리스 빌드로 측정했다. 같은 Mac에서 [엔진 부하 시험](../SOAK_TEST.md)이 진행 중이었고, 앱 및 그래프 측정 중에는 Rust 컴파일도 병행했다. OS 파일 캐시는 비우지 않았다. 표본 수가 적어 각 회차와 중앙값을 함께 기록한다.

| 항목 | 회차별 결과 | 중앙값 |
| --- | --- | --- |
| 백그라운드 프로세스 시작부터 MCP 준비까지 | 585, 171, 152, 172, 165 ms | 171 ms |
| BGE-M3 최초 로드 | 5.898, 4.882, 4.961초 | 4.961초 |
| 한국어 입력 128건 벡터 생성과 저장 | 1.469, 1.692, 1.398초 | 1.469초 |
| 벡터 생성과 저장 처리량 | 87.14, 75.64, 91.53건/초 | 87.14건/초 |
| 그래프 표시 | 925, 392, 384, 377, 387 ms | 387 ms |

## 재현

저장소 루트에서 `npm run package`를 실행해 macOS 앱과 프런트엔드를 만든 뒤 앱을 종료하고 8765 포트를 비운다.

```sh
python3 -B docs/benchmarks/start.py
node docs/benchmarks/graph.cjs
```

시작 시간은 매회 새 임시 사용자 폴더에서 앱을 실행하기 직전부터 Unix 소켓과 키 파일이 생기고 127.0.0.1의 TCP 연결이 가능해질 때까지다. UI 준비 시간은 포함하지 않는다.

그래프는 Chrome 159.0.8154.113 헤드리스 1280×820에서 실제 빌드된 그래프 화면을 사용했다. 네이티브 IPC 응답에 노드 180개, 간선 179개인 합성 트리를 제공한 시점부터 캔버스에 처음 픽셀이 그려진 프레임을 읽을 때까지 측정했다. 180개는 앱이 요청하는 부분 그래프 상한이다. 전체 그래프 탐색, 디스크 읽기, 네이티브 웹뷰 성능은 포함하지 않는다.

모델 측정은 KL_TEST_MODEL과 KL_TEST_ORT에 [검증 기록](../TEST_PLAN.md)의 절대 경로를 지정한다. 임시 소스 복사본을 사용한다.

```sh
set -eu
bench=$(mktemp -d)
git archive HEAD | tar -x -C "$bench"
(
  cd "$bench"
  mkdir -p crates/knowledge-embedding/examples
  cp docs/benchmarks/measure.rs crates/knowledge-embedding/examples/
  cargo build -p knowledge-embedding --example measure --locked --release
  for run in 1 2 3; do target/release/examples/measure; done
)
```

매회 새 프로세스와 빈 벡터 DB를 사용했다. 최초 로드에는 라이브러리와 가중치의 SHA-256 검사, ONNX 세션 초기화 및 토크나이저 준비가 포함된다. 기본 균형 모드에서 스레드 3개와 배치 크기 4를 사용했다. 짧은 한국어 문장과 번호가 다른 제목을 입력했고 같은 자료를 다시 동기화할 때 변경 건수가 0인지 확인했다.
