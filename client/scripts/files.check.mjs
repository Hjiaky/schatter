// Self-check for src/lib/files.ts: `node scripts/files.check.mjs`.
import assert from 'node:assert/strict';
import { safeFileName, sha256Hex, stripMetadata, validFileName, validFolder, folderTree, parseMetaFiles, parseTtl, pictureType, filesLabel, bodyUpTo, mediaType, playedType, heldType, sentType, filedAs, CHECKED_MAX } from '../src/lib/files.ts';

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
const scan = u8(1, 2, 0xff, 0, 0xff, 0xd0, 3, 0xff, 0xd9); // with an escaped 0xff and a restart marker
const jpeg = (...p) => u8(...p);
same(stripMetadata(jpeg(soi, app0, app1, app13, dqt, sos, scan)), jpeg(soi, app0, dqt, sos, scan));
same(stripMetadata(jpeg(soi, app0, dqt, sos, scan)), jpeg(soi, app0, dqt, sos, scan));

// Orientation survives as the only Exif content, whatever byte order the source used.
const exif = (o, le) => {
  const w16 = (v) => (le ? [v & 255, v >> 8] : [v >> 8, v & 255]);
  const w32 = (v) => (le ? [v, 0, 0, 0] : [0, 0, 0, v]);
  const gps = [71, 80, 83, 1, 2, 3]; // stands in for location data
  const body = [69, 120, 105, 102, 0, 0, le ? [73, 73] : [77, 77], w16(42), w32(8),
    w16(2), w16(0x010f), w16(2), w32(2), [65, 0, 0, 0], w16(0x0112), w16(3), w32(1), w16(o), [0, 0], w32(0), gps].flat();
  return seg(0xe1, body);
};
for (const le of [false, true]) {
  const out = stripMetadata(jpeg(soi, app0, exif(6, le), app13, dqt, sos, scan));
  const kept = jpeg(soi, app0, dqt, sos, scan);
  assert.equal(out.length, kept.length + 36); // marker, length, "Exif\0\0", 8 header, 2 count, 12 entry, 4 next
  const at = out.indexOf(0xe1, 2) - 1; // index of the 0xff
  assert.deepEqual([...out.subarray(at + 2, at + 4)], [0, 34]);
  assert.deepEqual([...out.subarray(at + 4, at + 10)], [69, 120, 105, 102, 0, 0]);
  assert.deepEqual([...out.subarray(at + 10, at + 12)], [73, 73]); // rewritten little endian
  assert.deepEqual([...out.subarray(at + 18, at + 20)], [1, 0]); // one entry
  assert.deepEqual([...out.subarray(at + 20, at + 22)], [0x12, 0x01]);
  assert.equal(out[at + 28], 6);
  assert.ok(!out.includes(71)); // no GPS bytes
}
for (const o of [1, 0]) {
  same(stripMetadata(jpeg(soi, app0, exif(o, false), dqt, sos, scan)), jpeg(soi, app0, dqt, sos, scan));
}
same(stripMetadata(jpeg(soi, app0, seg(0xe1, [69, 120, 105, 102, 0, 0, 77, 77, 0]), dqt, sos, scan)), jpeg(soi, app0, dqt, sos, scan));

// A phone's film of the moment and the pictures behind the picture go, with the list of them; a second scan stays.
{
  const more = u8(seg(0xc4, [7, 7]), sos, 4, 5, 0xff, 0xd9);
  const icc = seg(0xe2, [73, 67, 67, 95]);
  const picture = u8(sos, 1, 0xff, 0, 2, more);
  const film = u8([...'ftyp GPS'].map((c) => c.charCodeAt(0)));
  const mpf = seg(0xe2, [77, 80, 70, 0, 1, 2]);
  const plain = jpeg(soi, app0, icc, picture);
  same(stripMetadata(jpeg(soi, app0, app1, icc, mpf, picture, film)), plain);
  same(stripMetadata(jpeg(soi, app0, app1, icc, mpf, picture, jpeg(soi, app1, picture))), plain);
  same(stripMetadata(plain), plain);
  // Damaged behind the first of its data, it still loses the rest.
  same(stripMetadata(jpeg(soi, app0, app1, sos, 1, 2, 0xff, 0xc4, 0xff, 0xff, film)), jpeg(soi, app0, sos, 1, 2));
  same(stripMetadata(jpeg(soi, app0, app1, 0xff, 0xda, 0xff, 0xff, film)), jpeg(soi, app0));
  same(stripMetadata(jpeg(soi, app0, app1, sos, 1, 2, 0xff, 0xc4, 0, 2, film)), jpeg(soi, app0, sos, 1, 2, 0xff, 0xc4, 0, 2));
}

// A long name is cut between characters.
const long = safeFileName('a'.repeat(280) + '😀'.repeat(5));
assert.ok(new TextEncoder().encode(long).length <= 255);
assert.ok(validFileName(long));
assert.equal(long, long.toWellFormed());
assert.equal(safeFileName('  '), 'file');
assert.equal(safeFileName('a/b\\c'), 'a_b_c');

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
same(stripMetadata(u8(sig, ihdr, idat, iend, 71, 80, 83)), u8(sig, ihdr, idat, iend));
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

