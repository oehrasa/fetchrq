const test = require("node:test");
const assert = require("node:assert");
const { extractChecksum } = require("../checksum-utils.js");

const H = "a".repeat(64);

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
