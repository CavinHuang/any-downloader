// Run against Vite (UI_TEST_URL) with Playwright and Edge installed.
const { chromium } = require(process.env.PLAYWRIGHT_MODULE || 'playwright');
const assert = require('node:assert/strict');
const path = require('node:path');
const output = path.resolve(__dirname, '../.smoke/downloads');
require('node:fs').mkdirSync(output, {recursive:true});

(async () => {
  const browser = await chromium.launch({channel:'msedge',headless:true});
  try {
    const page = await browser.newPage({locale:'zh-CN',viewport:{width:680,height:640}});
    const errors = [];
    page.on('pageerror', e=>errors.push(e.message));
    page.setDefaultTimeout(5000);
    await page.addInitScript(() => {
      const tasks = ['sample.zip','video.m3u8'].map((filename,index)=>({
        id:String(index),filename,url:'https://example.org/'+filename,
        status:'downloading',kind:index?'hls':'http',total_bytes:index?100:8388608,
        downloaded_bytes:0,dir:'D:\\Downloads'
      }));
      window.calls = [];
      window.events = {};
      window.selected = '0';
      window.tasks = tasks;
      const completion = {action:'inherit',notify:true,auto_close:false};
      const data = tasks.map(task=>({task,rate:null,default_rate:0,completion:{...completion}}));
      let callback = 0;
      window.__TAURI_EVENT_PLUGIN_INTERNALS__ = {unregisterListener(){}};
      window.__TAURI_INTERNALS__ = {
        metadata:{currentWindow:{label:'download-progress'},currentWebview:{label:'download-progress'}},
        transformCallback(fn) { const id=++callback;window['_'+id]=fn;return id; },
        unregisterCallback(){},
        async invoke(cmd,args={}) {
          window.calls.push({cmd,args});
          const row = data[args.id];
          switch (cmd) {
            case 'plugin:event|listen': window.events[args.event]=window['_'+args.handler];return ++callback;
            case 'progress_targets':return {selected:window.selected,tasks:tasks.map(task=>({id:task.id,label:task.filename}))};
            case 'progress_snapshot':return structuredClone(row);
            case 'set_progress_completion':row.completion=args.options;break;
            case 'set_progress_rate':row.rate=args.rate;break;
            case 'pause_task':row.task.status='paused';break;
            case 'start_download':row.task.status='downloading';break;
            case 'cancel_task':row.task.status='canceled';break;
            case 'show_progress':window.selected=args.id;window.events['progress-targets']({});break;
          }
        }
      };
    });
    await page.goto(new URL('download-progress.html',process.env.UI_TEST_URL || 'http://127.0.0.1:5173/').href);
    const btn = name=>page.getByRole('button',{name,exact:true});
    const tab = name=>page.getByRole('tab',{name,exact:true});
    await tab('下载状态').waitFor();
    await page.evaluate(()=>{
      const size = 1048576;
      const segments = Array.from({length:8},(_,i)=>({start:i*size,end:(i+1)*size,written:(i%2?3:1)*size/8}));
      window.events['engine-event']({payload:{type:'progress',task_id:'0',downloaded:2*size,total:8*size,bps:size,segments}});
    });
    await page.getByText('6 秒',{exact:true}).waitFor();
    assert.equal(await page.locator('tbody tr').count(),8);
    assert.equal(await page.getByRole('progressbar').getAttribute('aria-valuenow'),'25');
    assert.ok(await page.evaluate(()=>window.calls.some(c=>c.cmd==='plugin:window|set_title' && c.args.value.includes('25%'))));
    assert.ok(await page.evaluate(()=>{
      const bar = document.querySelector('.overall').getBoundingClientRect();
      const map = document.querySelector('.range-map').getBoundingClientRect();
      return bar.width>innerWidth*.9 && map.top>=bar.bottom && bar.top>=document.querySelector('dl').getBoundingClientRect().bottom;
    }));
    await btn('− 隐藏详情').click();
    assert.equal(await page.locator('tbody').count(),0);
    await btn('+ 显示详情').click();
    await btn('暂停').click();
    await btn('继续下载').click();
    await tab('速度限制').click();
    await page.getByLabel('自定义限速').check();
    await page.getByRole('spinbutton').fill('512');
    await btn('应用').click();
    await page.getByRole('status').waitFor();
    assert.ok(await page.evaluate(()=>window.calls.some(c=>c.cmd==='set_progress_rate' && c.args.id==='0' && c.args.rate===524288)));
    await page.screenshot({path:path.join(output,'progress-limit.png')});
    await tab('下载完成选项').click();
    await page.locator('#finish-action').selectOption('open_folder');
    await page.getByLabel('下载完成后不弹出提示窗口').check();
    await page.waitForFunction(()=>window.calls.some(c=>c.cmd==='set_progress_completion' && c.args.options.action==='open_folder' && c.args.options.auto_close));
    await page.screenshot({path:path.join(output,'progress-completion.png')});
    await btn('后台下载').click();
    assert.ok(await page.evaluate(()=>window.calls.some(c=>c.cmd==='plugin:window|hide') && !window.calls.some(c=>c.cmd==='cancel_task')));
    await page.getByLabel('切换任务').selectOption('1');
    await page.getByText('100 分片',{exact:true}).waitFor();
    await page.evaluate(()=>window.events['engine-event']({payload:{type:'progress',task_id:'1',total:100,downloaded:9,bps:1000,segments:null}}));
    await page.getByText(/9 分片/).waitFor();
    assert.equal(await page.locator('tbody').count(),0);
    page.once('dialog',dialog=>dialog.accept());
    await btn('取消').click();
    await btn('重试').waitFor();
    await page.setViewportSize({width:490,height:420});
    await page.emulateMedia({colorScheme:'dark'});
    await page.getByLabel('切换任务').selectOption('0');
    await btn('暂停').waitFor();
    await page.evaluate(()=>{
      window.tasks[0].status='done';
      window.events['engine-event']({payload:{type:'state_changed',task_id:'0',status:'done'}});
    });
    await btn('打开文件夹').waitFor();
    assert.equal(await page.getByRole('progressbar').getAttribute('aria-valuenow'),'100');
    assert.ok(await page.evaluate(()=>document.querySelector('main').scrollWidth<=innerWidth));
    assert.deepEqual(errors,[]);
    console.log('PASS: progress, ranges, title, pause/resume, rate, completion, hide, task switching, HLS, cancel, done');
  } finally {await browser.close();}
})().catch(err=>{console.error(err);process.exit(1);});
