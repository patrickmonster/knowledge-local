#!/usr/bin/env bash
# Desktop 워크플로에서 검증한 두 설치 파일만 병합 커밋에 연결한다.
set -euo pipefail
[[ "$GITHUB_EVENT_NAME" == push && "$GITHUB_REF" == refs/heads/main ]] || exit 1
[[ "$PR_NUMBER" =~ ^[1-9][0-9]*$ && "$GITHUB_SHA" =~ ^[a-f0-9]{40}$ ]] || exit 1
version=$(jq -er '.version' apps/desktop/src-tauri/tauri.conf.json)
[[ "$version" =~ ^[0-9]+\.[0-9]+\.[0-9]+([+-][0-9A-Za-z.-]+)?$ ]] || exit 1
tag="v$version-pr.$PR_NUMBER"
export GH_REPO="$GITHUB_REPOSITORY"

cd installers
files=(Knowledge-Local-arm64.dmg Knowledge-Setup-x64.exe)
for file in "${files[@]}"; do
  test -s "$file"
  sha256sum "$file" | cmp - "$file.sha256"
done
sha256sum "${files[@]}" > SHA256SUMS
files+=(SHA256SUMS)

# 같은 실행을 재시도해도 게시된 파일을 교체하거나 다른 커밋의 태그를 사용하지 않는다.
ref="refs/tags/$tag"
existing=$(gh api "repos/$GH_REPO/git/matching-refs/tags/$tag" |
  jq -r --arg ref "$ref" '.[] | select(.ref == $ref) | .object.sha')
if [[ -n "$existing" && "$existing" != "$GITHUB_SHA" ]]; then
  echo "태그가 다른 커밋을 가리킵니다. $tag" >&2
  exit 1
fi

if release=$(gh release view "$tag" --json isDraft,targetCommitish,author,url 2>/dev/null); then
  if [[ "$(jq -r '.isDraft' <<< "$release")" == false ]]; then
    [[ "$existing" == "$GITHUB_SHA" ]] || exit 1
    echo "이미 게시된 릴리스 $(jq -r '.url' <<< "$release")" >> "$GITHUB_STEP_SUMMARY"
    exit 0
  fi
  # 이 워크플로가 같은 커밋에 만든 미완성 초안만 재개한다.
  jq -e --arg sha "$GITHUB_SHA" '.targetCommitish == $sha and .author.login == "github-actions[bot]"' <<< "$release" >/dev/null
  gh release upload "$tag" "${files[@]}" --clobber
  url=$(gh release edit "$tag" --draft=false)
else
  cat > notes.md <<EOF
[PR #$PR_NUMBER]($GITHUB_SERVER_URL/$GH_REPO/pull/$PR_NUMBER) · [빌드 및 인수 검사]($GITHUB_SERVER_URL/$GH_REPO/actions/runs/$GITHUB_RUN_ID)

- Apple Silicon Mac용 DMG와 Windows x64용 EXE 중 해당 파일을 받으세요.
- SHA256SUMS로 다운로드한 파일을 검증할 수 있습니다.
- macOS는 로컬 서명만 적용했으며 Apple 공증을 받지 않았습니다. Windows는 미서명입니다.
- 의미 검색 모델은 설치 후 앱 설정에서 다운로드하세요.
EOF
  url=$(gh release create "$tag" "${files[@]}" --target "$GITHUB_SHA" \
    --title "Knowledge Local $version · PR #$PR_NUMBER" --notes-file notes.md)
fi
echo "릴리스 게시 $url" >> "$GITHUB_STEP_SUMMARY"
