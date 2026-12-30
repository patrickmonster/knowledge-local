# 검증 기록과 인수 기준

2026-12-30 기준이다. macOS Apple Silicon에서 Rust 1.101.0과 Node.js 24.22.2를 사용했다.

## 실행 결과

| 항목 | 확인한 내용 |
| --- | --- |
| Rust | fmt와 Clippy 통과. macOS 기본 테스트 39건, Windows 기본 테스트 40건 통과. 별도 실행 조건이 있는 모델 검사 2건과 통신 검사 1건도 통과 |
| 저장 및 복원 | 동시 편집 충돌, 재시도 중복 방지, 버전·백업 복구와 성능 모드 5종 설정 검증, 프로젝트 범위, 변경 및 삭제 후 검색 결과, 감시와 재색인 확인 |
| 화면 | TypeScript, ESLint, Vite 빌드 통과. 단위 테스트 4건과 Chrome의 Playwright 테스트 5건 통과. 브라우저 테스트는 Tauri 호출을 테스트용 응답으로 대체 |
| 실제 통신 | HTTP 인증 실패 및 외부 Origin 거부, 읽기 전용 권한, HTTP로 작성한 문서를 두 stdio 프로세스가 함께 조회하는 동작 확인 |
| IPC와 재시작 | Windows Named Pipe에서 계정 SID별 권한과 제한 토큰 거부, 두 클라이언트 동시 통신 확인. macOS에서는 8765 포트 충돌을 일으킨 뒤 해제해 앱 재시작 없이 HTTP와 브리지가 복구되는지 확인 |
| macOS 패키지 | DMG 체크섬, 마운트한 앱의 서명 및 동봉된 브리지 검사. 임시 홈에서 실제 앱을 두 번 실행해 한국어 문서, 영어 검색, 코드 심볼, 작업 완료 이력 복구 확인. 폴더 등록 단계는 임시 DB에 테스트 경로를 준비 |
| Windows x64 | GNU 타깃으로 앱과 브리지, 테스트 실행 파일 빌드. 두 NSIS 압축 검사 통과. EXE, WebView2Loader, ONNX Runtime, 브리지와 오프라인 WebView2 설치 파일 포함 확인. Windows Server에서 MSVC 빌드, 한글 경로 설치·실행 및 제거를 확인 |
| 오프라인 ZIP | 압축 무결성과 배포 파일 3개의 SHA-256 재검사. 오프라인 폴더의 모델로 macOS 검색 평가 실행. 임시 홈에서 macOS 설치 스크립트의 DMG 열기 단계는 이미지 검증으로 대체하고, 모델 손상 시 설치 중단 및 기존 모델 보존 확인 |

## 검색 회귀 평가

검색 결과는 0.1.2에서 측정했다. 키워드, 의미, 혼합, 그래프 순서로 같은 질의를 사용했다. 의미 검색은 질의 임베딩을 만들고 그 뒤의 혼합·그래프 검색은 같은 프로세스의 질의 벡터 캐시를 재사용했다. 아래 지연 수치는 이 순서의 영향을 받는다.

[평가 데이터](../scripts/retrieval.py)의 한영 질의 16개에 각각 정답 문서 1개를 지정했다. 작업 기록과 Rust 소스도 같은 프로젝트에 넣었다. 앱을 다시 시작하고 모델이 준비된 뒤 MCP 응답까지 한 번씩 측정했다. 미발견은 반환 목록에 정답이 없는 비율이다. 토큰은 결과의 제목과 발췌문 또는 본문을 BGE-M3 토크나이저로 계산한 평균이다. 문항 수가 적어 P95는 이번 표본의 최댓값이다.

| 검색 | Recall@5 | Recall@10 | MRR | nDCG@10 | 미발견 | 평균 ms | P95 ms | 토큰 |
| --- | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: |
| 키워드 | 0.5625 | 0.5625 | 0.5625 | 0.5625 | 43.75% | 0.49 | 0.88 | 19.8 |
| 의미 | 1 | 1 | 1 | 1 | 0% | 19.93 | 22.58 | 290 |
| 혼합 | 1 | 1 | 0.7812 | 0.8370 | 0% | 1.06 | 1.34 | 290 |
| 그래프 | 1 | 1 | 0.7812 | 0.8370 | 0% | 0.99 | 1.27 | 107.6 |

이 표본에서 교차 언어 검색은 의미 검색이 가장 정확했다. 그래프 평가는 문서 순위만 측정했다. 다단계 근거의 타당성과 실제 프로젝트에서의 정확도는 추가 평가 대상이다. 별도 FP32 비교에서는 동일한 6개 입력에 대한 PyTorch와 ONNX 출력의 최저 코사인 유사도가 0.99999964였다.

[데스크톱 성능 측정](benchmarks/README.md)에 앱 시작, 모델 초기화, 임베딩 처리량과 그래프 표시 시간을 기록했다.

## 색인 규모 검사

0.1.0 릴리스 모드의 독립 엔진에서 합성 자료로 측정했다. 모델 추론, 웹뷰 렌더링과 MCP 왕복은 제외했다.

- 문서 1천 건 색인 33ms, 키워드 검색 100회 평균 0.580ms, P95 0.611ms
- 문서 1만 건 색인 339ms, 키워드 검색 100회 평균 3.787ms, P95 3.933ms
- 소스 1만 파일, 청크 10만 개, 노드 110,001개 기준 최초 색인 2,546ms, 1개 파일 변경 후 재색인 530ms

