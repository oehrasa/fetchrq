const out = document.getElementById("out");
const enabled = document.getElementById("enabled");
const minSize = document.getElementById("minSize");
const unknown = document.getElementById("unknown");
const exts = document.getElementById("exts");

const MB = 1024 * 1024;
const DEFAULTS = { enabled: true, minSize: 10 * MB, interceptUnknown: false, extensions: "" };

browser.storage.local.get(DEFAULTS).then((s) => {
  enabled.checked = s.enabled;
  minSize.value = Math.round(s.minSize / MB);
  unknown.checked = s.interceptUnknown;
  exts.value = s.extensions;
});

function save() {
  browser.storage.local.set({
    enabled: enabled.checked,
    minSize: Math.max(1, parseInt(minSize.value || "1", 10)) * MB,
    interceptUnknown: unknown.checked,
    extensions: exts.value,
  });
  out.textContent = "Saved.";
}

for (const el of [enabled, minSize, unknown, exts]) {
  el.addEventListener("change", save);
}

document.getElementById("test").addEventListener("click", async () => {
  out.textContent = "Testing…";
  try {
    const r = await browser.runtime.sendMessage({ cmd: "ping" });
    out.textContent = "fetchrq says: " + JSON.stringify(r);
  } catch (e) {
    out.textContent = "Failed: " + e.message;
  }
});

const grant = document.getElementById("grant");
browser.permissions
  .contains({ origins: ["*://*/*"] })
  .then((ok) => (grant.textContent = ok ? "Page checksum detection: on" : "Enable page checksum detection"));

grant.addEventListener("click", async () => {
  const ok = await browser.permissions.request({ origins: ["*://*/*"] });
  grant.textContent = ok ? "Page checksum detection: on" : "Enable page checksum detection";
  out.textContent = ok ? "Permission granted." : "Permission denied.";
});

browser.storage.local.get({ last: null }).then((s) => {
  if (s.last && !out.textContent) {
    out.textContent = `Last: ${s.last.url}\n${JSON.stringify(s.last.result)}`;
  }
});

document.getElementById("send").addEventListener("click", async () => {
  const [tab] = await browser.tabs.query({ active: true, currentWindow: true });
  if (!tab || !tab.url) {
    out.textContent = "No active tab URL.";
    return;
  }
  out.textContent = "Sending " + tab.url + " …";
  try {
    const r = await browser.runtime.sendMessage({ cmd: "add", url: tab.url });
    out.textContent = "fetchrq: " + JSON.stringify(r);
  } catch (e) {
    out.textContent = "Failed: " + e.message;
  }
});
