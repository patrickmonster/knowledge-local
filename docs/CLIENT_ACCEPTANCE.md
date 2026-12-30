# MCP 클라이언트 연결과 작업 인계 검증

2026-12-30에 Apple Silicon macOS 26.5.1에서 GitHub Actions에서 받은 Knowledge Local 0.1.2(커밋 `c4f0967`)의 DMG를 마운트해 실행했다. Codex CLI와 Claude Code가 한 작업을 이어서 처리하고 Cursor CLI가 두 전송 방식에서 도구를 찾는지 확인했다.

| 클라이언트 | 연결 | 확인 결과 |
| --- | --- | --- |
| Codex CLI 0.180.0 | stdio | 도구 94개를 검색했다. 합성 프로젝트를 조회하고 기억을 저장한 뒤 작업을 시작했다. |
| Codex CLI 0.180.0 | Streamable HTTP | 별도의 app-server 프로세스에서 도구 94개를 검색했다. 시작한 작업의 목적과 합성 기억을 조회하고, 작업 ID를 유지하면서 Claude Code가 작업 세션 ID를 갱신한 것을 확인한 뒤 완료했다. |
| Codex CLI 0.180.0 | 새 stdio 세션 | 작업 완료 상태와 결과 본문, 시작·재개·완료 이벤트를 복구했다. |
| Claude Code 2.1.358 | Streamable HTTP | `claude mcp list`에서 인증된 로컬 MCP 연결이 `Connected`로 표시됐다. Codex가 시작한 작업의 ID를 전달해 실제 Claude Code에서 `resume_task`를 호출했다. |
| Cursor CLI 2026.12.29-c9d2c23 | stdio 및 Streamable HTTP | `mcp list-tools knowledge_local`로 각각 94개 도구와 인계 명령을 확인했다. Cursor 편집기 내 대화와 쓰기 호출은 검사하지 않았다. |

별도 프로필에서 읽기 전용 도구 50개를 확인했다. `create_document` 직접 호출이 거부됐고 DB에도 문서가 생성되지 않았다. 쓰기를 허용한 프로필에서는 94개 도구가 표시되고 같은 호출로 문서가 생성됐다.

## 재현

이미 빌드된 macOS 번들, Python 3, macOS `sandbox-exec`, PATH에 등록된 Codex CLI와 Claude Code가 필요하다. 로컬 TCP 8765 포트가 비어 있는 상태에서 저장소 루트의 다음 명령을 실행한다.

```sh
python3 scripts/smoke-clients.py
```

기본 번들 위치는 `target/release/bundle/macos/Knowledge Local.app`이다. 다른 위치의 기존 번들을 검사할 때는 `--bundle`로 앱 경로를 지정한다.

```sh
python3 scripts/smoke-clients.py --bundle "/path/to/Knowledge Local.app" --cursor /path/to/cursor-agent
```

스크립트는 임시 사용자 디렉터리와 합성 프로젝트만 사용한다. 앱과 클라이언트 자식 프로세스에 루프백 IP와 로컬 Unix 소켓만 허용한다. Codex는 로컬 app-server로 도구 목록과 MCP 도구 호출을 실행한다. Claude Code에는 임시 로컬 HTTP 서버에서 고정된 모델 응답으로 `resume_task` 선택을 지시한다. 도구 실행과 세션 변경은 실제 클라이언트와 앱이 처리한다. 클라우드 모델 추론과 로그인은 수행하지 않는다. `--cursor`를 생략하면 Cursor 검사는 건너뛴다. 검증이 끝나면 자식 프로세스를 종료하고 임시 데이터를 삭제한다.
