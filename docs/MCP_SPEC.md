# 로컬 MCP
stdio 클라이언트는 knowledge-mcp를 인자 없이 실행한다. HTTP는 127.0.0.1:8765/mcp에만 바인딩한다. 인증 실패, 브라우저 Origin, 연결한 프로젝트 범위를 벗어난 요청을 거부한다. list_projects로 ID를 얻고 search_knowledge에 project_id와 query를 전달한다. start_task 반환 id를 finish_task에 사용한다.

## 에이전트에 요청할 수 있는 작업

읽기 50개와 쓰기 45개, 총 95개 도구를 항상 제공한다. 별도의 읽기 전용 모드는 없다. 아래 예시는 클라이언트에서 자연어로 요청할 수 있다.

| 요청 예시 | 사용하는 도구 | 종류 |
| --- | --- | --- |
| 이 폴더에 적용되는 개발 규칙과 배포 절차를 찾아 줘 | `resolve_project`, `list_rules`, `list_skills`, `get_skill` | 읽기 |
| 비밀번호 재설정 방법이 나온 문서를 근거와 함께 찾아 줘 | `search_knowledge`, `get_document` | 읽기 |
| 로그인 함수를 바꾸면 어떤 코드가 영향을 받는지 알려 줘 | `search_symbols`, `get_callers`, `analyze_impact` | 읽기 |
| 어제 작업의 목적과 진행 상태를 요약해 줘 | `list_task_runs`, `get_task_context`, `get_task_run` | 읽기 |
| 검토할 내용을 할 일로 등록하고 막힌 부분을 이슈로 남겨 줘 | `create_todo`, `create_issue` | 쓰기 |
| 결정 사항을 기억에 저장하고 작업 결과를 기록해 줘 | `save_memory`, `finish_task` | 쓰기 |
| 내가 만든 메뉴의 항목을 찾아 줘 | `list_menus`, `list_documents`, `get_document` | 읽기 |
| 이 JSON 파일을 빈 프로젝트에 가져와 줘 | `list_projects`, `import_project` | 쓰기 |
| 이전 에이전트가 시작한 작업을 이어받아 줘 | `get_task_context`, `resume_task` | 쓰기 |

문서, 메뉴, 규칙, 스킬, 프롬프트, 기억, 할 일, 이슈, 기술 결정, 작업 이력, 프로젝트는 에이전트도 수정하고 삭제할 수 있다. 문서 삭제는 휴지통으로 이동하며 `purge_document`만 영구 삭제한다. 프로젝트 삭제는 데이터베이스를 백업한 뒤 앱의 기록만 지우고 원본 폴더는 남긴다. 코드 그래프와 심볼은 원본 파일에서 만든 결과라 직접 수정하지 않는다. 앱 설정, 백업, MCP 프로젝트 범위, OAuth 클라이언트와 승인은 앱에서만 바꾼다. 작업 인계는 앱에 저장한 맥락과 작업 이력을 공유한다. 모델의 비공개 대화 전체가 자동으로 공유되지는 않는다. 이 서버는 셸 명령 실행이나 원본 소스 파일 덮어쓰기 도구를 제공하지 않는다. 외부 AI 서비스로 연결하면 그 클라이언트가 가져온 정보가 서비스에 전달될 수 있으므로 필요한 프로젝트만 허용한다.

## 연결 절차

1. 앱에서 프로젝트를 등록한 다음 MCP 화면에서 접근 범위를 정한다. 연결한 클라이언트는 그 범위에서 작성·수정·삭제까지 할 수 있다.
2. stdio는 앱의 클라이언트별 설정을 복사한다. 일반적으로 브리지 절대 경로를 command로 지정하고 args는 빈 배열로 둔다. macOS에서 Cursor CLI는 공백으로 명령을 나누므로 command에 `/usr/bin/env`를 지정하고 브리지 절대 경로를 args의 단일 항목으로 전달한다. 브리지가 앱을 찾을 수 있게 같은 설치 위치를 유지한다. stdio는 프로토콜 메시지만 출력한다.
3. HTTP를 쓸 경우 해당 화면의 로컬 URL과 Bearer 토큰을 클라이언트의 비밀 설정에 저장한다. 외부 호스트나 브라우저에서 직접 호출하지 않는다.
4. 초기화 후 tools/list로 사용할 수 있는 도구를 확인한다. list_projects의 결과는 items 배열이다. 프로젝트 이름이 중복되면 경로와 ID를 확인한다.

검색 도구 search_knowledge 인자 예시

```json
{"project_id":"<선택한 프로젝트 ID>","query":"로그인 오류 처리","mode":"hybrid"}
```

mode에는 keyword, semantic, hybrid, graph를 선택할 수 있다. graph에는 depth와 budget을 추가할 수 있다. 결과는 검색 근거이며 정확한 코드 동작은 원문을 확인한다.

작업을 기록하려면 start_task에 project_id, title과 재시도에 사용할 고유한 request_key를 전달한다. 응답의 id로 get_task_run을 조회하고, finish_task에 project_id, id, body를 전달한다. 향후 세션은 resume_task로 이력을 불러온다. 

## OAuth 연결 (Gemini 웹·앱)

Gemini 웹·앱은 Google 서버에서 접속하므로 127.0.0.1에 직접 연결할 수 없다. 서버는 계속 127.0.0.1:8765에만 바인딩하며, 사용자가 실행한 HTTPS 터널을 통해 공개한다.

1. 터널을 실행한다. 예: `cloudflared tunnel --url http://127.0.0.1:8765`. Host 헤더를 바꾸지 않아야 한다. 임시 터널은 실행할 때마다 주소가 바뀐다.
2. 앱의 MCP 연결 화면에서 공개 주소(`https://호스트`)를 저장한다. 주소를 바꾸면 발급한 토큰을 모두 폐기한다.
3. Gemini의 커넥터 화면에 `<공개 주소>/mcp`를 입력한다. 화면에 표시되는 리디렉션 URI를 복사해 앱에서 클라이언트를 만들고, 클라이언트 ID와 비밀번호를 Gemini에 입력한다. 동적 클라이언트 등록은 지원하지 않는다.
4. 브라우저에 확인 코드가 나타나면 앱의 승인 창에서 코드가 같은지 확인하고 승인한다. 창을 닫아 둔 경우 트레이에서 앱을 연다.

공개 주소로 온 요청은 승인한 OAuth 토큰만 허용하고 로컬 고정 토큰은 거부한다. 접근 토큰은 1시간, 갱신 토큰은 90일 유효하다. 클라이언트를 삭제하면 토큰도 폐기된다. 프로젝트 범위 설정은 OAuth 연결에도 적용된다.
