# 로컬 MCP
stdio 클라이언트는 knowledge-mcp를 인자 없이 실행한다. HTTP는 127.0.0.1:8765/mcp에만 바인딩한다. 인증 실패, 브라우저 Origin, 연결한 프로젝트 범위를 벗어난 요청을 거부한다. list_projects로 ID를 얻고 search_knowledge에 project_id와 query를 전달한다. start_task 반환 id를 finish_task에 사용한다.

## 에이전트에 요청할 수 있는 작업

연결된 MCP 클라이언트는 허용된 프로젝트 범위에서 읽기와 쓰기를 모두 사용할 수 있다. 현재 도구와 입력 스키마는 `tools/list`로 조회한다. 아래 예시는 클라이언트에서 자연어로 요청할 수 있다.

| 요청 예시 | 사용하는 도구 | 종류 |
| --- | --- | --- |
| 이 폴더에 적용되는 개발 규칙과 배포 절차를 찾아 줘 | `resolve_project`, `list_rules`, `list_skills`, `get_skill` | 읽기 |
| 비밀번호 재설정 방법이 나온 문서를 근거와 함께 찾아 줘 | `search_knowledge`, `get_document` | 읽기 |
| 로그인 함수를 바꾸면 어떤 코드가 영향을 받는지 알려 줘 | `search_symbols`, `get_callers`, `analyze_impact` | 읽기 |
| 어제 작업의 목적과 진행 상태를 요약해 줘 | `list_task_runs`, `get_task_context`, `get_task_run` | 읽기 |
| 검토할 내용을 할 일로 등록하고 막힌 부분을 이슈로 남겨 줘 | `create_todo`, `create_issue` | 쓰기 |
| 결정 사항을 기억에 저장하고 작업 결과를 기록해 줘 | `save_memory`, `finish_task` | 쓰기 |
| 원하는 동작에 맞춰 입력 도구와 관리 화면을 제안하고 확인 후 내 메뉴에 추가해 줘 | `list_menus`, `create_menu` | 읽기·쓰기 |
| 내가 만든 메뉴의 항목을 찾아 줘 | `list_menus`, `list_documents`, `get_document` | 읽기 |
| 이 JSON 또는 Markdown ZIP을 미리 확인한 뒤 프로젝트에 가져와 줘 | `list_projects`, `import_project` | 쓰기 |
| 이전 에이전트가 시작한 작업을 이어받아 줘 | `get_task_context`, `resume_task` | 쓰기 |

문서, 메뉴, 규칙, 스킬, 프롬프트, 기억, 할 일, 이슈, 기술 결정, 작업 이력, 프로젝트는 에이전트도 수정하고 삭제할 수 있다. 문서 삭제는 휴지통으로 이동하며 `purge_document`만 영구 삭제한다. 프로젝트 삭제는 데이터베이스를 백업한 뒤 앱의 기록만 지우고 원본 폴더는 남긴다. 코드 그래프와 심볼은 원본 파일에서 만든 결과라 직접 수정하지 않는다. 앱 설정, 백업, MCP 프로젝트 범위, OAuth 클라이언트와 승인은 앱에서만 바꾼다. 작업 인계는 앱에 저장한 맥락과 작업 이력을 공유한다. 모델의 비공개 대화 전체가 자동으로 공유되지는 않는다. 이 서버는 셸 명령 실행이나 원본 소스 파일 덮어쓰기 도구를 제공하지 않는다. 외부 AI 서비스로 연결하면 그 클라이언트가 가져온 정보가 서비스에 전달될 수 있으므로 필요한 프로젝트만 허용한다.

## 내 메뉴 구성

화면을 요청받으면 어떤 동작으로 무엇을 기록할지, 한 건의 기준과 나중에 찾을 값을 먼저 파악한다. `list_menus`로 기존 구성을 확인하고 사용자에게 바로 쓸 수 있는 안을 제시한다. 결과가 달라지는 질문만 추천 답변과 함께 하나씩 묻는다.

