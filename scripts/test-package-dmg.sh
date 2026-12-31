#!/usr/bin/env bash
# Linux에서도 macOS 도구를 대체해 재시도 범위와 실패 전달을 검사한다.
set -euo pipefail
cd "$(dirname "$0")/.."
tmp=$(mktemp -d)
trap 'rm -rf "$tmp"' EXIT
export TMPDIR="$tmp" PATH="$tmp:$PATH"
cat > "$tmp/ditto" <<'SH'
#!/bin/sh
echo ditto >> "$TMPDIR/log"
mkdir "$2"
SH
cat > "$tmp/hdiutil" <<'SH'
#!/bin/sh
echo create >> "$TMPDIR/log"
case "$MODE" in
  recover) if [ -f "$TMPDIR/busy" ]; then exit 0; fi; touch "$TMPDIR/busy" ;;
  denied) echo 'hdiutil: create failed - Permission denied' >&2; exit 1 ;;
esac
echo 'hdiutil: create failed - Resource busy' >&2
exit 1
SH
cat > "$tmp/sleep" <<'SH'
#!/bin/sh
echo "sleep $1" >> "$TMPDIR/log"
SH
chmod +x "$tmp/ditto" "$tmp/hdiutil" "$tmp/sleep"

check_dmg() {
  : > "$tmp/log"
  local result=success
  MODE="$1" node --input-type=module -e '
    import { packageDmg } from "./scripts/package-dmg.mjs"
    packageDmg("Knowledge Local.app", process.env.TMPDIR + "/test.dmg")
  ' 2>"$tmp/stderr" || result=failure
  [[ "$result" == "$2" ]] || { cat "$tmp/stderr" >&2; exit 1; }
  diff -u <(printf '%s\n' "${@:3}") "$tmp/log"
  ! compgen -G "$tmp/knowledge-dmg-*" > /dev/null || exit 1
}

check_dmg recover success ditto create 'sleep 2' create
check_dmg denied failure ditto create
grep -q 'Permission denied' "$tmp/stderr"
check_dmg busy failure ditto create 'sleep 2' create 'sleep 4' create 'sleep 8' create
grep -q 'Resource busy' "$tmp/stderr"
