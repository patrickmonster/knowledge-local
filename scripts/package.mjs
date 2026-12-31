// 빌드 호스트에서만 실행한다. 대상 OS에 맞는 브리지와 검증된 런타임을 번들에 포함한다.
import { execFileSync } from 'node:child_process'
import { createHash } from 'node:crypto'
import { copyFileSync, existsSync, mkdirSync, readFileSync, writeFileSync, readdirSync } from 'node:fs'
import { dirname, join, resolve } from 'node:path'
import { appVersion as version } from './build-version.mjs'
import { packageDmg } from './package-dmg.mjs'
import { fileURLToPath } from 'node:url'

const root = resolve(dirname(fileURLToPath(import.meta.url)), '..')
const desktop = join(root, 'apps', 'desktop')
const tauri = join(desktop, 'src-tauri')
const cache = join(root, '.cache')
const bin = join(tauri, 'binaries')
const run = (cmd, args, cwd = root) => execFileSync(cmd, args, { cwd, stdio:'inherit' })
const host = execFileSync('rustc', ['-vV'], {encoding:'utf8'}).match(/^host: (.*)$/m)[1].trim()
const target = process.argv[2] || host
const win = target.startsWith('x86_64-pc-windows-')
if (!['aarch64-apple-darwin','x86_64-pc-windows-msvc','x86_64-pc-windows-gnu'].includes(target)) throw Error('지원하는 대상은 macOS arm64 또는 Windows x64입니다.')
const suffix = win ? '.exe' : ''
const lib = win ? 'onnxruntime.dll' : 'libonnxruntime.1.24.3.dylib'
const archive = join(cache, 'onnxruntime-node-1.24.3.tgz')
const digest = (file) => createHash('sha256').update(readFileSync(file)).digest('hex')
mkdirSync(cache, {recursive:true})
mkdirSync(bin, {recursive:true})
if (!existsSync(archive)) run('curl', ['--fail','--location','--retry','3','-o',archive,'https://registry.npmjs.org/onnxruntime-node/-/onnxruntime-node-1.24.3.tgz'])
if (digest(archive)!=='aa1bb5fa261ea68de05dd53efbba210cd7adf2d2850f4c3a201054c74cc78040') throw Error('런타임 압축 파일의 해시가 일치하지 않습니다.')
const path = 'package/bin/napi-v6/'+(win?'win32/x64/':'darwin/arm64/')+lib
run('tar',['-xzf',archive,'-C',cache,path])
copyFileSync(join(cache,path),join(bin,lib))
const targetArgs = target===host?[]:['--target',target]
run('cargo',['build','--locked','--release','-p','knowledge-mcp',...targetArgs])
const dir = resolve(root,process.env.CARGO_TARGET_DIR||'target',target===host?'':target,'release')
copyFileSync(join(dir,'knowledge-mcp'+suffix),join(bin,'knowledge-mcp-'+target+suffix))
const bundle = {
  externalBin:['binaries/knowledge-mcp'],
  resources:{['binaries/'+lib]:lib,'licenses/':'licenses/'},
  targets:win?['nsis']:['app']
}
const config=join(cache,'bundle-'+target+'.json')
const cli=process.env.TAURI_CLI || join(root,'node_modules','@tauri-apps','cli','tauri.js')
function packageApp(command, settings) {
    writeFileSync(config, JSON.stringify({bundle:settings,version}))
    run(process.execPath,[cli,command,'--ci','--config',config,...targetArgs],desktop)
}
const destination = join(root,'target','distribution')
const offline = join(destination,'Offline')
mkdirSync(offline,{recursive:true})
if (win) {
    const mode = process.env.KL_OFFLINE
    const offlineBundle = {...bundle, windows:{webviewInstallMode:{type:'offlineInstaller'}}}
    function saveInstaller(output) {
        const archiveDir=join(dir,'bundle','nsis')
        const setup=readdirSync(archiveDir).find(name=>name.endsWith('_x64-setup.exe') && name.includes('_'+version+'_'))
        if (!setup) throw Error('Windows 설치판을 찾을 수 없습니다.')
        copyFileSync(join(archiveDir,setup),output)
    }
    // 두 설치판의 NSIS 출력 경로가 같으므로 일반판을 먼저 보관한다.
    if (mode !== '1') {
        packageApp('build', bundle)
        saveInstaller(join(destination,'Knowledge-Setup-x64.exe'))
    }
    if (mode === '1' || mode === 'both') {
        packageApp(mode === 'both' ? 'bundle' : 'build', offlineBundle)
        saveInstaller(join(offline,'Knowledge-Setup-Offline-x64.exe'))
    }
} else {
    packageApp('build', bundle)
    const app = join(dir,'bundle/app/Knowledge Local.app')
    const actual = existsSync(app)?app:join(dir,'bundle/macos/Knowledge Local.app')
    if (!process.env.APPLE_SIGNING_IDENTITY) run('codesign',['--force','--deep','--sign','-',actual])
    run('codesign',['--verify','--deep','--strict',actual])
    // 로컬 서명까지 적용한 앱을 그대로 압축한다. AppleDouble 보조 파일은 포함하지 않는다.
    const update = join(destination, 'Knowledge-Local-arm64.app.tar.gz')
    execFileSync('tar', ['-czf', update, '-C', dirname(actual), 'Knowledge Local.app'],
      { env: { ...process.env, COPYFILE_DISABLE: '1' } })
    const image = join(dir, 'bundle', 'Knowledge-Local-arm64.dmg')
    packageDmg(actual, image)
    copyFileSync(image, join(destination, 'Knowledge-Local-arm64.dmg'))
    copyFileSync(image, join(offline, 'Knowledge-Local-arm64.dmg'))
}
