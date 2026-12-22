// Run against a Vite dev server with Playwright and Microsoft Edge available.
const { chromium } = require(process.env.PLAYWRIGHT_MODULE || 'playwright');
const url = process.env.UI_TEST_URL || 'http://127.0.0.1:5173/';
const assert = require('node:assert/strict');
const path = require('node:path');
const output = path.resolve(__dirname, '../.smoke/downloads');
require('node:fs').mkdirSync(output, { recursive: true });
const fixtures = [
  ['山野之间 · A quiet film.mp4', 'downloading', 'https://vimeo.com/quiet-film', 892000000, 561000000],
  ['设计的日常 — Notes on design.pdf', 'done', 'https://archive.org/design.pdf', 18200000, 18200000],
  ['午后，窗边的光.jpg', 'done', 'https://images.unsplash.com/afternoon.jpg', 8400000, 8400000],
  ['坂本龍一 - Playing the Piano.flac', 'paused', 'https://archive.org/piano.flac', 126000000, 42000000],
  ['Editorial typefaces.zip', 'failed', 'https://example.com/typefaces.zip', 48000000, 12000000],
  ['Visual Studio Code.exe', 'queued', 'https://update.code.visualstudio.com/stable', 110000000, 0],
  ['来自海岸的声音.wav', 'done', 'https://archive.org/coast.wav', 62000000, 62000000],
  ['一份小小的阅读清单.md', 'done', 'https://example.com/reading.md', 12000, 12000],
].map(([filename, status, url, total_bytes, downloaded_bytes], i) => ({id: String(i + 1), filename, status, url, total_bytes, downloaded_bytes, kind: 'http', priority: 0, dir: 'D:\\Downloads', final_url: null, mime: null, etag: null, last_modified: null, headers_ref: null, headers_json: null, variants_json: null, error: status === 'failed' ? {code: 'network_timeout'} : null, created_at: Date.now() - i * 1000, updated_at: Date.now()}));

