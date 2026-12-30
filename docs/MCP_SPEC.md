# 로컬 MCP
stdio 클라이언트는 knowledge-mcp를 인자 없이 실행한다. HTTP는 127.0.0.1:8765/mcp에만 바인딩한다. 인증 실패, 브라우저 Origin, 허가되지 않은 쓰기를 거부한다. list_projects로 ID를 얻고 search_knowledge에 project_id와 query를 전달한다. start_task 반환 id를 finish_task에 사용한다.

## 에이전트에 요청할 수 있는 작업

0.1.2 빌드의 기본 읽기 전용에서는 43개 도구를 제공한다. 쓰기를 허용하면 18개가 추가되어 총 61개가 된다. 아래 예시는 클라이언트에서 자연어로 요청할 수 있다.

| 요청 예시 | 사용하는 도구 | 권한 |
| --- | --- | --- |
| 이 폴더에 적용되는 개발 규칙과 배포 절차를 찾아 줘 | `resolve_project`, `list_rules`, `list_skills`, `get_skill` | 읽기 |
| 비밀번호 재설정 방법이 나온 문서를 근거와 함께 찾아 줘 | `search_knowledge`, `get_document` | 읽기 |
| 로그인 함수를 바꾸면 어떤 코드가 영향을 받는지 알려 줘 | `search_symbols`, `get_callers`, `analyze_impact` | 읽기 |
| 어제 작업의 목적과 진행 상태를 요약해 줘 | `list_task_runs`, `get_task_context`, `get_task_run` | 읽기 |
| 검토할 내용을 할 일로 등록하고 막힌 부분을 이슈로 남겨 줘 | `create_todo`, `create_issue` | 쓰기 |
| 결정 사항을 기억에 저장하고 작업 결과를 기록해 줘 | `save_memory`, `finish_task` | 쓰기 |
| 이전 에이전트가 시작한 작업을 이어받아 줘 | `get_task_context`, `resume_task` | 쓰기 |

규칙·스킬·프롬프트의 등록과 수정은 앱에서 한다. 작업 인계는 앱에 저장한 맥락과 작업 이력을 공유한다. 모델의 비공개 대화 전체가 자동으로 공유되지는 않는다. 이 서버는 셸 명령 실행이나 원본 소스 파일 덮어쓰기 도구를 제공하지 않는다. 외부 AI 서비스로 연결하면 그 클라이언트가 가져온 정보가 서비스에 전달될 수 있으므로 필요한 프로젝트만 허용한다.

## 연결 절차

1. 앱에서 프로젝트를 등록한 다음 MCP 화면에서 접근 범위를 정한다. 처음에는 읽기 전용을 유지한다.
2. stdio는 앱의 클라이언트별 설정을 복사한다. 일반적으로 브리지 절대 경로를 command로 지정하고 args는 빈 배열로 둔다. macOS에서 Cursor CLI는 공백으로 명령을 나누므로 command에 `/usr/bin/env`를 지정하고 브리지 절대 경로를 args의 단일 항목으로 전달한다. 브리지가 앱을 찾을 수 있게 같은 설치 위치를 유지한다. stdio는 프로토콜 메시지만 출력한다.
3. HTTP를 쓸 경우 해당 화면의 로컬 URL과 Bearer 토큰을 클라이언트의 비밀 설정에 저장한다. 외부 호스트나 브라우저에서 직접 호출하지 않는다.
4. 초기화 후 tools/list로 현재 권한에서 사용할 수 있는 도구를 확인한다. list_projects의 결과는 items 배열이다. 프로젝트 이름이 중복되면 경로와 ID를 확인한다.

검색 도구 search_knowledge 인자 예시

```json
{"project_id":"<선택한 프로젝트 ID>","query":"로그인 오류 처리","mode":"hybrid"}
```

mode에는 keyword, semantic, hybrid, graph를 선택할 수 있다. graph에는 depth와 budget을 추가할 수 있다. 결과는 검색 근거이며 정확한 코드 동작은 원문을 확인한다.

작업을 기록하려면 해당 프로젝트의 쓰기를 허용한 뒤 클라이언트를 다시 연결한다. start_task에 project_id, title과 재시도에 사용할 고유한 request_key를 전달한다. 응답의 id로 get_task_run을 조회하고, finish_task에 project_id, id, body를 전달한다. 향후 세션은 resume_task로 이력을 불러온다. 연결을 해제할 때는 쓰기 권한도 함께 확인한다.
