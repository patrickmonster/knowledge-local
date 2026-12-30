// 서명 키는 병합 후 게시 작업의 이 단계에서만 사용한다.
import { execFileSync } from 'node:child_process'
import { createHash } from 'node:crypto'
import { readFileSync } from 'node:fs'
import { fileURLToPath } from 'node:url'
import { appVersion } from './build-version.mjs'

if (!process.env.TAURI_SIGNING_PRIVATE_KEY || !process.env.KL_BUILD_NUMBER) throw Error('업데이트 키 또는 버전 누락')
const cli = fileURLToPath(new URL('../node_modules/@tauri-apps/cli/tauri.js', import.meta.url))
const { plugins } = JSON.parse(readFileSync('apps/desktop/src-tauri/tauri.conf.json'))
const lines = value => Buffer.from(value, 'base64').toString('utf8').split('\n')
const keyId = value => Buffer.from(lines(value)[1], 'base64').subarray(2, 10)
const expected = keyId(plugins.updater.pubkey)
process.chdir('installers')
for (const file of ['Knowledge-Local-arm64.app.tar.gz', 'Knowledge-Setup-x64.exe']) {
  const hash = createHash('sha256').update(readFileSync(file)).digest('hex')
  if (readFileSync(file + '.sha256', 'utf8') !== hash + '  ' + file + '\n') throw Error('업데이트 파일 해시 불일치')
  execFileSync(process.execPath, [cli, 'signer', 'sign', '--app-version', appVersion, file], {
    env: { ...process.env, TAURI_SIGNING_PRIVATE_KEY_PASSWORD: '' }, stdio: ['ignore', 'ignore', 'inherit'],
  })
  const signature = readFileSync(file + '.sig', 'utf8')
  if (expected.length !== 8 || !keyId(signature).equals(expected) || !lines(signature)[2].split('\t').includes('version:' + appVersion)) {
    throw Error('앱의 업데이트 키 또는 버전과 서명이 일치하지 않습니다.')
  }
}
