# 프로세스 경계
React → Tauri dispatch → Host → Store / Engine / Embeddings. rmcp도 Host를 호출한다. 경로 등록은 네이티브 폴더 선택을 통과한다. MCP는 등록된 프로젝트만 대상으로 한다. stdio 브리지는 메인 프로세스에 연결하며 DB와 모델을 열지 않는다. macOS는 Unix 소켓, Windows는 Named Pipe를 사용한다.
