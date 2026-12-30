const test = require("node:test");
const assert = require("node:assert");
const { extractChecksum, parseSumLine } = require("../checksum-utils.js");

const H = "a".repeat(64);
const A = "b".repeat(64);

test("hash next to the filename", () =>
  assert.equal(extractChecksum(`file.iso\nsha256: ${H}`, "file.iso"), H));
test("labeled sha-256", () =>
  assert.equal(extractChecksum(`SHA-256: ${H}`, "file.iso"), H));
test("uppercase normalized", () =>
  assert.equal(extractChecksum(`file.iso ${H.toUpperCase()}`, "file.iso"), H));
test("a lone hash is not trusted", () =>
  assert.equal(extractChecksum(`${H}`, "file.iso"), null));
test("no hash at all", () =>
  assert.equal(extractChecksum("nothing here", "file.iso"), null));

// --- sum-file parsing (new, more precise) ---
test("sum-file line matching the file wins", () =>
  assert.equal(
    extractChecksum(`${A}  other.iso\n${H}  file.iso\n`, "file.iso"),
    H,
  ));
test("sum-file line for a different file is ignored", () =>
  assert.equal(extractChecksum(`${A}  other.iso\n`, "file.iso"), null));
test("binary-mode star prefix", () =>
  assert.equal(extractChecksum(`${H} *file.iso\n`, "file.iso"), H));
test("BSD SHA256 (name) = hash", () =>
  assert.equal(
    extractChecksum(`SHA256 (file.iso) = ${H.toUpperCase()}\n`, "file.iso"),
    H,
  ));
test("parseSumLine handles path in name", () =>
  assert.equal(parseSumLine(`${H}  downloads/file.iso`, "file.iso"), H));
test("parseSumLine rejects wrong name", () =>
  assert.equal(parseSumLine(`${H}  other.iso`, "file.iso"), null));

// --- labelled hash prefers the one closest to the filename ---
test("labelled hash near the filename wins over an earlier one", () =>
  assert.equal(
    extractChecksum(`sha256: ${A} other.iso\nfile.iso sha256: ${H}`, "file.iso"),
    H,
  ));
test("checksum inline in a download url", () =>
  assert.equal(
    extractChecksum(
      `href="/download/file.iso?checksum=sha256:${H}"`,
      "file.iso",
    ),
    H,
  ));
