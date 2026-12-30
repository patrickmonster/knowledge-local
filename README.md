# Knowledge Local

프로젝트 폴더의 문서와 소스 코드를 한 곳에서 검색하고, 여러 AI 클라이언트가 MCP를 통해 작업 기록을 이어 쓰는 로컬 데스크톱 앱입니다. 한국어와 영어를 지원합니다.

## 설치와 첫 실행

[최신 릴리스](https://github.com/patrickmonster/knowledge-local/releases/latest)에서 운영체제에 맞는 일반 설치 파일과 `SHA256SUMS`를 받습니다. `main`에 PR이 병합되면 Mac과 Windows 빌드 및 오프라인 인수 검사를 통과한 뒤 자동으로 게시됩니다. [자동 빌드 안내](docs/WINDOWS_BUILD.md)를 참고하세요.

| 대상 | 일반 설치 파일 | 오프라인 설치 |
| --- | --- | --- |
| Apple Silicon Mac | `Knowledge-Local-arm64.dmg`를 열고 `Knowledge Local` 앱을 `Applications`(응용 프로그램) 아이콘으로 드래그 | `Install-macOS.command` 실행 후 같은 방법으로 앱을 드래그 |
| Windows 10/11 x64 | `Knowledge-Setup-x64.exe` 실행 | `Install-Windows.cmd` 실행 |

대용량 모델이 포함된 오프라인 ZIP은 별도로 준비하는 파일입니다. 오프라인 설치는 `Knowledge-Offline-macOS-Windows.zip`을 **전체 압축 해제**한 뒤 앱을 완전히 종료하고 해당 운영체제의 스크립트를 실행합니다. 이 설치본에는 두 플랫폼 설치 파일, BGE-M3 모델, Windows WebView2와 Visual C++ 런타임이 들어 있습니다. 기존 모델 파일은 교체됩니다. Windows 런타임 설치에 관리자 승인이 필요할 수 있습니다.

일반 설치본에는 대용량 모델이 없습니다. 문서 관리와 키워드 검색은 바로 사용할 수 있습니다. 의미 검색은 설정에서 **모델 다운로드**를 눌러 [BGE-M3 고정 버전](https://huggingface.co/BAAI/bge-m3/tree/5617a9f61b028005a4858fdac845db406aefb181/onnx)을 한 번 받은 후 사용합니다. Windows에 [Visual C++ x64 런타임](https://learn.microsoft.com/en-us/cpp/windows/latest-supported-vc-redist)이나 WebView2가 없다면 오프라인 설치본을 권장합니다.

현재 macOS 빌드는 로컬 서명이며 Apple 공증을 받지 않았습니다. Windows 설치본은 서명되지 않았습니다. 처음 실행할 때 Gatekeeper나 SmartScreen 경고가 나타날 수 있습니다. 출처가 불분명하거나 SHA-256이 일치하지 않는 파일은 실행하지 마세요. Windows Server에서 설치와 실행, 제거를 검증했습니다. 개발 도구가 없는 Windows 10/11 일반 계정에서의 확인은 남아 있습니다. [검증 기록](docs/TEST_PLAN.md)을 참고하세요.

1. 앱을 열고 프로젝트 추가에서 로컬 폴더를 선택합니다. 색인이 끝나면 검색과 그래프에서 파일과 심볼을 탐색합니다.
2. 문서를 만들고 태그와 링크를 추가합니다. 버전 이력과 휴지통에서 이전 내용을 복원할 수 있습니다.
3. 프로젝트 개요에서 품질 보고서를 열어 중복, 유사 문서와 끊어진 링크 등을 점검합니다. 설정에서 CPU와 메모리 사용량에 맞춰 [성능 모드](docs/EMBEDDING.md)를 선택합니다.
4. 규칙, 스킬, 프롬프트, 기억과 작업 이력을 프로젝트별로 기록합니다.
5. MCP 화면에서 연결할 프로젝트 범위를 확인하고 클라이언트 설정을 복사합니다. 연결한 클라이언트는 항상 저장 지식을 읽고, 작성·수정·삭제할 수 있습니다. 외부 AI 클라이언트가 읽은 내용은 해당 서비스로 전달될 수 있습니다.
6. 사이드바의 **내 메뉴**에서 `+`를 눌러 메뉴를 추가합니다. 이름, 아이콘, 입력 필드(텍스트·숫자·날짜·선택·체크박스), 본문 템플릿을 정합니다. 메뉴 정의는 모든 프로젝트에 공통이고 항목은 프로젝트별 지식 문서로 저장되어 검색, 버전 이력, MCP(`list_menus`)에서 함께 쓰입니다. 메뉴 정의는 백업에 포함되지만 프로젝트 내보내기 파일에는 포함되지 않습니다.
7. Gemini 웹·앱처럼 OAuth를 쓰는 서비스는 MCP 화면의 **OAuth 연결**에서 설정합니다. 공개 HTTPS 터널이 필요합니다. [연결 방법](docs/MCP_SPEC.md)을 참고하세요.
8. 창을 닫으면 트레이에 남습니다. 앱을 완전히 종료하려면 트레이 메뉴에서 종료를 선택합니다.

## 앱 업데이트

**0.1.x 사용자는 [최신 릴리스](https://github.com/patrickmonster/knowledge-local/releases/latest)에서 한 번 직접 설치하세요.** Mac은 DMG 안의 앱을 응용 프로그램 폴더에 복사하고, Windows는 기존 설치 위치에 EXE를 실행합니다. 기존 앱과 연결된 MCP 클라이언트를 먼저 종료하세요.

설치된 0.2.x 앱은 시작할 때와 6시간마다 GitHub에서 새 버전을 확인합니다. 새 버전이 있으면 사이드바에서 **새 버전**을 누르세요. 작업을 저장한 다음 **설정 → 앱 업데이트 → 설치 후 재시작**을 승인하면 앱이 파일을 내려받고 서명과 버전을 검증한 뒤 설치합니다. 트레이에서 실행 중이던 앱은 재시작 후 트레이에 남을 수 있습니다.

**자동으로 업데이트 확인**을 끄면 이 기기에서는 **업데이트 확인**을 누를 때만 조회합니다. 오프라인에서도 기존 앱을 계속 사용할 수 있습니다. 업데이트에 실패하면 최신 설치 파일을 직접 사용하세요.

## 데이터와 백업

- macOS의 저장 경로는 `~/Library/Application Support/Knowledge Local`입니다.
- Windows의 저장 경로는 `%LOCALAPPDATA%\Knowledge Local`입니다.
- 설정에서 백업과 복원을 수행합니다. 프로젝트를 이동하려면 JSON 내보내기와 가져오기를 사용합니다. 원본 소스 폴더는 별도로 보관합니다. 백업과 내보낸 파일은 평문이므로 접근 권한을 관리합니다.
- 로컬 HTTP 주소는 `http://127.0.0.1:8765/mcp`입니다. 토큰을 저장소에 올리지 마세요. [MCP 연결](docs/MCP_SPEC.md)과 [보안](docs/SECURITY.md)을 참고하세요.

## 빌드

빌드용 PC에 Rust stable, Node.js 24와 [플랫폼별 도구](docs/WINDOWS_BUILD.md)를 준비합니다. 앱 사용자에게 Rust, Node.js, Python이나 별도 서버는 필요하지 않습니다.

```sh
npm ci
npm ci --prefix apps/desktop
npm run package
```

설치 파일은 `target/distribution`에 생성됩니다. `npm run dev`는 개발용 창을 엽니다. 동봉된 브리지와 ONNX 런타임을 검증할 때는 패키지 빌드를 사용합니다. [구조](docs/ARCHITECTURE.md), [구현 순서](docs/ROADMAP.md), [검증 명령](docs/TEST_PLAN.md)을 참고하세요.

## 로컬 설정

환경 변수는 프로젝트 루트의 `.env`에 저장합니다. 공유할 설정이 있다면 실제 값은 빼고 변수 이름만 `.env.example`에 기록합니다.
