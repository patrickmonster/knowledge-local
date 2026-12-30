// 격리된 테스트 계정에서 설치된 앱과 동봉된 브리지를 함께 실행한다.
import assert from 'node:assert/strict'
import { spawn } from 'node:child_process'
import { once } from 'node:events'
import { createInterface } from 'node:readline'
import { join } from 'node:path'
import { setTimeout as delay } from 'node:timers/promises'
import { access } from 'node:fs/promises'

const dir = process.argv[2]
const suffix = process.platform === 'win32' ? '.exe' : ''
const executable = name => join(dir, name + suffix)
await access(executable('knowledge-local'))
await access(executable('knowledge-mcp'))
if (suffix) await access(join(dir, 'onnxruntime.dll'))
const app = spawn(executable('knowledge-local'), ['--background'], { stdio: 'inherit' })
const stopped = once(app, 'exit')
let bridge
const timeout = setTimeout(() => {
  console.error('MCP timeout')
  process.exitCode = 1
  bridge?.kill()
  app.kill()
}, 130000)
try {
  // 브리지의 자동 실행에 의존하지 않고, 앱 자체의 HTTP 준비 상태부터 확인한다.
  let last = '응답 없음'
  const start = Date.now()
  while (Date.now() - start < 95000) {
    assert.ok(app.exitCode === null && app.signalCode === null, '앱이 예기치 않게 종료되었습니다.')
    try {
      const response = await fetch('http://127.0.0.1:8765/mcp', {method: 'POST', signal: AbortSignal.timeout(3000)})
      last = response.status
      await response.body?.cancel()
      if (last === 401) break
    } catch (error) {
      last = error.cause?.code || error.name
    }
    await delay(300)
  }
  assert.equal(last, 401, `앱 HTTP 준비 실패. 마지막 응답 ${last}`)
  console.log(`HTTP 준비 시간 ${Date.now()-start}ms`)
  bridge = spawn(executable('knowledge-mcp'), [], {stdio: ['pipe','pipe','inherit']})
  const lines = createInterface({input:bridge.stdout})[Symbol.asyncIterator]()
  async function rpc(id, method, params) {
    bridge.stdin.write(JSON.stringify({jsonrpc:'2.0', id, method, params}) + '\n')
    if (id === undefined) return
    const {value, done} = await lines.next()
    assert.ok(!done)
    const reply = JSON.parse(value)
    assert.equal(reply.id,id)
    assert.ok(reply.result && !reply.result.isError, value)
    return reply.result
  }
  const init = await rpc(1,'initialize',{protocolVersion:'2025-03-26',capabilities:{},clientInfo:{name:'smoke',version:'1'}})
  assert.equal(init.serverInfo.name, 'knowledge-local')
  await rpc(undefined,'notifications/initialized',{})
  const {tools} = await rpc(2,'tools/list',{})
  assert.ok(tools.some(tool => tool.name === 'list_projects'))
  await rpc(3,'tools/call',{name:'list_projects',arguments:{}})
  const finished = once(bridge, 'exit')
  bridge.stdin.end()
  assert.equal((await finished)[0], 0)
  console.log('Packaged bridge connected successfully')
} finally {
  bridge?.kill()
  app.kill()
  await stopped
  clearTimeout(timeout)
}
