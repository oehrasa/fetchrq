// qget connector: intercepts Firefox downloads above a size threshold and
// hands them to the running qget instance through the native-messaging host.

const HOST = "com.qget.connector";
let port = null;

function getPort() {
  if (port) return port;
  port = browser.runtime.connectNative(HOST);
  port.onDisconnect.addListener(() => {
    port = null;
  });
  return port;
}

function call(msg, timeoutMs = 10000) {
  return new Promise((resolve, reject) => {
    let p;
    try {
      p = getPort();
    } catch (e) {
      reject(e);
      return;
    }
    const timer = setTimeout(() => {
      p.onMessage.removeListener(onMsg);
      reject(new Error("timeout talking to qget"));
    }, timeoutMs);
    function onMsg(m) {
      clearTimeout(timer);
      p.onMessage.removeListener(onMsg);
      resolve(m);
    }
    p.onMessage.addListener(onMsg);
    p.postMessage(msg);
  });
}

browser.downloads.onCreated.addListener(async (item) => {  try {
    const { enabled, minSize } = await browser.storage.local.get({
      enabled: true,
      minSize: 10 * 1024 * 1024,
    });
    if (!enabled || !/^https?:/.test(item.url)) return;

    let size = item.fileSize > 0 ? item.fileSize : 0;
    if (!size) {
      const h = await call({ cmd: "head", url: item.url }).catch(() => null);
      size = h && h.ok ? h.size || 0 : 0;
    }
    if (!size || size < minSize) return;

    const filename = (item.filename || "").split(/[\\/]/).pop();
    await browser.downloads.cancel(item.id);
    const result = await call({ cmd: "add", url: item.url, filename });
    await browser.storage.local.set({
      last: { url: item.url, result, at: Date.now() },
    });
  } catch (e) {
    console.error("qget connector:", e);
  }
});

// Popup asks us to test the connection (the popup itself has no persistent port).
browser.runtime.onMessage.addListener((msg) => {
  if (msg && msg.cmd === "ping") {
    return call({ cmd: "ping" }).catch((e) => ({ ok: false, error: e.message }));
  }
});
