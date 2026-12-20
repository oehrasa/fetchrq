const enabled = document.getElementById("enabled");
const minSize = document.getElementById("minSize");
const status = document.getElementById("status");

browser.storage.local
  .get({ enabled: true, minSize: 10 * 1024 * 1024 })
  .then((s) => {
    enabled.checked = s.enabled;
    minSize.value = Math.round(s.minSize / (1024 * 1024));
  });

function save() {
  const bytes = Math.max(1, parseInt(minSize.value || "1", 10)) * 1024 * 1024;
  browser.storage.local.set({ enabled: enabled.checked, minSize: bytes });
  status.textContent = "Saved.";
}

enabled.addEventListener("change", save);
minSize.addEventListener("change", save);