async function mock(context) {
  await context.addInitScript(({fixtures}) => {
    window.__qaTasks = fixtures;
    window.__qaCalls = [];
    window.__browserQueue = [];
    window.__TAURI_EVENT_PLUGIN_INTERNALS__ = { unregisterListener() {} };
    window.__qaSettings = {default_dir: 'D:\\Downloads', segments:'8', conflict:'rename', task_bps:'0', global_bps:'0', max_concurrent:'3', max_auto_retry:'3', clipboard_monitor:'on', auto_categorize:'off', after_done:'none'};
    let callback = 0;
    window.__TAURI_INTERNALS__ = {
      metadata: {currentWindow:{label:'main'}, currentWebview:{label:'main'}},
      transformCallback(fn) { const id = ++callback; window['_'+id] = fn; return id; },
      unregisterCallback() {},
      async invoke(command, args = {}) {
        window.__qaCalls.push({command, args});
        if (command === 'detect_network_ip') return {
          active:{ip:"203.0.113.42",country:"US",latency_ms:1230},direct:{ip:"192.0.2.6",country:"CN",latency_ms:169},
          dns:{ip:"198.51.100.45",country:"US",isp:"Example DNS"},proxy:{address:"127.0.0.1:7890",protocol:"http",ms:1},
          lan:"192.168.2.6",ipv6:"2001:db8:2:9ff:fe59:1:2:b4e7",proxy_mode:"system",
          sources:[{dc:true,proxy:false,abuse:true},window.__multiple ? {vpn:false,risk:33}:null,null,null]
        };
        if (command === 'test_service') return {status:200,ms:({Google:1259,YouTube:1284,GitHub:1231,Cloudflare:1091,Antigravity:982,Codex:1138,Claude:1315,Grok:1388,Tencent:88,Alibaba:66,Bilibili:89,Kimi:273})[args.id],region:args.id==='YouTube'?'US':null};
        if (command === 'list_tasks') return window.__qaTasks;
        if (command === 'tasks_updated_since') return [];
        if (command === 'search_content') return [];
        if (command === 'get_settings') return window.__qaSettings;
        if (command === 'default_download_dir') return 'D:\\Downloads';
        if (command === 'get_autostart') return false;
        if (command === 'nm_registered') return true;
        if (command === 'plugin:app|version') return '0.4.0';
        if (command === 'plugin:event|listen') {
          if (args.event === 'download-pending') window.__wakeBrowser = window['_'+args.handler];
          if (args.event === 'download-dismiss') window.__dismiss = window['_'+args.handler];
          if (args.event === 'downloads-submitted') window.__submitted = window['_'+args.handler];
          if (args.event === 'clipboard-url') window.__clipboard = window['_'+args.handler];
          return ++callback;
        }
        if (command === 'request_download') return window.__requestLinks(args.urls);
        if (command === 'pending_browser_download') {
          const request = window.__browserQueue[0];
          if (!request) return null;
          return {
            can_probe: request.files.length === 1, can_defer:true, category:null, remembered:[],
            folders:{'':request.dir, '压缩包':request.dir+'\\压缩包', '文档':request.dir+'\\文档'},
            ...request
          };
        }
        if (command === 'probe_pending_download') {
          if (args.id !== window.__browserQueue[0]?.id) throw 'stale id';
          if (args.id === 87) throw 'info unavailable';
          return {filename:'example.zip',total_bytes:390987776,segmented:true,mime:'application/zip'};
        }
        if (command === 'resolve_browser_download') {
          if (args.id !== window.__browserQueue[0]?.id) throw 'stale id';
          const request = window.__browserQueue.shift();
          const skipped = request.files.flatMap(({url},i) => /duplicate|unavailable/.test(url) ? [i] : []);
          const result = {later:args.options?.later, ok: args.accept ? request.files.length - skipped.length : 0, duplicate: skipped.length ? 1 : 0, failed: skipped.length ? 1 : 0, error:skipped.length ? 'network_error: unavailable' : null};
          if (!request.browser) await window.__reply(args.accept ? skipped : null, result);
          return result;
        }
        if (command === 'probe_url') return {filename:'test.pdf', total_bytes:1024, mime:'application/pdf', segmented:true};
        if (command === 'set_setting') {window.__qaSettings[args.key] = args.value; return;}
        if (command === 'plugin:dialog|open' && args.options?.directory) return 'D:\\Downloads\\Custom';
        if (command === 'plugin:dialog|save' || command === 'plugin:dialog|open') return 'D:\\Downloads\\anything-tasks.json';
        if (command === 'export_tasks' || command === 'import_tasks') return window.__qaTasks.length;
        if (command === 'add_task') {
          if (args.url.includes('/duplicate.pdf')) throw 'task_exists';
          if (args.url.includes('/unavailable.pdf')) throw 'network_error: unavailable';
          const task = {...window.__qaTasks[1], id:String(Date.now()), filename:args.filename || 'test.pdf', url:args.url, status:'queued'};
          window.__qaTasks.push(task); return task;
        }
        const task = window.__qaTasks.find(t => t.id === args.id);
        if (command === 'start_download') { task.status = 'downloading'; return; }
        if (command === 'pause_task') {task.status = 'paused'; return task;}
        if (command === 'cancel_task') {task.status = 'canceled'; return task;}
        if (command === 'retry_task') {task.status = 'queued'; return task;}
        if (command === 'rename_task') {task.filename = args.filename; return task;}
        if (command === 'remove_task') {window.__qaTasks = window.__qaTasks.filter(t=>t.id !== args.id); return true;}
        return undefined;
      }
    };
  }, {fixtures});
}


