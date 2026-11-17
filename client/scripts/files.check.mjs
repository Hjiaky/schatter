// Self-check for src/lib/files.ts: `node scripts/files.check.mjs`.
import assert from 'node:assert/strict';
import { sha256Hex, stripMetadata, validFileName, validFolder } from '../src/lib/files.ts';

const u8 = (...a) => Uint8Array.from(a.flatMap((x) => (typeof x === 'number' ? [x] : [...x])));
const seg = (marker, body) => u8(0xff, marker, (body.length + 2) >> 8, (body.length + 2) & 255, body);
const same = (a, b) => assert.deepEqual([...a], [...b]);

// JPEG: APP1 and APP13 go, everything else stays byte for byte.
const soi = u8(0xff, 0xd8);
const app0 = seg(0xe0, [74, 70, 73, 70, 0]);
const app1 = seg(0xe1, [69, 120, 105, 102, 0, 0, 1, 2, 3]);
const app13 = seg(0xed, [80, 104, 111, 116, 111]);
const dqt = seg(0xdb, [0, 8, 8, 8]);
const sos = seg(0xda, [1, 1, 0, 0, 63, 0]);
const scan = u8(1, 2, 0xff, 0xe1, 3, 0xff, 0xd9); // looks like APP1 but is image data
const jpeg = (...p) => u8(...p);
same(stripMetadata(jpeg(soi, app0, app1, app13, dqt, sos, scan)), jpeg(soi, app0, dqt, sos, scan));
same(stripMetadata(jpeg(soi, app0, dqt, sos, scan)), jpeg(soi, app0, dqt, sos, scan));

// Truncated or arbitrary bytes come back as they are.
const cut = jpeg(soi, app0, app1).slice(0, -3);
assert.equal(stripMetadata(cut), cut);
const junk = u8(1, 2, 3, 4, 5);
assert.equal(stripMetadata(junk), junk);
const empty = u8();
assert.equal(stripMetadata(empty), empty);

// PNG: exactly tEXt, iTXt, zTXt and eXIf chunks go.
const chunk = (type, data) => {
  const n = data.length;
  return u8(n >>> 24, (n >> 16) & 255, (n >> 8) & 255, n & 255, [...type].map((c) => c.charCodeAt(0)), data, 9, 9, 9, 9);
};
const sig = u8(0x89, 0x50, 0x4e, 0x47, 0x0d, 0x0a, 0x1a, 0x0a);
const ihdr = chunk('IHDR', [0, 0, 0, 1, 0, 0, 0, 1, 8, 2, 0, 0, 0]);
const idat = chunk('IDAT', [1, 2, 3]);
const iend = chunk('IEND', []);
same(
  stripMetadata(u8(sig, ihdr, chunk('tEXt', [65, 0, 66]), chunk('eXIf', [1, 2]), idat, chunk('zTXt', [1]), chunk('iTXt', [1]), iend)),
  u8(sig, ihdr, idat, iend),
);
const badPng = u8(sig, ihdr, idat).slice(0, -2);
assert.equal(stripMetadata(badPng), badPng);

// SHA-256 of "abc".
assert.equal(
  await sha256Hex(new TextEncoder().encode('abc')),
  'ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad',
);

// Names and folders follow the server's rules.
assert.ok(validFileName('holiday.jpg'));
assert.ok(validFileName('a'.repeat(255)));
assert.ok(!validFileName('a'.repeat(256)));
assert.ok(validFileName('é'.repeat(127)));
assert.ok(!validFileName('é'.repeat(128)));
for (const bad of ['', '.', '..', 'a/b', 'a\\b', 'a\nb', 'a\0b']) assert.ok(!validFileName(bad), bad);
assert.ok(validFolder('/'));
assert.ok(validFolder('/maps'));
assert.ok(validFolder('/a/b/c/d/e/f/g/h'));
assert.ok(!validFolder('/a/b/c/d/e/f/g/h/i'));
assert.ok(!validFolder('/' + 'a'.repeat(65)));
assert.ok(validFolder('/' + 'a'.repeat(64)));
for (const bad of ['', 'maps', '/maps/', '//a', '/a//b', '/..', '/a/.', '/a\\b']) assert.ok(!validFolder(bad), bad);

console.log('files.check ok');
