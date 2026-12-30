# Knowledge Local 데스크톱 화면

React와 TypeScript로 데스크톱 화면을 구성하고, Tauri의 공통 `dispatch` 명령으로만 SQLite 저장소와 색인 엔진을 호출한다. 문서 초안과 편집 상태는 화면에서 관리하며 저장된 문서, 앱 설정, 프로젝트 목록은 네이티브 저장소에서 가져온다.

## 검사

Node.js 24 환경에서 저장소 루트 기준으로 실행한다.

```sh
npm ci --prefix apps/desktop
npm run typecheck --prefix apps/desktop
npm run lint --prefix apps/desktop
npm run test --prefix apps/desktop
npm run build --prefix apps/desktop
```

UI 통합 검사는 테스트 전용 IPC 응답으로 문서 텍스트 편집, 검색, 휴지통과 화면 설정을 검증한다. 브라우저가 설치되지 않았다면 `npx playwright install chromium`을 `apps/desktop`에서 실행하거나 `PLAYWRIGHT_CHROMIUM_EXECUTABLE`에 설치된 브라우저의 실행 파일 경로를 지정한다.

```sh
npm run test:ui --prefix apps/desktop
```

## MCP 구성 형식

클라이언트별 설정 복사는 Codex의 TOML과 Claude Code 및 Cursor의 JSON 형식을 사용한다. HTTP 미리 보기에는 토큰을 가리고 복사 버튼에만 실제 값을 포함한다.

- [Codex 설정 참조](https://learn.chatgpt.com/docs/config-file/config-reference)
- [Claude Code MCP 구성](https://code.claude.com/docs/en/mcp)
- [Cursor MCP 구성](https://cursor.com/guides/coding-agent-mcp)
