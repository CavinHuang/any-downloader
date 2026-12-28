// Verify dual-channel RPC transport priority, cfgReady awaiting, and Windows Native Messaging suppression.
const assert = require("node:assert/strict");
const path = require("node:path");

const BG_PATH = path.resolve(__dirname, "../extension/background.js");
const WIN_UA = "Mozilla/5.0 (Windows NT 10.0; Win64; x64) Chrome/130.0.0.0";
const MAC_UA = "Mozilla/5.0 (Macintosh; Intel Mac OS X 10_15_7) Chrome/130.0.0.0";

const event = () => ({
  addListener(fn) { this.listener = fn; },
  removeListener() { this.listener = null; },
});

function loadWorker({
  userAgent,
  userAgentData,
  fetchImpl,
  storageLocalGet = async () => ({}),
  nmResponse = { ok: true, result: { pong: true } },
}) {
  let connectNativeCalls = 0;
  const port = {
    onMessage: event(),
    onDisconnect: event(),
    postMessage(request) {
      queueMicrotask(() => {
        if (this.onMessage.listener) {
          this.onMessage.listener({ id: request.id, ...nmResponse });
        }
      });
    },
  };

  Object.defineProperty(globalThis, "navigator", {
    value: { userAgent, userAgentData },
    configurable: true,
  });
  globalThis.self = globalThis;
  globalThis.importScripts = (...files) => files.forEach((file) => require("../extension/" + file));
  globalThis.fetch = fetchImpl;
  globalThis.chrome = {
    runtime: {
      onMessage: event(),
      onInstalled: event(),
      connectNative: () => {
        connectNativeCalls += 1;
        return port;
      },
    },
    webRequest: {
      onHeadersReceived: event(),
      onBeforeRequest: event(),
      onBeforeSendHeaders: event(),
      onCompleted: event(),
      onErrorOccurred: event(),
    },
    tabs: { onRemoved: event(), onUpdated: event() },
    contextMenus: { onClicked: event() },
    storage: {
      onChanged: event(),
      session: { get: async () => ({}) },
      local: { get: storageLocalGet, set: async () => {} },
    },
    downloads: {
      onDeterminingFilename: event(),
      onCreated: event(),
      onChanged: event(),
    },
  };

  delete require.cache[BG_PATH];
  require(BG_PATH);

  const ping = () =>
    new Promise((resolve) => globalThis.chrome.runtime.onMessage.listener({ type: "ping" }, {}, resolve));

  return { ping, getConnectNativeCalls: () => connectNativeCalls };
}

(async () => {
  const httpOk = async () => ({ ok: true, json: async () => ({ ok: true, result: { pong: true } }) });
  const httpOffline = async () => { throw new Error("offline"); };
  const http401 = async () => ({ ok: false, status: 401, json: async () => ({ ok: false, error: "unauthorized" }) });

  // 1. HTTP bridge online (Windows & non-Windows): prefer HTTP, never call connectNative
  for (const ua of [WIN_UA, MAC_UA]) {
    const w = loadWorker({ userAgent: ua, fetchImpl: httpOk });
    const resp = await w.ping();
    assert.deepEqual(resp, { ok: true, transport: "http" });
    assert.equal(w.getConnectNativeCalls(), 0);
  }

  // 2. HTTP bridge offline on Windows (via userAgent or userAgentData.platform): never call connectNative
  for (const nav of [
    { userAgent: WIN_UA },
    { userAgent: "Mozilla/5.0", userAgentData: { platform: "Windows" } },
  ]) {
    const w = loadWorker({ ...nav, fetchImpl: httpOffline });
    const resp = await w.ping();
    assert.equal(resp.ok, false);
    assert.equal(w.getConnectNativeCalls(), 0);
  }

  // 3. HTTP bridge offline on non-Windows: fall back to connectNative
  {
    const w = loadWorker({ userAgent: MAC_UA, fetchImpl: httpOffline });
    const resp = await w.ping();
    assert.deepEqual(resp, { ok: true, transport: "nm" });
    assert.equal(w.getConnectNativeCalls(), 1);
  }

  // 4. HTTP bridge returns 401 (unauthorized) on non-Windows: do not fall back to connectNative
  {
    const w = loadWorker({ userAgent: MAC_UA, fetchImpl: http401 });
    const resp = await w.ping();
    assert.equal(resp.ok, false);
    assert.equal(w.getConnectNativeCalls(), 0);
  }

  // 5. Cold wake-up awaits cfgReady before hitting custom bridge port / token
  {
    let seenUrl = null;
    let seenHeaders = null;
    const w = loadWorker({
      userAgent: WIN_UA,
      storageLocalGet: () =>
        new Promise((resolve) =>
          setTimeout(() => resolve({ sniffCfg: { bridgePort: 19999, bridgeToken: "secret-tok" } }), 10)
        ),
      fetchImpl: async (url, init) => {
        seenUrl = url;
        seenHeaders = init.headers;
        return { ok: true, json: async () => ({ ok: true, result: { pong: true } }) };
      },
    });
    const resp = await w.ping();
    assert.deepEqual(resp, { ok: true, transport: "http" });
    assert.equal(seenUrl, "http://127.0.0.1:19999/rpc");
    assert.equal(seenHeaders["X-ADL-Token"], "secret-tok");
    assert.equal(w.getConnectNativeCalls(), 0);
  }

  console.log("PASS: extension transport prefers HTTP bridge, awaits cfgReady, and suppresses NM on Windows");
})().catch((error) => {
  console.error(error);
  process.exitCode = 1;
});
