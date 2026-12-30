# 로컬 코드 및 문서 색인

`Engine::open`은 앱 데이터 폴더의 `engine.sqlite3`을 열고, `Engine::call`은 승인된 프로젝트 ID를 기준으로 동작한다. 파일 해시가 달라진 소스와 문서만 재파싱한다. 새 청크, 검색 색인, 삭제 사항은 SQLite 트랜잭션 하나로 반영한다. 그래프는 색인 데이터에서 메모리로 구성하고 현재 프로젝트의 결과를 재사용한다.

- Tree-sitter 구문 분석 대상은 Rust, Go, JavaScript/JSX, TypeScript/TSX, Python, Java, C#, C, C++, SQL이다. 다른 지원 텍스트 형식은 원문을 검색한다.
- Java와 C#은 패키지·네임스페이스, 타입, 메서드, 생성자, 필드와 속성에서 심볼을 추출한다. 프로젝트 내부의 가져오기, 상속·구현 관계와 매개변수·지역 변수·필드 선언에서 확인한 수신자 타입을 호출 탐색에 사용한다. 인수 개수와 범위로도 구분하기 어려운 오버로드, 외부 라이브러리, 동적 디스패치 대상은 미해결 관계로 남는다.
- C/C++은 네임스페이스, 타입, 함수와 원형, 전처리 정의, 프로젝트 내부 헤더 및 호출 관계를 분석한다. 공용 `.h` 헤더는 C++ 문법으로 분석한다. 전처리 분기와 매크로는 소스 수준에서 읽으며 빌드 플래그, 링크 구성 및 템플릿 인스턴스는 컴파일러의 분석 영역이다.
- SQL은 테이블·뷰·열·루틴 선언과 정적으로 식별한 읽기·쓰기·스키마 변경 대상을 연결한다. 동적 SQL, 배포 시의 기본 스키마, 프로시저 내부의 문자열 본문은 해당 데이터베이스의 실행 환경에 따라 달라질 수 있다.
- 문서는 Markdown 제목 단위로, 코드는 선언과 함수 본문 기준으로 분할한다. PDF는 텍스트 레이어의 페이지, DOCX는 본문의 문단, XLSX는 시트와 행을 검색한다. XLSX는 수식의 캐시 값이 있는 경우 그 값을 읽는다.
- 호출, 가져오기, 문서 참조를 그래프에 연결한다. 동적 호출과 구분하기 어려운 참조는 근거 및 신뢰도가 붙은 미해결 관계로 표시된다.
- Graphify의 NetworkX node-link JSON을 가져올 수 있다. 정적 분석과 일치하는 노드 및 관계는 합치고 양쪽 근거를 유지한다. 가져온 관계의 신뢰도와 원본 출처는 유지한다. [Graphify 형식](https://github.com/Graphify-Labs/graphify/blob/v8/docs/how-it-works.md#the-graph-format)
- GraphRAG는 키워드 결과와 호출자가 넘긴 혼합 검색 후보에서 출발한다. 탐색 깊이, 최대 노드 수와 본문 토큰 예산을 제한한다. 반환값의 `graph_path`와 `graph_edges`에서 관계 근거를, `source`에서 경로·줄·문서 ID·개정 번호와 지원 형식별 원문 위치를 확인할 수 있다.
- 경로 탐색은 승인한 폴더의 파일 핸들 안에서 수행한다. 앱 데이터, 링크, 하드링크, 빌드 결과, 일반적인 비밀 파일명과 일부 알려진 키 형식을 제외한다. `.gitignore`, `.ignore`, `.knowledgeignore`와 색인 요청의 `exclude` 패턴을 적용한다.
- 문서 형식별 입력 및 해제 크기 제한을 적용한다. PDF는 페이지당 4 MiB, DOCX/XLSX는 XML 항목당 12 MiB를 해제한다. 손상된 문서는 개별 실패로 기록하며, 다음 색인 때 입력 내용이 바뀌면 재시도한다.

| 작업 | 주요 입력 | 반환값 |
| --- | --- | --- |
| `index_project` | `project_id`, 승인된 `path`, `documents?`, `exclude?` | 색인 파일·심볼·노드·간선 건수와 증분 통계 |
| `get_index_status` | `project_id` | 최근 색인 통계, 최초 색인 전이면 `null` |
| `search_code`, `search_index` | `project_id`, `query`, `limit?` | 출처와 점수가 있는 검색 결과 |
| `list_chunks` | `project_id`, `scope?`, `offset?`, `limit?` | 임베딩 처리와 원문 확인에 사용하는 청크 |
| `get_graph` | `project_id`, `node_id?`, `query?`, `depth?`, `limit?` | 부분 그래프의 노드와 간선 |
| `analyze_impact` | `project_id`, `node_id`, `depth?`, `limit?` | 역방향 의존 노드와 탐색 경로 |
| `find_path` | `project_id`, `source`, `target`, `directed?` | 두 노드 사이 경로와 관계 근거 |
| `graph_search` | `project_id`, `query`, `seeds?`, `budget?`, `depth?`, `max_nodes?`, `limit?` | 그래프 근거가 붙은 결과 배열 |
| `import_graphify` | `project_id`, 승인된 프로젝트 내부의 `path` | 가져온 노드와 간선 건수 |

단위 검사는 `cargo test -p knowledge-engine`으로 실행한다.
