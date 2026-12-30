import { execFileSync } from 'node:child_process'
import { mkdtempSync, rmSync, symlinkSync } from 'node:fs'
import { tmpdir } from 'node:os'
import { basename, join } from 'node:path'

export function packageDmg(app, output) {
  const staging = mkdtempSync(join(tmpdir(), 'knowledge-dmg-'))
  try {
    execFileSync('ditto', [app, join(staging, basename(app))], { stdio: 'inherit' })
    symlinkSync('/Applications', join(staging, 'Applications'))
    execFileSync('hdiutil', [
      'create', '-ov', '-format', 'UDZO', '-volname', 'Knowledge Local',
      '-srcfolder', staging, output
    ], { stdio: 'inherit' })
  } finally {
    rmSync(staging, { recursive: true, force: true })
  }
}
