// GitHub의 일회용 Windows 러너에서만 실제 설치판을 구동한다.
// 이 테스트는 전용 사용자 프로필에 합성 프로젝트를 만들고 앱을 제거·재설치한다.
import { execFileSync, spawn } from 'node:child_process'
import { createRequire } from 'node:module'
import { DatabaseSync } from 'node:sqlite'
import { mkdirSync, readFileSync, writeFileSync, existsSync } from 'node:fs'
import { get } from 'node:http'
import { once } from 'node:events'
import { createInterface } from 'node:readline'
import { join, resolve, toNamespacedPath } from 'node:path'
import { setTimeout as delay } from 'node:timers/promises'
import assert from 'node:assert/strict'

assert.ok(process.platform === 'win32' && process.env.RUNNER_ENVIRONMENT === 'github-hosted' && process.env.GITHUB_ACTIONS === 'true')
const { chromium } = createRequire(new URL('../apps/desktop/package.json', import.meta.url))('@playwright/test')
const root = join(process.env.LOCALAPPDATA, 'Knowledge Local')
const db = join(root, 'knowledge.db')
const dir = join(process.env.LOCALAPPDATA, 'Programs', 'Knowledge Local')
const exe = join(dir, 'knowledge-local.exe')
const setup = resolve('target/distribution/Offline')
const env = { ...process.env, PATH: [process.env.SystemRoot,join(process.env.SystemRoot,'System32'),join(process.env.SystemRoot,'System32','WindowsPowerShell','v1.0')].join(';') }
const project = join(process.env.RUNNER_TEMP,'검증 프로젝트')
const state = join(process.env.RUNNER_TEMP,'acceptance-state.json')
const runKey = 'HKCU:\\Software\\Microsoft\\Windows\\CurrentVersion\\Run'
const script = command => execFileSync('pwsh.exe', ['-NoProfile','-NonInteractive','-Command', "$ErrorActionPreference='Stop'; " + command], {encoding:'utf8',timeout:30000}).trim()
const startup = () => script(`(Get-ItemProperty -Path '${runKey}' -ErrorAction SilentlyContinue).'Knowledge Local'`)
const install = () => {
  execFileSync('cmd.exe',['/d','/c','Install-Windows.cmd','/S'],{cwd:setup,env,timeout:300000,stdio:'inherit'})
  for (const file of [exe,join(dir,'knowledge-mcp.exe'),join(dir,'onnxruntime.dll'),join(root,'models/bge-m3/model.onnx_data')]) assert.ok(existsSync(file), file)
  console.log('오프라인 패키지 설치 확인')
}
async function eventually(test, label, seconds = 45) {
  const until = Date.now()+1000*seconds
  while (Date.now()<until) {
    const value = await test()
    if (value) return value
    await delay(400)
  }
  throw Error(label+' 시간 초과')
}
async function bounded(promise,label,seconds=30) {
  let timer
  try {
    return await Promise.race([promise,new Promise((_,reject)=>{
      timer=setTimeout(()=>reject(Error(label+' 시간 초과')),seconds*1000)
    })])
  } finally {
    clearTimeout(timer)
  }
}
async function remove() {
  const result = script(`(Start-Process -FilePath (Join-Path $env:LOCALAPPDATA 'Programs\\Knowledge Local\\uninstall.exe') -ArgumentList '/S' -Wait -PassThru).ExitCode`)
  assert.equal(result, '0')
  await eventually(()=>!existsSync(exe),'앱 제거')
  assert.ok(existsSync(db) && existsSync(join(root,'models/bge-m3/model.onnx_data')))
  console.log('제거 후 DB 및 모델 보존 확인')
}
async function withApp(background, body) {
  console.log(background?'백그라운드 앱 실행':'설정 화면 검사 시작')
  const args = background ? ['--background'] : []
  const proc = spawn(exe,args,{cwd:dir,stdio:'ignore',env:background ? env : {
    ...env, WEBVIEW2_USER_DATA_FOLDER:join(process.env.RUNNER_TEMP,'WebView2Acceptance'),
    WEBVIEW2_ADDITIONAL_BROWSER_ARGUMENTS:'--remote-debugging-port=9222 --disable-background-networking'
  }})
  const stopped = once(proc,'exit')
  let bridge
  try {
    await eventually(async()=>{
      assert.ok(proc.exitCode === null && proc.signalCode === null,'앱 조기 종료')
      return (await fetch('http://127.0.0.1:8765/mcp',{method:'POST',signal:AbortSignal.timeout(3000)}).catch(()=>null))?.status===401
    },'로컬 서버',95)
    bridge = spawn(join(dir,'knowledge-mcp.exe'),[],{cwd:dir,env,stdio:['pipe','pipe','ignore']})
    const lines = createInterface({input:bridge.stdout})[Symbol.asyncIterator]()
    let counter=0
    async function rpc(method,params) {
      const id=method.startsWith('notifications/')?undefined:++counter
      bridge.stdin.write(JSON.stringify({jsonrpc:'2.0',id,method,params})+'\n')
      if (!id) return
      const {value,done}=await bounded(lines.next(),params.name??method,90)
      assert.ok(!done,'브리지 연결 종료')
      const msg=JSON.parse(value)
      assert.equal(msg.id,id)
      assert.ok(msg.result && !msg.result.isError, value)
      return msg.result
    }
    await rpc('initialize',{protocolVersion:'2025-03-26',capabilities:{},clientInfo:{name:'acceptance',version:'1'}})
    await rpc('notifications/initialized',{})
    const call = async (name,args={})=>(await rpc('tools/call',{name,arguments:args})).structuredContent
    await body(call,proc)
    const closed = once(bridge,'exit')
    bridge.stdin.end()
    assert.equal((await bounded(closed,'브리지 종료'))[0],0)
  } finally {
    bridge?.kill()
    proc.kill()
    await bounded(stopped,'앱 종료')
  }
}

