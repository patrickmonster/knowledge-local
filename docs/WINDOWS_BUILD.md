# 데스크톱 빌드와 오프라인 배포

## 기본 빌드

- Apple Silicon macOS에서는 Xcode Command Line Tools와 Rust의 `aarch64-apple-darwin` 도구 체인을 사용한다. 앱 번들에 브리지와 ONNX Runtime을 넣고 서명을 검사한 뒤 DMG를 만든다.
- Windows x64에서는 Visual Studio C++ Build Tools, Windows SDK, WebView2와 Rust의 `x86_64-pc-windows-msvc` 도구 체인을 사용한다. NSIS 설치기는 기본적으로 현재 사용자용이다.
- 두 호스트에서 Node.js 24로 루트와 apps/desktop의 의존성을 각각 npm ci로 설치한다. 루트에서 `npm run package`를 실행한다. 먼저 온라인으로 의존성과 ONNX Runtime을 받고 해시를 검사한다. 표준 출력 폴더는 `target/distribution`이다.

## Windows 교차 빌드

macOS에서 Rust의 Windows GNU 타깃과 x86_64 MinGW-w64 도구 체인, NSIS의 makensis 및 플러그인을 PATH에 준비한다. LLVM-MinGW 사용 시 GNU 링크 이름으로 컴파일러 런타임과 unwind 라이브러리를 찾을 수 있어야 한다. 이 경로에서는 Windows 프로그램을 실행하지 않는다.

```sh
rustup target add x86_64-pc-windows-gnu
export CARGO_TARGET_X86_64_PC_WINDOWS_GNU_LINKER=x86_64-w64-mingw32-gcc
export CC_x86_64_pc_windows_gnu=x86_64-w64-mingw32-gcc
export CXX_x86_64_pc_windows_gnu=x86_64-w64-mingw32-g++
export AR_x86_64_pc_windows_gnu=x86_64-w64-mingw32-ar
cargo test --workspace --locked --target x86_64-pc-windows-gnu --no-run
KL_OFFLINE=both npm run package -- x86_64-pc-windows-gnu
```

Windows 일반판과 오프라인판이 모두 필요하면 `KL_OFFLINE=both`를 지정한다. PowerShell에서는 `$env:KL_OFFLINE='both'`로 설정한 뒤 `npm run package`를 실행한다. CI도 이 방식으로 일반판을 저장한 뒤 같은 앱 바이너리에 WebView2 설치 프로그램을 추가해 오프라인판을 만든다. 변수를 생략하면 일반판만, `1`로 설정하면 오프라인판만 빌드한다.

## 두 플랫폼 공용 오프라인 ZIP

1. macOS DMG와 WebView2를 포함한 Windows 설치판을 `target/distribution/Offline`에 모은다. Windows PowerShell에서는 `$env:KL_OFFLINE='1'`을 지정하고 `npm run package`를 실행한다.
2. [임베딩 모델](EMBEDDING.md)의 파일 4개를 담은 디렉터리를 KL_TEST_MODEL에, Microsoft Visual C++ x64 재배포 실행 파일 경로를 KL_VC_REDIST에 지정한다. 해시가 바뀐 배포 파일은 출처와 서명을 먼저 확인하고 고정값을 검토한다.
3. 루트에서 `node scripts/offline.mjs`를 실행한다. 또는 `node scripts/offline.mjs --fetch`로 앞 단계의 파일을 공식 배포처에서 자동으로 받는다. 원본 파일의 SHA-256을 대조하고 모델과 런타임, 설치 스크립트를 복사한다.
4. macOS에서 `cd target/distribution && zip -0 -r Knowledge-Offline-macOS-Windows.zip Offline`으로 실행 권한을 보존한다. ZIP을 검사하고 설치본과 함께 SHA-256 목록을 보관한다.

이번 배포에서는 macOS 실행용 로컬 서명만 적용하며 Apple 공증이나 Windows 코드 서명은 하지 않는다. 구성 요소별 라이선스 및 재배포 조건은 그대로 적용된다. 제품 서명이 적용된 ONNX 바이너리는 빌드 시 허용 해시와도 일치해야 한다.

Windows 설치 스크립트는 x64 아키텍처와 사용자 데이터 드라이브 여유 공간 3 GiB, VC++ 설치 파일과 모델 해시를 확인한다. 설치 시 `/S`를 붙이면 현재 사용자의 `%LOCALAPPDATA%\Programs\Knowledge Local`에 무인 설치한다. 제거할 때 사용자 모델과 DB는 유지한다.

## GitHub Actions와 릴리스

[Desktop 워크플로](../.github/workflows/desktop.yml)는 `main`을 통합 브랜치로 사용한다. 새 기능은 최신 `main`에서 별도 브랜치를 만들고 PR로 병합한다.

