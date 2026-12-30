// fetchrq connector: intercepts Firefox downloads above a size threshold and
// hands them to the running fetchrq instance through the native-messaging host.

const HOST = "com.fetchrq.connector";
let port = null;

function getPort() {
  if (port) return port;
  port = browser.runtime.connectNative(HOST);
  port.onDisconnect.addListener(() => {
    port = null;
  });
  return port;
}

// Requests share one native port and the host replies in-order without an id,
// so we serialize them: at most one message is ever outstanding, which stops a
// reply to one call from resolving another (e.g. a head racing an add).
let chain = Promise.resolve();

function call(msg, timeoutMs = 10000) {
  const run = () =>
    new Promise((resolve, reject) => {
      let p;
      try {
        p = getPort();
      } catch (e) {
        reject(e);
        return;
      }
      const timer = setTimeout(() => {
        p.onMessage.removeListener(onMsg);
        reject(new Error("timeout talking to fetchrq"));
      }, timeoutMs);
      function onMsg(m) {
        clearTimeout(timer);
        p.onMessage.removeListener(onMsg);
        resolve(m);
      }
      p.onMessage.addListener(onMsg);
      p.postMessage(msg);
    });
  const result = chain.then(run, run);
  chain = result.catch(() => {});
  return result;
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
    // Ask fetchrq first: only cancel the browser download once fetchrq accepted it,
    // otherwise a broken native host would silently lose the download.
    let result;
    try {
      result = await call({ cmd: "add", url: item.url, filename, checksum });
    } catch (e) {
      console.warn("fetchrq unreachable, keeping the browser download:", e);
      return;
    }
    if (!result || !result.ok) {
      console.warn("fetchrq refused the download, keeping the browser one:", result);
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
    console.error("fetchrq connector:", e);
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
