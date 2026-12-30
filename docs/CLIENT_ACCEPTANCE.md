# MCP 클라이언트 연결과 작업 인계 검증

2026-12-30에 Apple Silicon macOS 26.5.1에서 Knowledge Local 0.1.1 번들을 검증했다. 세션 간 인계는 실제 Codex CLI의 로컬 app-server로 실행했다. Claude Code는 실제 CLI에서 HTTP 연결 상태를 확인했다.

| 클라이언트 | 연결 | 확인 결과 |
| --- | --- | --- |
| Codex CLI 0.180.0 | stdio | 도구 61개를 검색했다. 합성 프로젝트를 조회하고 기억을 저장한 뒤 작업을 시작했다. |
| Codex CLI 0.180.0 | Streamable HTTP | 별도의 app-server 프로세스에서 도구 61개를 검색했다. 시작한 작업의 목적과 합성 기억을 조회하고, 작업 ID를 유지하면서 작업 세션 ID를 갱신해 재개하고 완료했다. |
| Codex CLI 0.180.0 | 새 stdio 세션 | 작업 완료 상태와 결과 본문, 시작·재개·완료 이벤트를 복구했다. |
| Claude Code 2.1.358 | Streamable HTTP | `claude mcp list`에서 인증된 로컬 MCP 연결이 `Connected`로 표시됐다. 사용한 CLI의 MCP 하위 명령은 연결 관리와 상태 점검을 제공한다. Claude Code에서 직접 도구를 호출하거나 작업을 인계하는 시나리오는 미검증이다. |
| Cursor | 미검증 | 이 환경의 PATH와 기본 앱 설치 경로에서 실행 파일을 찾지 못했다. Cursor가 준비된 환경에서 앱이 생성한 로컬 MCP 설정으로 확인할 수 있다. |

## 재현

이미 빌드된 macOS 번들, Python 3, macOS `sandbox-exec`, PATH에 등록된 Codex CLI와 Claude Code가 필요하다. 로컬 TCP 8765 포트가 비어 있는 상태에서 저장소 루트의 다음 명령을 실행한다.

```sh
python3 scripts/smoke-clients.py
```

기본 번들 위치는 `target/release/bundle/macos/Knowledge Local.app`이다. 다른 위치의 기존 번들을 검사할 때는 `--bundle`로 앱 경로를 지정한다.

```sh
python3 scripts/smoke-clients.py --bundle "/path/to/Knowledge Local.app"
```

스크립트는 임시 사용자 디렉터리와 합성 프로젝트만 사용한다. 앱과 클라이언트 자식 프로세스에 루프백 IP와 로컬 Unix 소켓만 허용한다. Codex는 로컬 app-server로 도구 목록과 MCP 도구 호출을 실행한다. Claude Code는 MCP 관리 명령으로 연결 상태를 확인한다. 클라우드 모델 요청이나 로그인은 실행하지 않는다. 검증이 끝나면 자식 프로세스를 종료하고 임시 데이터를 삭제한다.