(async () => {
  const browser = await chromium.launch({ channel:'msedge', headless:true });
  try {
    const context = await browser.newContext({locale:'zh-CN',viewport:{width:1280,height:820},colorScheme:'light'});
    await mock(context);
    context.setDefaultTimeout(10000);
    const page = await context.newPage();
    page.on('dialog', dialog => dialog.accept());
    const errors = [];
    page.on('pageerror', e => errors.push(e.message));
    await page.goto(url);
    await page.locator('.row').first().waitFor();
    await page.evaluate(async () => {
      const {store} = await import('/src/store.ts');
      store.applyEvent({type:'progress',task_id:'1',downloaded:561000000,total:892000000,bps:12800000,segments:null});
    });
    await page.waitForTimeout(700);
    await page.screenshot({animations:'disabled',path:path.join(output,'downloads-light.png')});
    assert.ok(await page.locator('.brand-icon').evaluate(img => img.naturalWidth > 0));
    const density = page.locator('.density-toggle');
    const rowHeight = () => page.locator('.row').first().evaluate(row => row.clientHeight);
    const compactHeight = await rowHeight();
    await density.click();
    assert.ok(await rowHeight() > compactHeight);
    await density.click();
    assert.equal(await rowHeight(), compactHeight);
    await page.evaluate(() => {
      const data = new DataTransfer();
      data.setData('text/plain', 'https://example.com/alpha.zip\nhttps://example.com/beta.zip');
      document.body.dispatchEvent(new ClipboardEvent('paste',{clipboardData:data,bubbles:true,cancelable:true}));
    });
    const quick = page.locator('.link-entry input');
    assert.equal(await quick.inputValue(),'https://example.com/alpha.zip https://example.com/beta.zip');
    await page.locator('.entry-clear').click();
    assert.equal(await quick.inputValue(),'');
    await density.focus();
    await page.keyboard.press('Control+l');
    assert.ok(await quick.evaluate(el => el === document.activeElement));
    const theme = page.locator('.theme-selector select');
    await theme.selectOption("dark");
    await page.reload();
    await page.locator(".row").first().waitFor();
    assert.equal(await page.locator("html").getAttribute("data-theme"),"dark");
    await page.locator(".sidebar-tools .nav-item").nth(1).click();
    await page.locator(".net-summary button").click();
    await page.getByText("192.0.2.6").waitFor();
    assert.equal(await page.locator(".dial b").innerText(),"—");
    assert.equal(await page.locator(".svc-row button").count(),12);
    await page.setViewportSize({width:1280,height:1040});
    await page.waitForTimeout(300);
    await page.mouse.move(1,1);
    await page.waitForTimeout(250);
    await page.locator(".network").screenshot({path:path.join(output,"network.png")});
    await page.locator(".svc-row button").first().click();
    assert.equal(await page.evaluate(()=>window.__qaCalls.filter(c=>c.command==="test_service").length),13);
    await page.evaluate(()=>window.__multiple=true);
    await page.locator(".net-summary button").click();
    await page.waitForFunction(()=>document.querySelector(".dial b").innerText!=="—");
    await theme.selectOption("light");
    await page.setViewportSize({width:390,height:844});
    await page.waitForTimeout(150);
    assert.ok(await theme.isVisible());
    assert.equal(await page.locator("html").getAttribute("data-theme"),"light");
    assert.ok(await page.locator(".network").evaluate(el=>el.scrollWidth<=el.clientWidth));
    await page.setViewportSize({width:1280,height:820});
    await theme.selectOption("system");
    await page.locator(".brand").click();
    await page.evaluate(async () => {
      const {store} = await import('/src/store.ts');
      store.applyEvent({type:'progress',task_id:'1',downloaded:561000000,total:892000000,bps:12800000,segments:null});
    });
    await page.waitForTimeout(300);
    const metrics = await page.evaluate(() => {
      const rows = document.querySelector('.rows');
      return {top:rows.getBoundingClientRect().top,height:rows.clientHeight,overflow:document.documentElement.scrollWidth > innerWidth};
    });
    console.log('Layout',metrics);
    assert.ok(metrics.top < 290);
    assert.ok(metrics.height >= 450);
    assert.equal(metrics.overflow,false);
    assert.match(await page.locator('.transfer-speed strong').textContent(),/12.2 MB/);
    assert.match(await page.locator('.task-downloading .c-speed').textContent(),/12.2 MB/);
    assert.match(await page.locator('.task-downloading .c-eta').textContent(),/26/);
    for (const [label, status, n] of [['正在下载','downloading',1],['排队与重试','queued',1],['已暂停','paused',1],['已完成','done',4],['下载失败','failed',1],['已取消','canceled',0]]) {
      await page.locator('.task-nav button').filter({hasText:label}).click();
      assert.equal(await page.locator('.row').count(),n,label);
      if (n) assert.ok(await page.locator('.row').first().getAttribute('class').then(c => c.includes('task-'+status)));
    }
    await page.locator('.task-nav button').filter({hasText:'全部下载'}).click();
    await page.locator('.type-control select').selectOption('doc');
    assert.equal(await page.locator('.row').count(),2);
    await page.locator('.type-control select').selectOption('all');
    await page.locator('.search-box input').fill('不存在');
    await page.getByRole('button',{name:'清除搜索',exact:true}).click();
    assert.equal(await page.locator('.row').count(),8);
    await page.locator('.sort-control select').selectOption('name:1');
    const names = await page.locator('.row .name').allTextContents();
    assert.deepEqual(names, [...names].sort((a,b)=>a.localeCompare(b)));
    await page.locator('.sort-control select').selectOption('default');
    await page.locator('.row input').first().click();
    await page.locator('.row input').nth(2).click({modifiers:['Shift']});
    assert.equal(await page.locator('.row.selected').count(),3);
    assert.equal(await page.getByRole('checkbox',{name:'全选本列表',exact:true}).evaluate(e => e.indeterminate),true);
    await page.getByRole('button',{name:'清除选择',exact:true}).click();
    await page.locator('.row .name').filter({hasText:'设计的日常'}).click();
    await page.getByRole('dialog').waitFor();
    await page.screenshot({animations:'disabled',path:path.join(output,'detail.png')});
    await page.keyboard.press('Escape');
    const dialogPage = await context.newPage();
    dialogPage.on('pageerror', e=>errors.push(e.message));
    await dialogPage.setViewportSize({width:600,height:476});
    await dialogPage.goto(new URL('download-confirm.html',url).href);
    await dialogPage.waitForFunction(()=>!!window.__wakeBrowser);
    let reply;
    await page.exposeFunction('__requestLinks', urls=>new Promise((resolve,reject)=>{
      reply = resolve;
      dialogPage.evaluate(urls=>{
        window.__browserQueue.push({id:19,browser:false,dir:'D:\\Downloads',files:urls.map(url=>({url}))});
        window.__wakeBrowser({payload:null});
      },urls).catch(reject);
    }));
    await dialogPage.exposeFunction('__reply',async (skipped, result)=>{
      if (skipped) await page.evaluate(payload=>window.__submitted({payload}),result);
      reply(skipped);
    });
    await dialogPage.evaluate(() => {
      window.__browserQueue.push({id:11,browser:true,dir:'D:\\Downloads',files:[{url:'https://example.com/releases/v1.0/resources-win-x64.zip',filename:'resources-win-x64.zip'}]});
      window.__wakeBrowser({payload:null});
    });
    const confirm = dialogPage.getByRole('dialog',{name:'确认下载'});
    await confirm.waitFor();
    assert.equal(await dialogPage.locator('#browser-filename').inputValue(),'resources-win-x64.zip');
    assert.equal(await dialogPage.locator('#browser-dir').inputValue(),'D:\\Downloads');
    assert.ok(await dialogPage.evaluate(() => !window.__qaCalls.some(c=>['add_task','start_download','resolve_browser_download'].includes(c.command))));
    assert.ok(await dialogPage.evaluate(()=>!window.__qaCalls.some(c=>c.command==='probe_pending_download')));
    await dialogPage.locator('#browser-category').selectOption('压缩包');
    assert.equal(await dialogPage.locator('#browser-dir').inputValue(),'D:\\Downloads\\压缩包');
    await confirm.getByRole('checkbox').check();
    await dialogPage.screenshot({animations:'disabled',path:path.join(output,'before-download.png')});
    await dialogPage.locator('#browser-filename').fill('下载示例-win-x64.zip');
    await confirm.getByRole('button',{name:'查询文件信息'}).click();
    await confirm.getByText('支持断点续传').waitFor();
    assert.equal(await dialogPage.locator('#browser-filename').inputValue(),'下载示例-win-x64.zip');
    assert.ok(await confirm.getByText('372.9 MB').isVisible());
    assert.ok(await dialogPage.locator('.confirm-body').evaluate(el=>el.scrollHeight<=el.clientHeight));
    await confirm.getByRole('button',{name:'浏览…'}).click();
    await dialogPage.evaluate(() => {
      window.__browserQueue.push({id:12,browser:true,dir:'D:\\Batch',files:[{url:'https://example.com/b.pdf'},{url:'https://example.com/c.pdf'}]});
      window.__wakeBrowser({payload:null});
    });
    await dialogPage.screenshot({animations:'disabled',path:path.join(output,'browser-confirm.png')});
    await confirm.getByRole('button',{name:'开始下载'}).click();
    await dialogPage.waitForFunction(()=>document.querySelectorAll('.browser-files li').length===2);
    assert.equal(await dialogPage.locator('#browser-filename').count(),0);
    await dialogPage.keyboard.press('Escape');
    await confirm.waitFor({state:'detached'});
    assert.deepEqual(await dialogPage.evaluate(()=>window.__qaCalls.filter(c=>c.command==='resolve_browser_download').map(c=>[c.args.id,c.args.accept,c.args.dir,c.args.filename])),[
      [11,true,'D:\\Downloads\\Custom','下载示例-win-x64.zip'],[12,false,undefined,undefined]
    ]);
    assert.deepEqual(await dialogPage.evaluate(()=>window.__qaCalls.find(c=>c.command==='resolve_browser_download').args.options),
      {later:false,category:'压缩包',remember:true});
    await page.locator('.link-entry input').fill('https://example.com/draft');
    await page.evaluate(()=>window.__clipboard({payload:{url:'https://example.com/clipboard.pdf'}}));
    await page.locator('.clip button').first().click();
    await confirm.waitFor();
    assert.equal(await dialogPage.locator('.browser-files span').textContent(),'https://example.com/clipboard.pdf');
    await dialogPage.evaluate(()=>window.__dismiss({payload:null}));
    await confirm.waitFor({state:'detached'});
    assert.equal(await page.locator('.link-entry input').inputValue(),'https://example.com/draft');
    assert.ok(await page.evaluate(()=>!window.__qaCalls.some(c=>c.command==='add_task')));
    await page.locator('.link-entry input').fill('not-a-url');
    await page.locator('.link-entry button[type=submit]').click();
    assert.ok(await page.getByText('请输入有效的下载链接（支持 HTTP/HTTPS/thunder/flashget/qqdl），多个链接用空格分隔。').isVisible());
    await page.locator('.link-entry input').fill('https://example.com/direct.pdf');
    await page.locator('.link-entry button[type=submit]').click();
    await confirm.waitFor();
    assert.equal(await page.getByRole('dialog').count(),0,'confirmation uses a separate window');
    assert.equal(await page.locator('.link-entry input').inputValue(),'https://example.com/direct.pdf');
    await confirm.getByRole('button',{name:'取消'}).click();
    await confirm.waitFor({state:'detached'});
    assert.equal(await page.locator('.link-entry input').inputValue(),'https://example.com/direct.pdf');
    await page.locator('.link-entry input').press('Enter');
    await confirm.getByRole('button',{name:'稍后下载'}).click();
    assert.ok(await dialogPage.evaluate(()=>window.__qaCalls.some(c=>c.command==='resolve_browser_download' && c.args.id===19 && c.args.options?.later)));
    await page.waitForFunction(() => document.querySelector('.link-entry input').value==='');
    assert.ok(await page.evaluate(()=>!window.__qaCalls.some(c=>['add_task','start_download'].includes(c.command))));
    await page.locator('.link-entry input').evaluate(input => {
      const data = new DataTransfer(); data.setData('text/plain','https://example.com/batch.pdf\nhttps://example.com/duplicate.pdf\nhttps://example.com/unavailable.pdf');
      input.dispatchEvent(new ClipboardEvent('paste',{clipboardData:data,bubbles:true,cancelable:true}));
    });
    assert.equal(await page.locator('.link-entry input').inputValue(),'https://example.com/batch.pdf https://example.com/duplicate.pdf https://example.com/unavailable.pdf');
    await page.locator('.link-entry button[type=submit]').click();
    await confirm.waitFor();
    assert.equal(await dialogPage.locator('.browser-files li').count(),3);
    await confirm.getByRole('button',{name:'开始下载'}).click();
    await page.waitForFunction(() => document.querySelector('.link-entry input').value==='https://example.com/duplicate.pdf https://example.com/unavailable.pdf');
    assert.ok(await page.getByText('network_error: unavailable',{exact:true}).isVisible());
    await dialogPage.close();
    await page.locator('.link-entry input').fill('');
    await page.locator('.entry-more-btn').click();
    await page.getByRole('dialog').waitFor();
    await page.locator('textarea').first().fill('https://example.com/options.pdf');
    await page.getByRole('button',{name:'浏览…',exact:true}).click();
    assert.match(await page.locator('#download-dir').inputValue(),/Custom$/);
    await page.screenshot({animations:'disabled',path:path.join(output,'add.png')});
    await page.getByRole('button',{name:'添加并开始',exact:true}).click();
    await page.getByRole('dialog').waitFor({state:'detached'});
    assert.ok(await page.evaluate(() => window.__qaCalls.some(c=>c.command==='add_task' && c.args.url.endsWith('/options.pdf') && c.args.dir.endsWith('Custom'))));
    await page.getByRole('button',{name:'设置',exact:true}).click();
    await page.locator('.settings-footer').waitFor();
    await page.screenshot({animations:'disabled',path:path.join(output,'settings.png')});
    await page.getByRole('button',{name:'保存',exact:true}).click();
    await page.locator('.settings-footer .saved').waitFor();
    await page.getByRole('button',{name:'返回下载列表',exact:true}).first().click();
    await page.getByRole('button',{name:'导出',exact:true}).click();
    assert.ok(await page.evaluate(()=>window.__qaCalls.some(c=>c.command==='export_tasks')));
    await page.evaluate(async () => { const {getToasts,dismissToast} = await import('/src/toast.ts'); getToasts().forEach(toast => dismissToast(toast.id)); });
    for (const [width,height] of [[1080,720],[860,540],[390,844]]) {
      await page.setViewportSize({width,height});
      if (width <= 1000) {
        await page.locator('.toolbar-toggle').click();
        assert.ok(await page.locator('.conc-control select').isVisible());
        await page.locator('.toolbar-toggle').click();
      }
      await page.screenshot({animations:'disabled',path:path.join(output,'window-'+width+'.png')});
      assert.equal(await page.evaluate(()=>document.documentElement.scrollWidth>innerWidth),false);
      if (width>=860) assert.equal(await page.locator('.task-downloading .c-speed').first().isVisible(),true);
    }
    await page.setViewportSize({width:1280,height:820});
    await page.emulateMedia({colorScheme:'dark'});
    await page.waitForTimeout(250);
    await page.screenshot({animations:'disabled',path:path.join(output,'downloads-dark.png')});
    await page.keyboard.press('Control+k');
    assert.equal(await page.locator('.search-box input').evaluate(e=>e===document.activeElement),true);
    await page.keyboard.press('Escape');
    await page.evaluate(async () => {
      const template = window.__qaTasks[1];
      window.__qaTasks = Array.from({length:10000},(_,i)=>({...template,id:String(i),filename:'File '+i+'.pdf'}));
      const {store} = await import('/src/store.ts'); await store.refresh();
      const rows = document.querySelector('.rows'); rows.scrollTop = rows.scrollHeight;
    });
    await page.waitForTimeout(250);
    assert.ok(await page.locator('.row').count()<30,'virtual scrolling');
    await page.locator('.type-control select').selectOption('image');
    await page.getByRole('button',{name:'清除筛选',exact:true}).click();
    assert.ok(await page.locator('.row').count()>0);
    const previewContext = await browser.newContext({locale:'zh-CN',viewport:{width:1280,height:820}});
    const preview = await previewContext.newPage();
    preview.on('pageerror',e=>errors.push(e.message));
    await preview.goto(url);
    await preview.locator('.empty h3').waitFor();
    await preview.screenshot({animations:'disabled',path:path.join(output,'empty.png')});
    await preview.locator('.entry-more-btn').click();
    assert.equal(await preview.getByRole('button',{name:'添加并开始',exact:true}).isDisabled(),true);
    await preview.keyboard.press('Escape');
    const enContext = await browser.newContext({locale:'en-US',viewport:{width:860,height:540},colorScheme:'light'});
    await mock(enContext);
    const english = await enContext.newPage();
    english.on('pageerror',e=>errors.push(e.message));
    await english.goto(url);
    await english.locator('.row').first().waitFor();
    await english.screenshot({animations:'disabled',path:path.join(output,'english.png')});
    assert.equal(await english.evaluate(()=>document.documentElement.scrollWidth>innerWidth),false);
    await english.setViewportSize({width:440,height:380});
    await english.goto(new URL('download-confirm.html',url).href);
    await english.waitForFunction(()=>!!window.__wakeBrowser);
    await english.evaluate(() => {
      window.__browserQueue.push(
        {id:87, browser:true, dir:'D:\\Downloads', files:[{url:'https://example.org/'+ 'long-'.repeat(60) +'.zip'}]},
        {id:88, browser:true, dir:'D:\\Articles', files:[{url:'https://example.org/post',filename:'post.md'}],can_probe:false,can_defer:false}
      );
      window.__wakeBrowser({payload:null});
    });
    await english.getByRole('button',{name:'Check file info'}).click();
    await english.getByText(/Could not get file info/).waitFor();
    assert.ok(await english.getByRole('button',{name:'Start download'}).isEnabled());
    assert.ok(await english.evaluate(()=>document.documentElement.scrollWidth<=innerWidth && document.querySelector('.modal-actions').getBoundingClientRect().bottom<=innerHeight));
    await english.getByRole('button',{name:'Cancel'}).click();
    await english.getByText('post.md').waitFor();
    assert.equal(await english.getByRole('button',{name:'Download later'}).count(),0);
    assert.equal(await english.getByRole('button',{name:'Check file info'}).count(),0);
    await english.keyboard.press('Escape');
    await english.getByRole('dialog').waitFor({state:'detached'});
    assert.deepEqual(errors,[]);
    console.log('PASS: task navigation, filtering, sorting, search, range selection, quick and custom downloads, multiline paste, partial failures, folder selection, details, settings, export, live speed/ETA, shortcuts, themes, responsive layout, English, 10000-task virtualization.');
  } finally { await browser.close(); }
})().catch(e=>{console.error(e);process.exit(1);});
