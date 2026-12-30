const { chromium } = require(process.cwd()+'/apps/desktop/node_modules/@playwright/test')
const path = require('node:path')
;(async()=>{
  const browser = await chromium.launch({executablePath:process.env.PLAYWRIGHT_CHROMIUM_EXECUTABLE || '/Applications/Google Chrome.app/Contents/MacOS/Google Chrome'})
  try {
    console.log(browser.version())
    for (let trial=0;trial<5;trial++) {
      const page = await browser.newPage({viewport:{width:1280,height:820}})
      await page.route('**/*',route=>{
        const {origin,pathname}=new URL(route.request().url())
        if(origin!=='http://local.test' || !(pathname==='/' || /^\/assets\/[\w.-]+$/.test(pathname))) return route.abort()
        return route.fulfill({path:path.join(process.cwd(),'apps/desktop/dist',pathname==='/'?'index.html':pathname)})
      })
      await page.addInitScript(()=>{
        const project={id:'demo',name:'검증',path:'/tmp/fixture'}
        const nodes=Array.from({length:180},(_,i)=>({id:'n'+i,kind:i%10?'function':'file',label:'항목 '+i}))
        const edges=nodes.slice(1).map((node,i)=>({source:'n'+Math.floor(i/2),target:node.id,kind:'contains'}))
        window.__TAURI_INTERNALS__={async invoke(cmd,{op}){
          if(op==='list_projects')return [project]
          if(op==='get_project')return project
          if(op==='get_settings')return {}
          if(op==='get_graph'){
            window.started=performance.now()
            return {nodes,edges}
          }
          if(op==='get_index_status')return null
          return []
        }}
      })
      await page.goto('http://local.test/')
      await page.getByRole('button',{name:'지식 그래프',exact:true}).click()
      const result=await page.evaluate(()=>new Promise((resolve,reject)=>{
        const until=performance.now()+20000
        function frame(){
          if(performance.now()>until)return reject(Error('그래프 표시 시간 초과'))
          for(const c of document.querySelectorAll('.graph-canvas canvas')){
            if(!c.width||!c.height)continue
            const ctx=c.getContext('2d')
            if(new Uint32Array(ctx.getImageData(0,0,c.width,c.height).data.buffer).some(v=>v)){
              return resolve(Math.round(performance.now()-window.started))
            }
          }
          requestAnimationFrame(frame)
        }
        requestAnimationFrame(frame)
      }))
      console.log('graph',trial,result)
      await page.close()
    }
  }finally{await browser.close()}
})()
