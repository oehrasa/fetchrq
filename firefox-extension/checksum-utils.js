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

if (typeof module !== "undefined") {
  module.exports = { extractChecksum };
}