- `layout`은 기존 문서 목록인 `list`, 비교용 `table`, 개별 요약용 `cards`, 첫 번째 선택 필드의 순서를 표시하는 `progress`, 가로 일정 `gantt`, 월간 일정 `calendar` 중에서 정한다.
- `create_menu`와 `update_menu`의 `layout`과 `layoutConfig`는 기본 보기, `views`는 추가 보기별 설정이다. 예를 들어 `{"layout":"gantt","layoutConfig":{"titleField":"작업명","startField":"시작일","endField":"종료일","subtitleField":"브랜치","statusField":"상태","colors":{"완료":"#10B981"},"defaultZoom":"day","editable":true},"views":{"table":{},"calendar":{"startField":"시작일","endField":"종료일"}}}`로 같은 항목을 세 가지 방식으로 표시한다. 일정에는 별도 실행 도구가 필요 없다. 날짜는 YYYY-MM-DD이고 종료일을 포함한다. 종료일이 없으면 하루 일정이다. `defaultZoom`은 `day`, `week`, `month`를 지원한다.
- 설정은 필드의 저장 키를 사용한다. `filterField`와 `filterValue`는 부분 일치 필터, `sortField`와 `descending`은 정렬, `groupField`는 그룹에 사용한다. 간트의 `assigneeField`, `progressField`, `milestoneField`, `parentField`, `dependencyField`, `todoField`, `taskField`는 각각 담당자, 진행률(0~100), 마일스톤 여부, 상위 문서 ID 또는 작업명, 쉼표로 나눈 선행 문서 ID 또는 작업명, 할 일 ID, 작업 이력 ID다.
- 설정 객체를 전달하면 해당 객체 전체가 교체되므로 먼저 `list_menus`로 읽고 변경할 값만 수정해 전달한다. `views`를 생략하고 기본 레이아웃만 변경하면 이전 보기도 남는다. 기존 문서의 종류나 필드 키는 그대로 유지한다.
- 표·카드·단계형은 첫 필드를 제목으로 새 기록을 추가한다. `fields`의 각 필드에는 이름과 유형을 지정한다. `barcode`는 내장 스캐너를 호출해 읽은 값을 문자열로 저장한다. 같은 값을 다시 추가하면 별도 기록이 생긴다.
- 필드의 `name`은 문서 본문, HTML 배치, 계산 도구에서 공유하는 저장 키다. 기존 필드의 표시 이름을 변경할 때는 `name`을 유지하고 `label`만 바꾼다. 예를 들어 `{"name":"수량","label":"입고 수량","type":"number"}`는 기존 수량 값을 그대로 보여 준다.
- `html`은 입력 도구를 배치하는 선택 설정이다. `section`, `div`, `h2`, `h3`, `p`, `span`, `strong`, `small`, `br`, `hr`과 `<menu-field name="필드 이름"></menu-field>`를 조합한다. `div`에 `data-columns="2"` 또는 `"3"`을 지정할 수 있다. 빠진 필드는 마지막에 자동으로 붙는다. 스크립트, 이벤트 속성과 외부 라이브러리 주소는 실행하지 않는다. `template`은 각 기록의 Markdown 본문이다.

- 추가 기능은 `tool`에 동작 버튼 이름 `label`, 버전을 고정한 공개 npm 패키지 배열 `packages`(1~4개), 비동기 JavaScript 함수 본문 `code`를 지정한다. 표·카드·단계형 화면에 필드가 하나 이상 필요하다. `update_menu`에서 `tool`을 생략하면 유지하고 `{}`를 보내면 제거한다.
- `libs[패키지명]`은 ES 모듈이며 기본 내보내기는 `.default`로 읽는다. `fields`는 현재 입력값, `rows`는 현재 화면의 앞 100건까지를 필드 이름으로 읽는 문자열 객체 배열이다. 결과는 입력값 변경 `fields`, 안내문 `message`, 독립 SVG 이미지 `svg` 중 필요한 값만 반환한다. 변경한 입력값은 사용자가 기록을 추가할 때 저장된다. 별도 import, DOM, 네트워크, Node.js, 타이머가 필요 없는 패키지를 선택한다.

예를 들어 단가와 수량을 입력받아 합계 필드를 채우는 메뉴에는 다음 동작을 넣을 수 있다.

```json
{
  "tool": {
    "label": "합계 계산",
    "packages": ["decimal.js@10.5.0"],
    "code": "const Decimal = libs['decimal.js'].default; return { fields: { 합계: new Decimal(fields.단가 || 0).times(fields.수량 || 0).toString() } };"
  }
}
```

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

작업을 기록하려면 start_task에 project_id, title과 재시도에 사용할 고유한 request_key를 전달한다. 응답의 id로 get_task_run을 조회하고, finish_task에 project_id, id, body를 전달한다. 할 일에 연결하거나 인계한 작업은 응답의 `session_id`를 이후 변경 요청에 포함한다. 실행 중인 작업을 인계할 때는 `resume_task`에 현재 `takeover_session_id`를 명시하고 반환된 새 세션 ID를 사용한다.