// The folder tree lists every folder after its parent, and a folder implies those above it.
const tree = folderTree(['/a/b', '/a-b', '/a b', '/maps', '/map', '/']);
assert.deepEqual(tree, ['/', '/a', '/a/b', '/a b', '/a-b', '/map', '/maps']);
assert.deepEqual(folderTree([]), ['/']);

// Signed file lists are checked before anything is shown: a member's own client can sign anything.
const H = 'a'.repeat(64);
const T = 'b'.repeat(64);
const file = (o = {}) => ({ h: H, n: 'a.png', s: 10, m: 'image/png', ...o });
assert.deepEqual(parseMetaFiles([file({ w: 40, ht: 30, t: T, sp: true })]), [
  { h: H, n: 'a.png', s: 10, m: 'image/png', w: 40, ht: 30, t: T, sp: true },
]);
for (const raw of [undefined, null, 'x', 5, { 0: file() }]) assert.deepEqual(parseMetaFiles(raw), [], String(raw));
// How long files are kept: whole seconds, a minute to thirty days, as the server takes it. A date is made of it.
for (const ok of [60, 3600, 86_400, 30 * 86_400]) assert.equal(parseTtl(ok), ok);
for (const bad of [undefined, null, 59, 0, -3600, 30 * 86_400 + 1, 3600.5, 1e300, NaN, Infinity, '3600', true, [3600], {}]) assert.equal(parseTtl(bad), undefined, String(bad));
// Entries without a usable hash, name or size are dropped, the rest kept.
for (const bad of [
  null,
  'x',
  file({ h: 'A'.repeat(64) }),
  file({ h: H.slice(1) }),
  file({ h: 5 }),
  file({ n: 'a/b' }),
  file({ n: '' }),
  file({ n: 7 }),
  file({ s: 0 }),
  file({ s: -1 }),
  file({ s: 1.5 }),
  file({ s: '10' }),
  file({ s: 2 ** 53 }),
]) {
  assert.deepEqual(parseMetaFiles([bad, file({ h: T })]), [file({ h: T })], JSON.stringify(bad));
}
// A missing or odd type becomes an opaque file; a long one is cut.
const { m: _, ...noType } = file();
assert.equal(parseMetaFiles([noType])[0].m, 'application/octet-stream');
assert.equal(parseMetaFiles([file({ m: 5 })])[0].m, 'application/octet-stream');
assert.equal(parseMetaFiles([file({ m: 'x'.repeat(300) })])[0].m.length, 100);
// Sizes go into CSS: only both, only whole numbers in range.
const css = '1;position:fixed;inset:0;background:url(https://evil.example/x)';
for (const [w, ht] of [[css, 30], [40, css], [40, undefined], [0, 30], [40, 65536], [40.5, 30], ['40', '30']]) {
  const [out] = parseMetaFiles([file({ w, ht })]);
  assert.ok(!('w' in out) && !('ht' in out), `${w} ${ht}`);
}
assert.equal(parseMetaFiles([file({ w: 65535, ht: 1 })])[0].w, 65535);
assert.ok(!('t' in parseMetaFiles([file({ t: 'zz' })])[0]));
assert.ok(!('sp' in parseMetaFiles([file({ sp: 'yes' })])[0]));
// The same hash twice would break a keyed list; the second goes. At most ten.
assert.deepEqual(parseMetaFiles([file(), file({ n: 'b.png' })]), [file()]);
const many = Array.from({ length: 12 }, (_, i) => file({ h: i.toString(16).padStart(64, '0') }));
assert.equal(parseMetaFiles(many).length, 10);

// A checked picture is shown with a type taken from its own bytes, never the server's word.
const ascii = (t) => [...t].map((c) => c.charCodeAt(0));
assert.equal(pictureType(u8(0x89, ascii('PNG\r\n'), 0x1a, 10)), 'image/png');
assert.equal(pictureType(u8(0xff, 0xd8, 0xff, 0xe0)), 'image/jpeg');
assert.equal(pictureType(u8(ascii('GIF89a'))), 'image/gif');
assert.equal(pictureType(u8(ascii('RIFF'), 0, 0, 0, 0, ascii('WEBPVP8 '))), 'image/webp');
assert.equal(pictureType(u8(0, 0, 0, 0x1c, ascii('ftypavif'))), 'image/avif');
assert.equal(pictureType(u8(0, 0, 0, 0x1c, ascii('ftypavis'))), 'image/avif');
for (const other of [u8(ascii('<html><script>')), u8(ascii('<svg xmlns')), u8(0, 0, 0, 0x1c, ascii('ftypisom')), u8(ascii('RIFF')), u8()]) {
  assert.equal(pictureType(other), 'application/octet-stream');
}

