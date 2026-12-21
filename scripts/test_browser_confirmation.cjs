// Exercise the actual extension worker with a simulated native messaging port.
const assert = require("node:assert/strict");
const event = () => ({
  addListener(fn) { this.listener = fn; },
  removeListener() { this.listener = null; },
});
const calls = [];
const actions = [];
let online = true;
const port = {
  onMessage: event(), onDisconnect: event(),
  postMessage(request) {
    calls.push(request);
    const response = online ? {ok:true, result:{pending:true}} : {ok:false, error:{code:"app_not_running"}};
    queueMicrotask(() => this.onMessage.listener({id:request.id, ...response}));
  }
};
global.self = global;
global.importScripts = (...files) => files.forEach(file => require("../extension/" + file));
global.fetch = async () => { throw new Error("offline"); };
global.chrome = {
  runtime: {onMessage:event(), onInstalled:event(), connectNative:() => port},
  webRequest: {onHeadersReceived:event(), onBeforeRequest:event(), onBeforeSendHeaders:event(), onCompleted:event(), onErrorOccurred:event()},
  tabs: {onRemoved:event(), onUpdated:event()},
  contextMenus: {onClicked:event()},
  storage: {onChanged:event(), session:{get:async()=>({})}, local:{get:async()=>({takeover:"on"}), set:async()=>{}}},
  downloads: {
    onDeterminingFilename:event(), onCreated:event(), onChanged:event(),
    async pause() { actions.push("pause"); },
    async cancel(id) {
      actions.push("cancel");
      this.onChanged.listener({id, state:{current:"interrupted"}, error:{current:"USER_CANCELED"}});
    },
    async erase() { actions.push("erase"); },
    async resume() { actions.push("resume"); },
  },
};
require("../extension/background.js");
const send = msg => new Promise(resolve => chrome.runtime.onMessage.listener(msg, {}, resolve));

(async () => {
  const rec = {url:"https://example.org/a.zip", headers:{Referer:"https://example.org/"}};
  assert.equal((await send({type:"push", rec})).pending, true);
  assert.deepEqual(calls[0].params.downloads[0].headers, {referer:rec.headers.Referer});
  await send({type:"push-batch", start:false, items:[rec, {url:"https://example.org/b.mp4"}]});
  assert.equal(calls[0].params.queue, false);
  assert.equal(calls[1].params.queue, true);
  assert.equal(calls[1].params.downloads.length, 2);
  await chrome.contextMenus.onClicked.listener({linkUrl:rec.url});
  const item = {id:123, url:rec.url, filename:"C:\\Downloads\\original.zip", fileSize:2000000};
  const take = entry => new Promise(resolve => chrome.downloads.onDeterminingFilename.listener(entry, resolve));
  await take(item);
  assert.equal(calls[3].params.downloads[0].filename, "original.zip");
  assert.deepEqual(actions, ["pause", "cancel", "erase"]);
  online = false;
  await take({...item, id:124});
  assert.deepEqual(actions.slice(3), ["pause", "resume"]);
  assert.deepEqual(calls.map(call => call.method), Array(5).fill("task.confirm"));
  console.log("PASS: browser push, batch, context menu, takeover and offline fallback");
})().catch(error => { console.error(error); process.exitCode = 1; });
