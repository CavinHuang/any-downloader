// Run against UI_TEST_URL with Playwright and Edge. Opening files is mocked.
const { chromium } = require(process.env.PLAYWRIGHT_MODULE || 'playwright');
const assert = require('node:assert/strict');
const path = require('node:path');
const output = path.resolve(__dirname,'../.smoke/downloads');
require('node:fs').mkdirSync(output,{recursive:true});

(async () => {
  const browser = await chromium.launch({channel:'msedge',headless:true});
  try {
    const page = await browser.newPage({locale:'zh-CN',viewport:{width:526,height:276}});
    const errors = [];
    page.on('pageerror', e=>errors.push(e.message));
    page.setDefaultTimeout(5000);
    await page.addInitScript(() => {
      window.files = [{id:'1',filename:'旅行记录.zip',dir:'D:\\Downloads\\压缩包',size:8388608}];
      window.calls = [];
      window.__TAURI_EVENT_PLUGIN_INTERNALS__ = {unregisterListener(){}};
      window.__TAURI_INTERNALS__ = {
        transformCallback(fn) { window.callback = fn; return 1; },
        unregisterCallback(){},
        async invoke(cmd,args={}) {
          window.calls.push({cmd,args});
          if (cmd === 'plugin:event|listen') {
            if (args.event === 'completed-files-changed') window.refreshFiles = () => window.callback({});
            return 1;
          }
          if (cmd === 'completed_files') return structuredClone(window.files);
          if (cmd === 'dismiss_completed') {
            window.files = window.files.filter(file=>args.id && file.id !== args.id);
            window.refreshFiles();
          }
          if (cmd === 'open_task' && args.id==='missing') throw 'file_not_found';
        }
      };
    });
    await page.goto(new URL('download-complete.html',process.env.UI_TEST_URL || 'http://127.0.0.1:5173/').href);
    const btn = name=>page.getByRole('button',{name,exact:true});
    const dialog = page.getByRole('dialog',{name:'下载完成'});
    await dialog.waitFor();
    await page.getByText('8.0 MB').waitFor();
    assert.equal(await page.locator('bdi').innerText(),'D:\\Downloads\\压缩包');
    assert.ok(await page.evaluate(()=>!window.calls.some(c=>['open_task','reveal_task'].includes(c.cmd))));
    await page.evaluate(()=>{
      window.files.push({id:'2',filename:'文档.pdf',dir:'D:\\Documents',size:50000});
      window.refreshFiles();
    });
    const choice = page.getByLabel('选择已下载的文件');
    await choice.selectOption('2');
    await page.evaluate(()=>{
      window.files.push({id:'3',filename:'安装程序.exe',dir:'D:\\Downloads',size:500});
      window.refreshFiles();
    });
    await page.getByText('已完成 3 个文件').waitFor();
    assert.equal(await choice.inputValue(),'2');
    await page.screenshot({path:path.join(output,'complete-batch.png')});
    await btn('打开所在文件夹').click();
    await page.getByText('已完成 2 个文件').waitFor();
    assert.ok(await page.evaluate(()=>window.calls.some(c=>c.cmd==='reveal_task' && c.args.id==='2')));
    await choice.selectOption('1');
    await btn('打开文件').click();
    await page.getByText('安装程序.exe').waitFor();
    assert.ok(await page.evaluate(()=>window.calls.some(c=>c.cmd==='open_task' && c.args.id==='1' && c.args.expectedFilename==='旅行记录.zip')));
    page.once('dialog',d=>d.dismiss());
    await btn('打开文件').click();
    assert.ok(await page.evaluate(()=>!window.calls.some(c=>c.cmd==='open_task' && c.args.id==='3')));
    await page.keyboard.press('Escape');
    await dialog.waitFor({state:'detached'});
    await page.setViewportSize({width:440,height:240});
    await page.emulateMedia({colorScheme:'dark'});
    await page.evaluate(()=>{
      window.files.push({id:'missing',filename:'long-'.repeat(60)+'.pdf',dir:'D:\\'+'folder\\'.repeat(20),size:10000});
      window.refreshFiles();
    });
    await btn('打开文件').click();
    await page.getByRole('alert').waitFor();
    assert.match(await page.getByRole('alert').innerText(),/文件不存在/);
    assert.ok(await page.evaluate(()=>document.documentElement.scrollWidth<=innerWidth && document.querySelector('footer').getBoundingClientRect().bottom<=innerHeight));
    await btn('关闭').click();
    await dialog.waitFor({state:'detached'});
    assert.deepEqual(errors,[]);
    console.log('PASS: completion dialog, batch selection, open, reveal, executable confirmation, missing file, Esc, close');
  } finally {await browser.close();}
})().catch(err=>{console.error(err);process.exit(1);});