// 프로세스마다 새 검사 단계를 시작한다. GitHub Actions가 사용자 프로필을 유지한다.
const step=process.argv[2]
if (step==='install') {
  assert.ok(!existsSync(db) && !existsSync(dir) && !existsSync(join(root,'access.json')) && !startup(), '새 러너 프로필이 필요합니다.')
  mkdirSync(project)
  writeFileSync(join(project,'인증.rs'), 'fn verify_account() {}')
  install()
} else if (step==='initialize') {
  await withApp(true,async call=>assert.equal((await call('get_embedding_status')).ready,true))

  // 네이티브 폴더 선택은 러너에서 수동으로 할 수 없어 검사용 폴더 한 곳을 등록한다.
  const store=new DatabaseSync(db)
  const canonical = toNamespacedPath(project)
  store.prepare('INSERT INTO projects(id,name,path) VALUES(?,?,?)').run('one','테스트 프로젝트',canonical)
  store.prepare('INSERT INTO project_paths(project_id,path) VALUES(?,?)').run('one',canonical)
  store.close()
  writeFileSync(join(root,'access.json'), JSON.stringify({read_only:false,project_id:'one'}))
} else if (step==='create'||step==='restore') {
  const first=step==='create'
  let {task,memory}=first?{}:JSON.parse(readFileSync(state,'utf8'))
  await withApp(true,async call=>{
    const invoke=(name,args={})=>call(name,{project_id:'one',...args})
    if(first) {
      await invoke('create_document',{title:'계정 보안',body:'로그인 비밀번호를 재설정하는 방법'})
      await invoke('create_document',{title:'여름 여행',body:'바다에서 수영하는 즐거운 휴가'})
      memory=await invoke('save_memory',{title:'인수 점검',body:'한글 폴더 재설치 후에도 이 기록을 유지한다.'})
      task=await invoke('start_task',{title:'계정 검증',request_key:'account'})
      await invoke('finish_task',{id:task.id,body:'인수 확인 완료'})
    } else {
      const restored=await invoke('get_task_run',{id:task.id})
      assert.equal(restored.status,'completed')
      assert.equal(restored.body,'인수 확인 완료')
    }
    const context=await invoke('get_task_context',{id:task.id})
    assert.ok(context.context.sources.some(item=>item.id===memory.id && item.excerpt==='한글 폴더 재설치 후에도 이 기록을 유지한다.'))
    await eventually(async()=>{
      const status=await invoke('get_index_status')
      if (status?.state==='failed') throw Error(JSON.stringify(status))
      return status?.state==='ready' && status.documents>=4 && status.symbols>=1 && status.nodes>=1
    },'한글 경로와 문서 색인',180)
    const hits=await invoke('search_knowledge',{mode:'semantic',query:'How to reset my password?'})
    assert.equal(hits.items[0]?.title,'계정 보안')
    for (const mode of ['keyword','hybrid','graph']) {
      const result=await invoke('search_knowledge',{mode,query:'계정 보안'})
      assert.ok(result.items.some(item=>item.title==='계정 보안'),mode)
    }
    const status=await call('get_embedding_status')
    assert.ok(status.ready && status.loaded)
    console.log(first?'최초 설치':'재설치', '실제 CPU 모델, 영한 검색 1위, 한글 파일 및 작업 기록 확인')
  })
  if (first) writeFileSync(state,JSON.stringify({task:{id:task.id},memory:{id:memory.id}}))
} else if (step==='remove') {
  await remove()
} else if (step==='reinstall') {
  assert.ok(existsSync(db) && !existsSync(exe))
  install()
} else if (step==='window') {
  await withApp(false,checkWindow)
} else if (step==='startup') {
  await withApp(false,checkStartup)
} else {
  throw Error('검사 단계 누락')
}

