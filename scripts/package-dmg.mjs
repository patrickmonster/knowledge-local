import { execFileSync } from 'node:child_process'
import { mkdtempSync, rmSync, symlinkSync } from 'node:fs'
import { tmpdir } from 'node:os'
import { basename, join } from 'node:path'

export function packageDmg(app, output) {
  const staging = mkdtempSync(join(tmpdir(), 'knowledge-dmg-'))
  try {
    execFileSync('ditto', [app, join(staging, basename(app))], { stdio: 'inherit' })
    symlinkSync('/Applications', join(staging, 'Applications'))
    const args = [
      'create', '-ov', '-nospotlight', '-format', 'UDZO', '-volname', 'Knowledge Local',
      '-srcfolder', staging, output
    ]
    // 디스크 이미지가 잠시 사용 중이면 서명한 앱은 그대로 두고 DMG 생성만 재시도한다.
    const delays = [2, 4, 8]
    for (let attempt = 0; ; attempt++) {
      try {
        execFileSync('hdiutil', args, {
          env: { ...process.env, LC_ALL: 'C' },
          stdio: ['ignore', 'inherit', 'pipe'],
          encoding: 'utf8'
        })
        break
      } catch (error) {
        if (!error.stderr?.includes('Resource busy') || attempt >= delays.length) throw error
        const seconds = delays[attempt]
        console.warn(`hdiutil: Resource busy. ${seconds}초 후 DMG 생성 재시도 (${attempt + 1}/${delays.length})`)
        execFileSync('sleep', [String(seconds)])
      }
    }
  } finally {
    rmSync(staging, { recursive: true, force: true })
  }
}
