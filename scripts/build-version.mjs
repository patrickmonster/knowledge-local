import { readFileSync } from 'node:fs'

const { version } = JSON.parse(readFileSync(new URL('../apps/desktop/src-tauri/tauri.conf.json', import.meta.url)))
const build = process.env.KL_BUILD_NUMBER
// 같은 Actions 실행의 재시도에는 같은 버전을 쓴다. Windows 버전 필드의 범위를 넘으면 중단한다.
if (build !== undefined && (!/^[1-9]\d*$/.test(build) || Number(build) > 65535)) {
  throw Error('올바르지 않은 빌드 번호')
}
export const appVersion = build === undefined ? version : version.replace(/\.\d+$/, '.' + build)