async function checkWindow(call,proc){
  assert.equal((await call('get_embedding_status')).ready,true)
  // MainWindowHandle은 창을 숨긴 뒤 다른 보조 창을 반환할 수 있어 최초의 핸들을 추적한다.
  const win32=String.raw`
Add-Type -TypeDefinition @'
using System;
using System.Runtime.InteropServices;
public static class WindowCheck {
  [DllImport("user32.dll", CharSet=CharSet.Unicode)] public static extern IntPtr FindWindow(string cls,string title);
  [DllImport("user32.dll")] public static extern uint GetWindowThreadProcessId(IntPtr hwnd,out uint process);
  [DllImport("user32.dll")] public static extern bool IsWindowVisible(IntPtr hwnd);
  [DllImport("user32.dll", CharSet=CharSet.Unicode)] public static extern bool PostMessage(IntPtr hwnd,uint message,IntPtr w,IntPtr l);
}
'@
`
  const handle=script(win32+`
    $hwnd=[WindowCheck]::FindWindow($null,'Knowledge Local')
    [uint32]$owner=0
    [void][WindowCheck]::GetWindowThreadProcessId($hwnd,[ref]$owner)
    if ($owner -ne ${proc.pid} -or ![WindowCheck]::IsWindowVisible($hwnd)) { throw '앱 창을 찾을 수 없습니다' }
    if (![WindowCheck]::PostMessage($hwnd,16,0,0)) { throw '창 닫기 실패' }
    $hwnd.ToInt64()`)
  assert.match(handle,/^\d+$/)
  const visible=()=>script(win32+`[WindowCheck]::IsWindowVisible([IntPtr]${handle})`)==='True'
  await eventually(()=>!visible(),'트레이로 숨김',20)
  await call('list_projects')
  const reopen=spawn(exe,[],{cwd:dir,env,stdio:'ignore',timeout:30000})
  assert.equal((await once(reopen,'exit'))[0],0,'보조 인스턴스 종료')
  await eventually(visible,'기존 창 복원')
  console.log('창 닫기 후 백그라운드 MCP 유지 및 단일 인스턴스 창 복원 확인')
}

async function checkStartup(call,proc) {
  assert.equal((await call('get_embedding_status')).ready,true)
  // CDP는 로컬 HTTP 요청의 헤더에 따라 브라우저에서 접근을 거부할 수 있다.
  let diagnostic='응답 없음'
  const cdp='http://127.0.0.1:9222'
  try {
    await eventually(()=>new Promise(resolve=>{
      const req=get(cdp+'/json/version',res=>{
        res.resume()
        diagnostic=String(res.statusCode)
        resolve(res.statusCode===200)
      })
      req.setTimeout(2000,()=>req.destroy())
      req.on('error',error=>{diagnostic=error.code;resolve(false)})
    }),'테스트 웹뷰',25)
  } catch(error) {
    console.error('웹뷰 진단',diagnostic,script(`Get-CimInstance Win32_Process -Filter "Name='msedgewebview2.exe'" | Where-Object ParentProcessId -eq ${proc.pid} | ForEach-Object { [regex]::Match($_.CommandLine,'--remote-debugging-port=[0-9]+').Value }`))
    throw error
  }
  const browser=await chromium.connectOverCDP(cdp,{timeout:30000})
  try {
    const page=await eventually(()=>browser.contexts().flatMap(context=>context.pages()).find(p=>p.url().includes('tauri.localhost')),'앱 화면')
    page.setDefaultTimeout(15000)
    console.log('앱의 웹뷰 연결 확인')
    await page.getByRole('button',{name:/^(설정|Settings)$/}).first().click({timeout:20000})
    const toggle=page.getByRole('switch',{name:/로그인 시 앱 실행|Launch at sign-in/})
    await toggle.waitFor({timeout:15000})
    assert.equal(await toggle.isChecked(),false)
    await toggle.click()
    const value=await eventually(startup,'자동 실행 등록')
    assert.ok(value.toLowerCase().includes(exe.toLowerCase()) && value.includes('--background'))
    await toggle.click()
    await eventually(()=>!startup(),'자동 실행 해제')
    console.log('설치된 앱 화면에서 사용자별 로그인 자동 실행 등록 및 해제 확인')
  } finally {
    await bounded(browser.close(),'웹뷰 연결 해제')
  }
}