| 이벤트 | 빌드와 검사 | 설치 파일 위치 |
| --- | --- | --- |
| PR 생성·갱신·다시 열기 또는 병합 없이 닫기 | 실행하지 않음 | 없음 |
| `main` 직접 푸시 | 병합된 PR과 일치하는지만 확인 | 없음 |
| PR을 `main`에 병합 | 병합 커밋으로 macOS ARM64와 Windows x64 일반판 빌드 및 Windows 오프라인 인수 검사 실행 | 모두 통과하면 [GitHub Releases](https://github.com/patrickmonster/knowledge-local/releases) |

빌드 전에 `main`에 푸시된 커밋 SHA를 GitHub의 PR 병합 기록과 대조한다. 서로 다른 병합 커밋은 각각 빌드하며, 새 병합이 진행 중인 릴리스를 취소하지 않는다. 수동 실행은 지원하지 않는다.

- Mac은 DMG를 마운트해 로컬 서명과 내장 브리지를 확인한다. Windows는 MSVC로 네이티브 빌드하고 임시 한글 경로에 설치해 앱과 브리지 동작 및 제거를 확인한다. 두 플랫폼에서 프런트엔드와 Rust, HTTP 및 두 stdio 연결을 검사한다.
- Windows Server 2025의 새 러너가 모델과 VC++을 준비하고 앱과 설치 프로그램의 인터넷 통신을 제한한다. 설치, CPU 검색, 데이터 보존, 재설치, 로그인 자동 실행 설정, 창 숨김 및 복원을 확인한다. Windows 10/11 일반 사용자 환경의 로그인 시험은 [별도 절차](TEST_PLAN.md)를 따른다.
- 일반 설치 파일과 체크섬은 `Knowledge-Local-macOS-arm64` 및 `Knowledge-Local-Windows-x64`로 14일간 보관한다. 하루 보관하는 `Windows-offline-test-input`은 검사에 필요한 WebView2 포함 설치 파일이다. 모델과 설치 스크립트가 빠져 있어 단독 오프라인 배포용으로 쓰지 않는다.

### 자동 게시와 재시도

[게시 스크립트](../scripts/release.sh)는 같은 실행에서 만든 설치 파일의 SHA-256을 대조한 뒤 아래 파일 다섯 개를 공개한다.

- `Knowledge-Local-arm64.dmg`
- `Knowledge-Setup-x64.exe` (Windows 업데이트에도 사용)
- `Knowledge-Local-arm64.app.tar.gz` (로컬 서명 완료 후 압축한 Mac 업데이트)
- `latest.json` (버전, 운영체제별 다운로드 주소와 서명)
- `SHA256SUMS`

[버전 계산](../scripts/build-version.mjs)은 Tauri 설정의 주 버전과 부 버전을 유지하고 패치 번호에 Desktop 워크플로 실행 번호를 넣는다. 예를 들어 실행 번호 19로 PR #42를 게시하면 앱 버전은 `0.2.19`, 태그는 `v0.2.19-pr.42`가 된다. PR 순서와 병합 순서는 다를 수 있다. 재시도 시 같은 번호를 쓰며 더 높은 버전이 이미 게시돼 있으면 과거 빌드를 최신으로 지정하지 않는다. 워크플로를 새로 만들거나 실행 번호가 65535를 초과하기 전에 버전 체계를 조정한다.

업데이트 서명에는 Tauri 전용 키를 사용한다. GitHub Actions 저장소 비밀값 `KL_UPDATER_PRIVATE_KEY`에는 비밀번호 없이 생성한 전용 개인 키를, `tauri.conf.json`의 `plugins.updater.pubkey`에는 대응하는 공개 키를 사용한다. 개인 키는 저장소 밖에 안전하게 백업한다. 키를 분실하면 기존 앱에서 새 키로 서명한 업데이트를 받을 수 없으므로 수동 재설치가 필요하다. 공개 배포 인증서나 별도 개인 액세스 토큰은 필요하지 않다.

병합 후 빌드 단계에서는 임시 키로 패키지를 검사한다. `npm run package` 후 `cargo test --release --locked -p knowledge-local verify_update_bundle -- --ignored`로 같은 검사를 실행할 수 있다. 실제 키는 게시 작업의 서명 단계에서만 참조한다. `bash scripts/test-release.sh`는 임시 키와 모의 GitHub 명령으로 게시 조건과 두 플랫폼의 업데이트 정보를 검사한다.

게시 실패 시 원래 병합 실행에서 실패한 작업을 다시 실행한다. 설치 파일 보관 기간이 지났다면 해당 실행 전체를 다시 실행한다. 같은 태그로 게시된 파일은 덮어쓰지 않으며 다른 커밋의 태그와 충돌하면 중단한다. 대용량 모델을 포함한 공용 오프라인 ZIP은 위의 별도 절차로 만든다.
