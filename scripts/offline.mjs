// 인터넷이 되는 빌드 시스템에서 미리 준비한 공식 파일로 두 OS의 공용 오프라인 폴더를 만든다.
import { createHash } from 'node:crypto'
import { execFileSync } from 'node:child_process'
import { createReadStream } from 'node:fs'
import { copyFile, mkdir, writeFile, chmod } from 'node:fs/promises'
import { join, resolve } from 'node:path'
import { fileURLToPath } from 'node:url'

const out = fileURLToPath(new URL('../target/distribution/Offline/', import.meta.url))
const revision = '5617a9f61b028005a4858fdac845db406aefb181'
const expectedVC='cc0ff0eb1dc3f5188ae6300faef32bf5beeba4bdd6e8e445a9184072096b713b'
const fetchInputs = process.argv.includes('--fetch')
const cache = fileURLToPath(new URL('../.cache/offline-inputs/', import.meta.url))
const src = fetchInputs ? cache : process.env.KL_TEST_MODEL
const vc = fetchInputs ? join(cache, 'vc_redist.x64.exe') : process.env.KL_VC_REDIST
function download(url, dest) {
  execFileSync('curl', ['--fail','--location','--retry','4','--silent','--show-error','--proto','=https','--proto-redir','=https','-o',dest,url], {stdio:'inherit'})
}
if (fetchInputs) {
  await mkdir(cache,{recursive:true})
  download('https://download.visualstudio.microsoft.com/download/pr/ced55bd0-7b56-4221-832d-ba87f2f40e8c/'+expectedVC.toUpperCase()+'/VC_redist.x64.exe',vc)
}
if (!src || !vc) throw new Error('KL_TEST_MODEL과 KL_VC_REDIST를 지정해주세요.')
const dir = join(out, 'bge-m3')
const files = {
  'model.onnx': 'f84251230831afb359ab26d9fd37d5936d4d9bb5d1d5410e66442f630f24435b',
  'model.onnx_data': '1eebfb28493f67bba03ce0ef64bfdc7fc5a3bd9d7493f818bb1d78cd798416b4',
  'tokenizer.json': '6710678b12670bc442b99edc952c4d996ae309a7020c1fa0096dd245c2faf790',
  'Constant_7_attr__value': 'cdf16f72c5d07b36484056e601ed9687f78477e5d85cee85a34f2406b7fb5906',
}
await mkdir(dir,{recursive:true})
for (const [file, hash] of Object.entries(files)) {
  const source = resolve(src, file)
  if (fetchInputs) download('https://huggingface.co/BAAI/bge-m3/resolve/'+revision+'/onnx/'+file+'?download=true',source)
  const sha = createHash('sha256')
  for await (const block of createReadStream(source)) sha.update(block)
  if (sha.digest('hex') !== hash) throw new Error(file+' 무결성 오류')
  await copyFile(source, join(dir, file))
}
await writeFile(join(dir, 'manifest.json'), JSON.stringify({
  model:'BAAI/bge-m3', revision,
  runtime:'1.24.3', dimensions:1024, pooling:'sentence_embedding', normalization:'L2', precision:'FP32', license:'MIT', files
},null,2))
const redistHash=createHash('sha256')
for await (const block of createReadStream(vc)) redistHash.update(block)
if(redistHash.digest('hex')!==expectedVC)throw Error('검증된 VC++ 재배포 파일을 지정해주세요.')
await copyFile(vc,join(out,'vc_redist.x64.exe'))
// Windows PowerShell의 모듈 검색 경로에 의존하지 않고 큰 파일도 스트림으로 검사한다.
const verifyFiles = Object.entries({'vc_redist.x64.exe':expectedVC, ...Object.fromEntries(
  Object.entries(files).map(([name,hash]) => ['bge-m3\\'+name,hash])
)}).map(([name,hash]) => "Verify-Input '"+name+"' '"+hash+"'").join('; ')
await writeFile(join(out,'Install-Windows.cmd'),String.raw`@echo off
setlocal DisableDelayedExpansion
pushd "%~dp0" || exit /b 1
set "needsVC="
if /i not "%PROCESSOR_ARCHITECTURE%"=="AMD64" if /i not "%PROCESSOR_ARCHITEW6432%"=="AMD64" goto failed
if not exist "Knowledge-Setup-Offline-x64.exe" goto failed
if not exist "bge-m3\model.onnx_data" goto failed
powershell.exe -NoProfile -NonInteractive -Command "$ErrorActionPreference='Stop'; if ([IO.DriveInfo]::new([IO.Path]::GetPathRoot($env:LOCALAPPDATA)).AvailableFreeSpace -lt 3GB) { throw 'At least 3 GB free space required.' }; function Verify-Input($file,$expected) { $stream=[IO.File]::OpenRead([IO.Path]::Combine($pwd.Path,$file)); $sha=[Security.Cryptography.SHA256]::Create(); try { $hash=[BitConverter]::ToString($sha.ComputeHash($stream)).Replace('-',''); if ($hash -ne $expected) { throw ('Integrity error: '+$file) } } finally { $stream.Dispose(); $sha.Dispose() } }; ${verifyFiles}"
if errorlevel 1 goto failed
for %%L in (msvcp140.dll msvcp140_1.dll vcruntime140.dll vcruntime140_1.dll) do (
  if not exist "%SystemRoot%\System32\%%L" set "needsVC=1"
)
if defined needsVC (
  start /wait "" "vc_redist.x64.exe" /install /passive /norestart
  for %%L in (msvcp140.dll msvcp140_1.dll vcruntime140.dll vcruntime140_1.dll) do (
    if not exist "%SystemRoot%\System32\%%L" goto failed
  )
)
if not exist "%LOCALAPPDATA%\Knowledge Local\models\bge-m3" mkdir "%LOCALAPPDATA%\Knowledge Local\models\bge-m3"
for %%F in (model.onnx model.onnx_data tokenizer.json Constant_7_attr__value manifest.json) do (
  copy /y "bge-m3\%%F" "%LOCALAPPDATA%\Knowledge Local\models\bge-m3\%%F" >nul || goto failed
)
if /i "%~1"=="/S" (
  start /wait "" "Knowledge-Setup-Offline-x64.exe" /S /D=%LOCALAPPDATA%\Programs\Knowledge Local
) else (
  start /wait "" "Knowledge-Setup-Offline-x64.exe"
)
if errorlevel 1 goto failed
popd
exit /b 0
:failed
echo Installation failed. Check the package, Microsoft runtime and disk space.
if /i not "%~1"=="/S" pause
popd
exit /b 1
`.replaceAll('\n','\r\n'))
await writeFile(join(out,'Install-macOS.command'),`#!/bin/sh
set -eu
cd "$(dirname "$0")"
if [ "$(uname -m)" != arm64 ] && [ "$(sysctl -n hw.optional.arm64 2>/dev/null || true)" != 1 ]; then
  echo "Apple Silicon Mac이 필요합니다." >&2
  exit 1
fi
test -f "Knowledge-Local-arm64.dmg"
if [ "$(df -Pk "$HOME" | awk 'END {print $4}')" -lt 3145728 ]; then
  echo "사용자 폴더에 3 GiB 이상의 여유 공간이 필요합니다." >&2
  exit 1
fi
shasum -a 256 -c - <<'DIGESTS'
${Object.entries(files).map(([file,hash]) => hash+'  bge-m3/'+file).join('\n')}
DIGESTS
dest="$HOME/Library/Application Support/Knowledge Local/models/bge-m3"
mkdir -p "$dest"
cp bge-m3/model.onnx bge-m3/model.onnx_data bge-m3/tokenizer.json bge-m3/Constant_7_attr__value bge-m3/manifest.json "$dest/"
open "Knowledge-Local-arm64.dmg"
`)
await chmod(join(out,'Install-macOS.command'),0o755)
await writeFile(join(out,'README.txt'), 'Knowledge Local 오프라인 설치\n폴더 전체를 복사하고 앱을 종료한 뒤 해당 OS의 Install 파일을 실행하세요. macOS에서는 열린 디스크의 앱을 응용 프로그램 폴더에 복사하세요. 기존 문서는 유지하며 동일 모델 파일을 교체합니다. Windows 런타임 설치에 관리자 승인이 필요할 수 있습니다.\nBAAI/bge-m3 (MIT) https://huggingface.co/BAAI/bge-m3\nONNX Runtime (MIT) https://onnxruntime.ai/\nMicrosoft WebView2 및 Visual C++ 재배포 패키지에는 Microsoft 사용 조건이 적용됩니다.\n')