// A message that is only files is named by them where a line of text is shown.
const metaOf = (...names) => JSON.stringify({ files: names.map((n, i) => file({ h: i.toString(16).padStart(64, '0'), n })) });
assert.equal(filesLabel(metaOf('holiday.jpg')), '📎 holiday.jpg');
assert.equal(filesLabel(metaOf('a', 'b', 'c')), '📎 3 files');
for (const none of [undefined, '', '{}', '{"files":[]}', 'not json', '{"files":"x"}']) assert.equal(filesLabel(none), '', none);

// A lone surrogate is no file name: it cannot be put into an address.
{
  assert.equal(validFileName('a\uD800'), false);
  assert.equal(validFileName('a😀'), true);
}

// What is fetched to be checked is read up to a bound and no further, whatever the answer says
// of its length, and also when it says nothing and never ends.
{
  same(await bodyUpTo(new Response(u8(1, 2, 3)), 3), u8(1, 2, 3));
  assert.equal(await bodyUpTo(new Response(u8(1, 2, 3, 4)), 3), null);
  same(await bodyUpTo(new Response(null), 3), u8());
  let read = 0;
  let cancelled = false;
  const endless = () =>
    new ReadableStream({
      pull: (c) => (c.enqueue(new Uint8Array(1024)), void (read += 1024)),
      cancel: () => void (cancelled = true),
    });
  assert.equal(await bodyUpTo(new Response(endless()), 64 * 1024), null);
  assert.ok(cancelled && read < 1024 * 1024, `gave up after ${read} bytes`);
  // An answer that announces too much is not read at all.
  read = 0;
  assert.equal(await bodyUpTo(new Response(endless(), { headers: { 'content-length': String(CHECKED_MAX + 1) } }), CHECKED_MAX), null);
  assert.ok(read <= 2048, `read ${read} bytes of what was too long from the start`);
}

// A checked file is played as sound or film, if its sender called it that, and as nothing else.
assert.equal(mediaType('video/mp4'), 'video/mp4');
assert.equal(mediaType('Audio/OGG'), 'audio/ogg');
for (const no of ['text/html', 'image/svg+xml', 'application/octet-stream', 'video/', 'video/mp4; x=<script>', 'video/mp4\n', 'xvideo/mp4', '', 7, undefined]) {
  assert.equal(mediaType(no), null, String(no));
}

// A file whose type says nothing is played by the ending of its name; the same cases as
// `a_file_without_a_type_is_played_by_its_name` in native/src/fetch.rs.
for (const [m, name, played] of [
  ['audio/mpeg', 'x', 'audio/mpeg'],
  ['Video/MP4', 'x', 'video/mp4'],
  ['application/octet-stream', 'song.FLAC', 'audio/flac'],
  ['', 'song.mp3', 'audio/mpeg'],
  ['', 'clip.mkv', 'video/x-matroska'],
  ['', 'clip.mov', 'video/quicktime'],
  ['application/ogg', 'a.ogg', 'audio/ogg'],
  ['video/mp4', 'a.m4a', 'audio/mp4'],
  ['video/mp4', 'a.mp4', 'video/mp4'],
  ['audio/mp4', 'a.mp4', 'audio/mp4'],
  // Another type stays what it is, whatever the name.
  ['text/html', 'a.mp3', null],
  ['image/png', 'a.mp4', null],
  ['video/mp4; x=<b>', 'a.mp4', null],
  ['video/', 'a.mp4', null],
  ['', 'mp3', null],
  ['', 'a.mp3.exe', null],
  ['', 'a.constructor', null],
  ['', '', null],
  [undefined, 'a.mp3', null],
]) {
  assert.equal(playedType(m, name), played, `${m} ${name}`);
}
// What an ephemeral message brought: a picture by its bytes, sound and film as anywhere, never a page.
assert.equal(heldType(u8([...'\x89PNG'].map((c) => c.charCodeAt(0))), { m: 'audio/mpeg', n: 'a.mp3' }), 'image/png');
assert.equal(heldType(u8(1, 2, 3), { m: 'application/octet-stream', n: 'a.flac' }), 'audio/flac');
assert.equal(heldType(u8(1, 2, 3), { m: 'text/html', n: 'a.html' }), 'application/octet-stream');
assert.equal(heldType(u8(1, 2, 3), { m: 'text/html', n: 'a.mp4' }), 'application/octet-stream');
assert.equal(sentType({ type: '', name: 'a.flac' }), 'audio/flac');
assert.equal(sentType({ type: 'text/plain', name: 'a.flac' }), 'text/plain');
assert.equal(sentType({ type: '', name: 'a.bin' }), 'application/octet-stream');

// The server's name for a file stands beside the signed one only where it differs and is a name.
assert.equal(filedAs('notes.txt', 'todo.txt'), 'todo.txt');
for (const no of ['notes.txt', '', 7, undefined, null, 'a/b', '..', 'invoice\u202Efdp.exe', ' padded.txt', 'a\nb', 'x'.repeat(256)]) {
  assert.equal(filedAs('notes.txt', no), undefined, JSON.stringify(no));
}

console.log('files.check ok');
