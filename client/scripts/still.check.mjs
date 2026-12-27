// Self-check for what a camera's still may be (src/lib/still.ts): `node scripts/still.check.mjs`.
// The same cases as `proto::still_ok`.
import assert from 'node:assert/strict';
import { MAX_STILL_LEN, MAX_STILL_TEXT, fitted, jpegSize, readStill } from '../src/lib/still.ts';

const jpeg = (width, height, len = 0) => {
  const head = [0xff, 0xd8, 0xff, 0xe0, 0, 4, 0, 0, 0xff, 0xc0, 0, 11, 8, height >> 8, height & 255, width >> 8, width & 255, 1, 1, 0x11, 0];
  const out = new Uint8Array(Math.max(len, head.length));
  out.set(head);
  return out;
};
const read = (bytes) => readStill(Buffer.from(bytes).toString('base64'));

for (const [w, h] of [[320, 180], [180, 320], [320, 320], [1, 1]]) {
  assert.deepEqual(jpegSize(jpeg(w, h)), { width: w, height: h });
  assert.deepEqual([...read(jpeg(w, h))], [...jpeg(w, h)], `${w} x ${h}`);
}
assert.ok(read(jpeg(320, 180, MAX_STILL_LEN)));
assert.equal(read(jpeg(320, 180, MAX_STILL_LEN + 1)), null, 'too many bytes');
for (const [w, h] of [[321, 180], [180, 321], [0, 180], [320, 0], [65535, 65535]]) assert.equal(read(jpeg(w, h)), null, `${w} x ${h}`);
// No JPEG, no base64, and one cut off before it says how large it is.
for (const text of ['', '%%%', 'AAAA', Buffer.from('\x89PNG\r\n\x1a\n', 'latin1').toString('base64'), 'A'.repeat(MAX_STILL_TEXT + 1)]) {
  assert.equal(readStill(text), null, text.slice(0, 12));
}
const whole = jpeg(320, 180);
for (let end = 0; end < whole.length - 4; end++) assert.equal(read(whole.slice(0, end)), null, `cut at ${end}`);
// Stray bytes do not hide the size, and a segment that claims to be longer than the file ends the search.
assert.equal(jpegSize(Uint8Array.from([0xff, 0xd8, 0xff, 0x00, 0, 4, 0, 0])), null);
assert.equal(jpegSize(Uint8Array.from([0xff, 0xd8, 0xff, 0xe0, 0xff, 0xff, 0, 0])), null);

assert.deepEqual(fitted(1280, 720, { width: 320, height: 180 }), { width: 320, height: 180 });
assert.deepEqual(fitted(720, 1280, { width: 180, height: 320 }), { width: 180, height: 320 });
assert.deepEqual(fitted(640, 480, { width: 320, height: 180 }), { width: 240, height: 180 });
assert.deepEqual(fitted(100, 50, { width: 320, height: 180 }), { width: 100, height: 50 });

console.log('still check: ok');
