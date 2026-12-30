#!/usr/bin/env bash
# 실제 GitHub에 게시하지 않고 임시 설치 파일과 gh 대역으로 게시 조건을 검사한다.
set -euo pipefail
root=$(cd "$(dirname "$0")/.." && pwd)
tmp=$(mktemp -d)
trap 'rm -rf "$tmp"' EXIT
cd "$tmp"
mkdir -p apps/desktop/src-tauri installers scripts
cp "$root/scripts/build-version.mjs" scripts/
export KL_BUILD_NUMBER=19
cli="$root/node_modules/@tauri-apps/cli/tauri.js"
node "$cli" signer generate --ci -w "$tmp/test.key" >/dev/null
jq -n --arg key "$(cat test.key.pub)" '{version:"0.2.0",plugins:{updater:{pubkey:$key}}}' > apps/desktop/src-tauri/tauri.conf.json
export GITHUB_SHA=0123456789012345678901234567890123456789
export GITHUB_REPOSITORY=example/desktop GITHUB_SERVER_URL=https://github.com
export GITHUB_EVENT_NAME=push GITHUB_REF=refs/heads/main PR_NUMBER=42 GITHUB_RUN_ID=111
export GITHUB_STEP_SUMMARY="$tmp/summary" LOG="$tmp/events"
for file in Knowledge-Local-arm64.dmg Knowledge-Setup-x64.exe Knowledge-Local-arm64.app.tar.gz; do
  echo "$file" > "installers/$file"
  (cd installers && sha256sum "$file" > "$file.sha256")
done
TAURI_SIGNING_PRIVATE_KEY="$(cat test.key)" node "$root/scripts/sign-updates.mjs"
cat > gh <<'CLI'
#!/usr/bin/env bash
set -euo pipefail
case "$1 $2" in
  'api repos/example/desktop/git/matching-refs/tags/v0.2.19-pr.42')
    if [[ "$MODE" == published || "$MODE" == conflict ]]; then
      sha=$GITHUB_SHA
      if [[ "$MODE" == conflict ]]; then sha=other; fi
      echo '[{"ref":"refs/tags/v0.2.19-pr.42","object":{"sha":"'"$sha"'"}}]'
    else
      echo '[]'
    fi ;;
  'api repos/example/desktop/releases')
    if [[ "$MODE" == older ]]; then
      echo '[{"draft":false,"prerelease":false,"tag_name":"v0.2.100-pr.43"}]'
    else
      echo '[]'
    fi ;;
  'release view')
    case "$MODE" in
      published) echo '{"isDraft":false,"url":"published"}' ;;
      draft) echo '{"isDraft":true,"targetCommitish":"'"$GITHUB_SHA"'","author":{"login":"github-actions[bot]"}}' ;;
      *) exit 1 ;;
    esac ;;
  'release create')
    [[ "$3" == v0.2.19-pr.42 && "$4" == Knowledge-Local-arm64.dmg && "$5" == Knowledge-Setup-x64.exe ]]
    [[ "$6" == Knowledge-Local-arm64.app.tar.gz && "$7" == latest.json && "$8" == SHA256SUMS && "$9" == --target && "${10}" == "$GITHUB_SHA" ]]
    if [[ "$MODE" == older ]]; then
      [[ "${!#}" == --latest=false ]]
    else
      [[ "${!#}" == --latest=true ]]
    fi
    jq -e --arg win "$(cat Knowledge-Setup-x64.exe.sig)" --arg mac "$(cat Knowledge-Local-arm64.app.tar.gz.sig)" '
      .version == "0.2.19" and
      .platforms["windows-x86_64"].signature == $win and
      .platforms["darwin-aarch64"].signature == $mac and
      .platforms["windows-x86_64"].url == "https://github.com/example/desktop/releases/download/v0.2.19-pr.42/Knowledge-Setup-x64.exe" and
      .platforms["darwin-aarch64"].url == "https://github.com/example/desktop/releases/download/v0.2.19-pr.42/Knowledge-Local-arm64.app.tar.gz"
    ' latest.json > /dev/null
    sha256sum -c SHA256SUMS >/dev/null
    echo create >> "$LOG" ;;
  'release upload'|'release edit') echo "$2" >> "$LOG" ;;
  *) exit 2 ;;
esac
CLI
chmod +x gh
export PATH="$tmp:$PATH"
check_rejected() {
  if "$@" bash "$root/scripts/release.sh" >/dev/null 2>&1; then
    echo '게시를 차단해야 하는 사례가 통과했습니다.' >&2
    exit 1
  fi
}

MODE=new bash "$root/scripts/release.sh"
MODE=older bash "$root/scripts/release.sh"
MODE=published bash "$root/scripts/release.sh"
MODE=draft bash "$root/scripts/release.sh"
check_rejected env MODE=conflict
check_rejected env MODE=new GITHUB_EVENT_NAME=pull_request
check_rejected env MODE=new GITHUB_REF=refs/heads/other
check_rejected env MODE=new PR_NUMBER=''
check_rejected env MODE=new KL_BUILD_NUMBER=0
mv installers/Knowledge-Setup-x64.exe.sig missing.sig
check_rejected env MODE=new
mv missing.sig installers/Knowledge-Setup-x64.exe.sig
echo changed >> installers/Knowledge-Setup-x64.exe
check_rejected env MODE=new
printf 'create\ncreate\nupload\nedit\n' | cmp - "$LOG"
echo '릴리스 게시·재실행·초안 복구·태그 충돌·권한 조건·해시 변조 검사 통과'
