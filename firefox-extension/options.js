const enabled = document.getElementById("enabled");
const minSize = document.getElementById("minSize");
const unknown = document.getElementById("unknown");
const exts = document.getElementById("exts");
const status = document.getElementById("status");

const MB = 1024 * 1024;

browser.storage.local
  .get({ enabled: true, minSize: 10 * MB, interceptUnknown: false, extensions: "" })
  .then((s) => {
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
  status.textContent = "Saved.";
}

for (const el of [enabled, minSize, unknown, exts]) {
  el.addEventListener("change", save);
}
