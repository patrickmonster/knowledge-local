# 로컬 MCP
stdio 클라이언트는 knowledge-mcp를 인자 없이 실행한다. HTTP는 127.0.0.1:8765/mcp에만 바인딩한다. 인증 실패, 브라우저 Origin, 허가되지 않은 쓰기를 거부한다. list_projects로 ID를 얻고 search_knowledge에 project_id와 query를 전달한다. start_task 반환 id를 finish_task에 사용한다.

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
