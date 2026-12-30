#!/usr/bin/env bash
# 실제 GitHub에 게시하지 않고 임시 설치 파일과 gh 대역으로 게시 조건을 검사한다.
set -euo pipefail
root=$(cd "$(dirname "$0")/.." && pwd)
tmp=$(mktemp -d)
trap 'rm -rf "$tmp"' EXIT
cd "$tmp"
mkdir -p apps/desktop/src-tauri installers
printf '{"version":"0.1.2"}\n' > apps/desktop/src-tauri/tauri.conf.json
export GITHUB_SHA=0123456789012345678901234567890123456789
export GITHUB_REPOSITORY=example/desktop GITHUB_SERVER_URL=https://github.com
export GITHUB_EVENT_NAME=push GITHUB_REF=refs/heads/main PR_NUMBER=42 GITHUB_RUN_ID=111
export GITHUB_STEP_SUMMARY="$tmp/summary" LOG="$tmp/events"
for file in Knowledge-Local-arm64.dmg Knowledge-Setup-x64.exe; do
  echo "$file" > "installers/$file"
  (cd installers && sha256sum "$file" > "$file.sha256")
done
cat > gh <<'CLI'
#!/usr/bin/env bash
set -euo pipefail
case "$1 $2" in
  'api repos/example/desktop/git/matching-refs/tags/v0.1.2-pr.42')
    if [[ "$MODE" == published || "$MODE" == conflict ]]; then
      sha=$GITHUB_SHA
      if [[ "$MODE" == conflict ]]; then sha=other; fi
      echo '[{"ref":"refs/tags/v0.1.2-pr.42","object":{"sha":"'"$sha"'"}}]'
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
    [[ "$3" == v0.1.2-pr.42 && "$4" == Knowledge-Local-arm64.dmg && "$5" == Knowledge-Setup-x64.exe ]]
    [[ "$6" == SHA256SUMS && "$7" == --target && "$8" == "$GITHUB_SHA" ]]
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
MODE=published bash "$root/scripts/release.sh"
MODE=draft bash "$root/scripts/release.sh"
check_rejected env MODE=conflict
check_rejected env MODE=new GITHUB_EVENT_NAME=pull_request
check_rejected env MODE=new GITHUB_REF=refs/heads/other
check_rejected env MODE=new PR_NUMBER=''
echo changed >> installers/Knowledge-Setup-x64.exe
check_rejected env MODE=new
printf 'create\nupload\nedit\n' | cmp - "$LOG"
echo '릴리스 게시·재실행·초안 복구·태그 충돌·권한 조건·해시 변조 검사 통과'
