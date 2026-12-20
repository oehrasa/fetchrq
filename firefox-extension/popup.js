const out = document.getElementById("out");

browser.storage.local.get({ last: null }).then((s) => {
  if (s.last) {
    out.textContent = `Last: ${s.last.url}\n${JSON.stringify(s.last.result)}`;
  }
});

document.getElementById("test").addEventListener("click", async () => {
  out.textContent = "Testing…";
  try {
    const r = await browser.runtime.sendMessage({ cmd: "ping" });
    out.textContent = "qget says: " + JSON.stringify(r);
  } catch (e) {
    out.textContent = "Failed: " + e.message;
  }
});