- `heartbeat_task`로 점유를 갱신하고 `link_task_todo`로 할 일 연결을 변경한다. `refresh_task_context`는 시작 당시 맥락을 보존한다. `cleanup_stale_task_runs`의 대상은 적용 전 확인할 수 있다. 미리 본 ID를 `expected_task_ids`로 보내면 대상이 바뀐 경우 정리를 중단한다. `list_todos`에서 `status=completed`와 `resolution=dropped`를 조합하면 폐기한 항목과 사유를 조회할 수 있다.
- `finish_task`는 결과와 문서, PR 목록을 함께 기록한다. 같은 요청을 재시도할 때는 입력을 유지한다. `record_context_feedback`은 사용한 출처와 잘못된 출처, 누락 지식을 받는다. 검색어 기록 동의 후 시작한 작업이 완료되면 최초 맥락에 있던 `used_sources` 중 현재도 같은 버전의 활성 문서를 `retrieval_dataset` 평가 표본으로 사용한다.
- `resolve_project`는 활성 규칙과 호출 가능한 프롬프트 요약을 제공한다. `get_task_prompt`는 ID, 이름, 자연어 요청 중 하나와 선택적인 `arguments`를 받는다. 여러 후보나 필수 인자 누락을 확인한 뒤 사용한다.
- `issue_kind=question`인 질의가 해결되고 답변이 있으면 지식 문서가 자동으로 생성된다. `edit_issue_message`로 답변을 고치면 같은 문서에 반영된다. `follow_up_issue`는 후속 질문을 추가한다.
- `search_knowledge`의 기본 응답은 기존 목록이다. `diagnostics: true` 또는 `graph: true`를 지정하면 요청·실행 모드와 결과를 묶어 반환한다. `search_across_projects`는 허용된 프로젝트 중 `project_ids`로 대상을 제한한다. `set_search_thresholds`의 `min_score`는 0~2 사이의 값이며 개별 검색에서 더 높은 하한을 지정할 수 있다. 미색인 청크 수와 하한 미달 제외 건수는 각각 `unindexed_chunks`와 `score_excluded`에 표시된다.
- `review_document`에 문서 ID, 버전, `outcome`과 사유를 전달한다. `link_documents`의 관계는 `related`, `cites`, `implements`, `supersedes` 중 하나다. `list_attachments`와 `upload_attachment`는 `owner_kind`와 `owner_id`로 문서나 이슈를 지정한다.

## 프로젝트 연결과 이전

- `add_project_repository`와 `remove_project_repository`의 `repository`에는 SSH 또는 HTTPS 주소를 사용한다. `resolve_project`는 등록 폴더와 추가 주소를 검사한다.
- `request_project_upstream`과 `remove_project_upstream`에는 현재 `project_id`와 참조할 `upstream_id`를 전달한다. 단일 사용자 앱에서 요청은 즉시 적용된다. `list_project_upstreams`로 연결을 확인하고 `create_upstream_issue`에 두 ID, `title`, `body`를 보내 질의를 등록한다.
- `start_task` 또는 `get_task_context`에 선택적으로 `related_project_ids`를 지정한다. 상위 프로젝트의 `upstream_sources`에는 활성 아키텍처·명세·설계·정책 문서와 `공통설계`·`공통정책`·`shared-design`·`shared-policy` 태그가 붙은 공통 자료를 검색어에 관계없이 우선 배치한다. 대체된 문서와 이력은 제외한다. 상위 자료는 읽기 전용으로 참고하고, 다른 프로젝트의 `related_sources`는 추가 근거로 사용한다. 프로젝트 하나만 허용한 MCP 연결에서는 해당 프로젝트만 조회할 수 있다.
- `import_project`에 `project_id`와 `path`(절대 경로)를 지정한다. 기본 대상은 빈 프로젝트다. 기존 프로젝트는 `merge: true`를 추가하고 `preview: true`로 먼저 건수를 조회한다. 같은 파일에 `preview: false`를 지정하면 실제로 저장한다. JSON과 압축을 푼 export.json 크기는 각각 128 MiB까지다.
- 앱에서 GitHub를 연결한 뒤 `import_github_issues`로 `page`(1부터, 페이지당 100개)를 가져오고 `check_task_deployments`로 PR 상태를 갱신한다.
- `get_usage_stats`의 `days`는 1~365일이며 기본값은 30일이다.

## OAuth 연결 (Gemini 웹·앱)

Gemini 웹·앱은 Google 서버에서 접속하므로 127.0.0.1에 직접 연결할 수 없다. 서버는 계속 127.0.0.1:8765에만 바인딩하며, 사용자가 실행한 HTTPS 터널을 통해 공개한다.

1. 터널을 실행한다. 예: `cloudflared tunnel --url http://127.0.0.1:8765`. Host 헤더를 바꾸지 않아야 한다. 임시 터널은 실행할 때마다 주소가 바뀐다.
2. 앱의 MCP 연결 화면에서 공개 주소(`https://호스트`)를 저장한다. 주소를 바꾸면 발급한 토큰을 모두 폐기한다.
3. Gemini의 커넥터 화면에 `<공개 주소>/mcp`를 입력한다. 화면에 표시되는 리디렉션 URI를 복사해 앱에서 클라이언트를 만들고, 클라이언트 ID와 비밀번호를 Gemini에 입력한다. 동적 클라이언트 등록은 지원하지 않는다.
4. 브라우저에 확인 코드가 나타나면 앱의 승인 창에서 코드가 같은지 확인하고 승인한다. 창을 닫아 둔 경우 트레이에서 앱을 연다.

공개 주소로 온 요청은 승인한 OAuth 토큰만 허용하고 로컬 고정 토큰은 거부한다. 접근 토큰은 1시간, 갱신 토큰은 90일 유효하다. 클라이언트를 삭제하면 토큰도 폐기된다. 프로젝트 범위 설정은 OAuth 연결에도 적용된다.
