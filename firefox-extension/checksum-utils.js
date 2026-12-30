// Parse one line of a checksum file and return the hash for `filename`.
// Handles "<hash>  <name>", "<hash> *<name>" and BSD "SHA256 (<name>) = <hash>".
function parseSumLine(line, filename) {
  const bsd = line.match(/SHA256\s*\(([^)]+)\)\s*=\s*([0-9a-fA-F]{64})/i);
  if (bsd && bsd[1].trim() === filename) return bsd[2].toLowerCase();
  const m = line.match(/^\s*([0-9a-fA-F]{64})\s+\*?(.+?)\s*$/);
  if (m) {
    const name = m[2].trim().split(/[\\/]/).pop();
    if (filename && name === filename) return m[1].toLowerCase();
  }
  return null;
}

function extractChecksum(text, filename) {
  if (!text) return null;
  const src = String(text);

  // 1) A proper checksum-file line that names our file. This beats any hash
  //    that merely happens to sit near the filename (pages often list many).
  if (filename) {
    for (const line of src.split(/\r?\n/)) {
      const h = parseSumLine(line, filename);
      if (h) return h;
    }
  }

  // 2) A labelled hash ("SHA-256: <hash>", "checksum=sha256:<hash>"), preferring
  //    the one closest to a mention of the filename.
  const labeled = [];
  const re = /(?:sha-?256|sha256sum|checksum)[^\n]{0,40}?([0-9a-fA-F]{64})/gi;
  let m;
  while ((m = re.exec(src))) {
    labeled.push({ hash: m[1].toLowerCase(), idx: m.index });
  }
  if (labeled.length) {
    const nameIdx = filename ? src.indexOf(filename) : -1;
    if (nameIdx < 0) return labeled[0].hash;
    // Pick the labelled hash closest to the filename mention.
    let best = labeled[0];
    let bestDist = Infinity;
    for (const h of labeled) {
      const d = Math.abs(h.idx - nameIdx);
      if (d < bestDist) {
        bestDist = d;
        best = h;
      }
    }
    return best.hash;
  }

  // 3) Last resort: a hash close to the filename. A lone unlabelled hash on
  //    its own is not a promise, so require the filename to appear.
  const nameIdx = filename ? src.indexOf(filename) : -1;
  if (nameIdx >= 0) {
    const all = [...src.matchAll(/[0-9a-fA-F]{64}/g)].map((x) => ({
      hash: x[0].toLowerCase(),
      idx: x.index,
    }));
    const near = all.find((h) => Math.abs(h.idx - nameIdx) < 500);
    if (near) return near.hash;
  }
  return null;
}

if (typeof module !== "undefined") {
  module.exports = { extractChecksum, parseSumLine };
}
