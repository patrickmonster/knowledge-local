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
npm run package -- x86_64-pc-windows-gnu
KL_OFFLINE=1 npm run package -- x86_64-pc-windows-gnu
```

## 두 플랫폼 공용 오프라인 ZIP

1. macOS DMG와 WebView2를 포함한 Windows 설치판을 `target/distribution/Offline`에 모은다. Windows PowerShell에서는 `$env:KL_OFFLINE='1'`을 지정하고 `npm run package`를 실행한다.
2. [임베딩 모델](EMBEDDING.md)의 파일 4개를 담은 디렉터리를 KL_TEST_MODEL에, Microsoft Visual C++ x64 재배포 실행 파일 경로를 KL_VC_REDIST에 지정한다. 해시가 바뀐 배포 파일은 출처와 서명을 먼저 확인하고 고정값을 검토한다.
3. 루트에서 `node scripts/offline.mjs`를 실행한다. 또는 `node scripts/offline.mjs --fetch`로 앞 단계의 파일을 공식 배포처에서 자동으로 받는다. 원본 파일의 SHA-256을 대조하고 모델과 런타임, 설치 스크립트를 복사한다.
4. macOS에서 `cd target/distribution && zip -0 -r Knowledge-Offline-macOS-Windows.zip Offline`으로 실행 권한을 보존한다. ZIP을 검사하고 설치본과 함께 SHA-256 목록을 보관한다.

이번 배포에서는 macOS 실행용 로컬 서명만 적용하며 Apple 공증이나 Windows 코드 서명은 하지 않는다. 구성 요소별 라이선스 및 재배포 조건은 그대로 적용된다. 제품 서명이 적용된 ONNX 바이너리는 빌드 시 허용 해시와도 일치해야 한다.

Windows 설치 스크립트는 x64 아키텍처와 사용자 데이터 드라이브 여유 공간 3 GiB, VC++ 설치 파일과 모델 해시를 확인한다. 설치 시 `/S`를 붙이면 현재 사용자의 `%LOCALAPPDATA%\Programs\Knowledge Local`에 무인 설치한다. 제거할 때 사용자 모델과 DB는 유지한다.

## GitHub Actions

[Desktop 워크플로](../.github/workflows/desktop.yml)는 main 및 feature/ 하위 브랜치에 푸시하거나 PR을 열고 갱신할 때 동작한다. 기본 브랜치에 워크플로가 포함된 뒤에는 Actions 화면에서 수동으로도 실행할 수 있다.

- Windows 인수 스크립트만 고쳤거나 그와 함께 문서·검사 워크플로만 바꾼 푸시는 동일 브랜치 조상 커밋에서 빌드한 세 파일이 아직 유효하면 이를 재사용한다. 앱과 패키징 소스 전체가 같아야 하며 재사용한 실행은 검사 요약에 링크된다. 이때 운영체제별 빌드 작업은 건너뛴다. 설치 파일은 원래 빌드 실행의 Artifacts에서 받는다. 수동 실행이나 PR에서는 새로 빌드한다.
- macOS-arm64 작업은 Apple Silicon에서 앱을 빌드하고 DMG를 마운트한 뒤 서명과 내장 브리지를 확인한다.
- Windows-x64 작업은 MSVC로 네이티브 빌드하고 임시 한글 경로에 NSIS 설치 파일을 실행한 뒤 브리지 동작과 제거를 확인한다.
- PR 이외의 빌드에서는 WebView2 포함 설치 파일도 생성한다. `Windows-offline-test-input`은 다음 검사에 전달할 파일로 하루 보관하며 모델과 설치 스크립트가 빠져 있다. 새 Windows Server 러너가 모델과 VC++을 준비한 뒤 설치 프로그램·앱·브리지의 인터넷 통신을 제한하고 설치, 자동 실행 설정, 창 숨김과 복원, CPU 추론, 제거와 재설치를 검사한다.
- 각 작업은 프런트엔드, Rust, HTTP 및 두 stdio 연결을 검사한다. 한쪽이 실패해도 다른 쪽은 계속 실행한다.
- GitHub의 Actions에서 실행 내역을 열고 **Artifacts**의 **Knowledge-Local-macOS-arm64** 또는 **Knowledge-Local-Windows-x64**를 선택한다. 압축을 풀면 일반 설치 파일과 SHA-256 체크섬이 있다. 보관 기간은 14일이다.
- 저장소에는 소스와 잠금 파일을 보관한다. 기본 워크플로는 오프라인 대용량 모델을 업로드하거나 GitHub Release를 발행하지 않는다. GitHub의 Windows Server 러너에서 성공한 결과도 Windows 10/11 일반 사용자 인수 시험과 구분해 기록한다.