[지속 부하 시험](SOAK_TEST.md)은 별도 측정으로 합성 저장소에서 반복 검색과 증분 색인을 함께 실행한다.

## 재현

```sh
cargo fmt --all --check
cargo clippy --workspace --all-targets --locked -- -D warnings
cargo test --workspace --locked
cargo run --release -p knowledge-engine --example scale
npm run lint --prefix apps/desktop
npm test --prefix apps/desktop
(cd apps/desktop && npx playwright install chromium && npm run test:ui)
npm run package
KL_TEST_BRIDGE="$PWD/target/release/knowledge-mcp" cargo test -p knowledge-host --test transport -- --ignored
KL_TEST_MODEL="$PWD/target/distribution/Offline/bge-m3" KL_EVALUATE=1 python3 -B scripts/smoke-macos.py
```

통신 검사는 앱을 완전히 종료하고 8765 포트를 비운 상태에서 실행한다. Windows에서는 기존 앱 데이터가 없는 전용 계정과 .exe 경로를 사용한다. macOS의 평가 스크립트에는 Python tokenizers가 필요하다. KL_EVALUATE를 생략하면 기본 검색과 재시작만 확인한다.

FP32 검증용 파이썬 환경에서 torch와 transformers를 설치하고 `python3 scripts/reference.py <로컬-PyTorch-모델-경로> <결과.json>`을 실행한다. KL_TEST_MODEL에 ONNX 폴더, KL_TEST_ORT에 원본 런타임 파일, KL_TEST_REFERENCE에 결과 JSON 경로를 지정한다. `cargo test -p knowledge-embedding --release -- --ignored --test-threads=1`로 검증한다.

## 실제 클라이언트 검사

[클라이언트별 검증 기록](CLIENT_ACCEPTANCE.md)에 따라 Codex에서 시작한 작업을 Claude Code로 재개하고 새 Codex 세션에서 결과를 확인했다. 모델의 도구 선택 응답은 로컬에서 고정했다. Cursor CLI에서는 stdio와 HTTP 모두 쓰기 허용 시 도구 61개를 확인했다.

## Windows 10 및 11 실기 인수 절차

각 버전의 x64 PC에서 개발 도구와 기존 앱 데이터가 없는 일반 계정을 준비한다. 검증 기록에는 운영체제 빌드, CPU, 메모리, 설치본 SHA-256, WebView2와 VC++ 사전 설치 상태, 관리자 승인 요청 여부를 남긴다. 승인이나 실행이 거부되면 해당 단계와 메시지를 기록한다.

1. 오프라인 ZIP의 SHA-256을 확인하고 전체 압축을 해제한다. 네트워크를 끊고 `Install-Windows.cmd`를 실행한다. 시작 메뉴에서 앱을 열어 모델 준비 상태를 확인한다.
2. 한글과 공백을 포함한 폴더에 `인증.rs`를 만들고 `fn verify_account() {}`를 저장한다. 앱의 폴더 선택 창으로 등록하고 심볼 및 그래프가 표시되는지 확인한다.
3. 제목이 ‘계정 보안’이고 내용이 ‘로그인 비밀번호를 재설정하는 방법’인 문서를 작성한다. 키워드·혼합·그래프 검색은 ‘계정 보안’, 의미 검색은 ‘How to reset my password?’로 해당 문서를 확인한다.
4. 읽기 전용에서 MCP 쓰기가 거부되는지 확인한다. 테스트 프로젝트에만 쓰기를 허용해 기억을 저장하고 작업을 시작·완료한다. 다른 일반 계정에서는 첫 계정의 파이프에 연결할 수 없어야 한다.
5. 로그인 시 앱 실행을 켜고 로그아웃한 뒤 다시 로그인한다. 트레이에서 창을 열고 닫은 뒤 MCP 조회가 유지되는지 확인한다. 자동 실행을 끄고 트레이 메뉴로 종료한 뒤 다음 로그인에서 자동 실행되지 않는지 확인한다.
6. 앱을 제거하고 데이터 폴더를 유지한다. 오프라인 재설치 후 문서, 작업 맥락 및 결과, 영한 검색을 다시 확인한다. 백업을 만들고 합성 문서를 변경한 뒤 복원해서 변경 전 내용이 돌아왔는지 확인한다.

## 미검증 항목

- Windows 10/11의 개발 도구 없는 일반 사용자 계정에서 오프라인 설치, 최초 실행, 한글 경로 등록, 모델 준비, 권한 제한, 자동 시작, 트레이, 재설치와 제거 후 데이터 유지 여부
- 다른 Mac의 Gatekeeper, 로그인 자동 시작과 설치 스크립트 전체 동작
- Cursor 편집기에서 직접 작업을 인계하고 동시 편집하는 흐름
- 실제 대형 프로젝트의 장시간 메모리, CPU 및 그래프 렌더링 비용과 모든 상세 인수 시나리오

[CI 구성](../.github/workflows/desktop.yml)에 두 운영체제의 빌드와 테스트, Windows 임시 환경 설치 및 제거 절차를 추가했다. Windows Server 러너에는 개발 도구 및 일부 런타임이 미리 설치돼 있다.
