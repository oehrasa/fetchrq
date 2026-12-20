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
    const { enabled, minSize, interceptUnknown, extensions } =
      await browser.storage.local.get({
        enabled: true,
        minSize: 10 * 1024 * 1024,
        interceptUnknown: false,
        extensions: "",
      });
    if (!enabled || !/^https?:/.test(item.url)) return;

    const filename = (item.filename || "").split(/[\\/]/).pop() || "";
    const allowed = extensions
      .split(",")
      .map((s) => s.trim().toLowerCase())
      .filter(Boolean);
    if (allowed.length) {
      const lower = filename.toLowerCase();
      if (!allowed.some((e) => lower.endsWith(e.startsWith(".") ? e : "." + e))) return;
    }

    let size = item.fileSize > 0 ? item.fileSize : 0;
    if (!size) {
      const h = await call({ cmd: "head", url: item.url }).catch(() => null);
      size = h && h.ok ? h.size || 0 : 0;
    }
    // Unknown size: only if the user asked for it.
    if (size ? size < minSize : !interceptUnknown) return;
    const checksum = await pageChecksum(item.referrer, filename);
    // Ask qget first: only cancel the browser download once qget accepted it,
    // otherwise a broken native host would silently lose the download.
    let result;
    try {
      result = await call({ cmd: "add", url: item.url, filename, checksum });
    } catch (e) {
      console.warn("qget unreachable, keeping the browser download:", e);
      return;
    }
    if (!result || !result.ok) {
      console.warn("qget refused the download, keeping the browser one:", result);
      return;
    }
    try {
      await browser.downloads.cancel(item.id);
    } catch (e) {
      console.warn("could not cancel the browser download:", e);
    }
    await browser.storage.local.set({
      last: { url: item.url, result, at: Date.now() },
    });
    bumpBadge();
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

// ---- checksum discovery on the page that offered the download -------------
// Fetches the referrer page (needs the optional host permission) and looks
// for a SHA-256 next to the filename, or for a linked sum file.

function extractChecksum(text, filename) {
  const hits = [...text.matchAll(/[0-9a-fA-F]{64}/g)].map((m) => ({
    hash: m[0].toLowerCase(),
    idx: m.index,
  }));
  if (!hits.length) return null;
  const nameIdx = filename ? text.indexOf(filename) : -1;
  const near = hits.find((h) => nameIdx >= 0 && Math.abs(h.idx - nameIdx) < 500);
  if (near) return near.hash;
  const labeled = text.match(/sha-?256[^0-9a-fA-F]{0,40}([0-9a-fA-F]{64})/i);
  return labeled ? labeled[1].toLowerCase() : null; // a lone hash is not a promise
}

async function linkedSumFile(html, base, filename) {
  const doc = new DOMParser().parseFromString(html, "text/html");
  for (const a of doc.querySelectorAll("a[href]")) {
    const href = a.getAttribute("href") || "";
    if (!/(\.sha256|\.sha256sum|sha256sums|sha256sum\.txt|checksums?)/i.test(href)) continue;
    try {
      const u = new URL(href, base).href;
      const r = await fetch(u, { credentials: "include" });
      if (!r.ok) continue;
      for (const line of (await r.text()).split(/\r?\n/)) {
        const m = line.trim().match(/^([0-9a-fA-F]{64})\s+\*?(.+)$/);
        const name = m && m[2].trim().split(/[\\/]/).pop();
        if (m && filename && name === filename) return m[1].toLowerCase();
      }
    } catch (e) {
      /* try the next link */
    }
  }
  return null;
}

async function pageChecksum(referrer, filename) {
  try {
    if (!referrer || !(await browser.permissions.contains({ origins: ["*://*/*"] }))) return null;
    const resp = await fetch(referrer, { credentials: "include", redirect: "follow" });
    if (!resp.ok) return null;
    const html = await resp.text();
    return extractChecksum(html, filename) || (await linkedSumFile(html, referrer, filename));
  } catch (e) {
    return null;
  }
}

async function bumpBadge() {
  const { intercepted } = await browser.storage.local.get({ intercepted: 0 });
  const n = intercepted + 1;
  await browser.storage.local.set({ intercepted: n });
  browser.action.setBadgeBackgroundColor({ color: "#2aa198" });
  browser.action.setBadgeText({ text: String(n) });
}

browser.runtime.onMessage.addListener((msg) => {
  if (msg && msg.cmd === "add" && msg.url) {
    return call({ cmd: "add", url: msg.url })
      .then((r) => {
        bumpBadge();
        return r;
      })
      .catch((e) => ({ ok: false, error: e.message }));
  }
});
