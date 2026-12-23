// Self-check for desktopOffer and newerVersion in src/lib/protocol.ts, and for which servers the
// desktop app connects to without HTTPS (src/lib/address.ts): `node scripts/desktop.check.mjs`.
import assert from 'node:assert/strict';
import { desktopOffer, desktopUpdate, newerVersion, shouldNotice } from '../src/lib/protocol.ts';
import { parseServerAddress, plainHttpRefused, privateHost } from '../src/lib/address.ts';

const sha = 'a'.repeat(64);
const pkg = (over = {}) => ({ url: '/desktop/Schatter-1.0.0.AppImage', sha256: sha, size: 5, ...over });
const info = (linux, version = '1.0.0') => ({ id: 'x', name: 'x', open: true, version: '1', desktop: { version, linux, windows: pkg({ url: '/desktop/w.exe', size: 9 }) } });
const base = 'https://chat.example';
const ua = (s) => Object.defineProperty(globalThis, 'navigator', { value: { userAgent: s }, configurable: true });

ua('Mozilla/5.0 (X11; Linux x86_64) Firefox/130.0');
assert.deepEqual(desktopOffer(info(pkg()), base), { version: '1.0.0', href: 'https://chat.example/desktop/Schatter-1.0.0.AppImage', sha256: sha, size: 5 });
assert.equal(desktopOffer(info(pkg({ url: 'javascript:alert(1)' })), base), null);
assert.equal(desktopOffer(info(pkg({ url: 'https://other.example/x' })), base), null);
assert.equal(desktopOffer(info(pkg({ url: '/desktop//other.example/x' })), base)?.href, 'https://chat.example/desktop//other.example/x');
assert.equal(desktopOffer(info(pkg(), '1.0'), base), null);
// Nothing of any length is read further, or handed to the app's main process.
assert.equal(desktopOffer(info(pkg(), `${'9'.repeat(7)}.0.0`), base), null);
assert.equal(desktopOffer(info(pkg({ url: `/desktop/${'x'.repeat(300)}` })), base), null);
assert.equal(desktopOffer(info(pkg({ url: `/desktop/${'ü'.repeat(100)}` })), base), null);
assert.equal(desktopOffer(info(pkg({ sha256: 'a'.repeat(63) })), base), null);
// A signature goes on to the app as it is, if it can be one; the app's main process checks it.
assert.equal(desktopOffer(info(pkg({ sig: 'ab'.repeat(64) })), base)?.sig, 'ab'.repeat(64));
for (const sig of [undefined, null, 7, '', 'ab'.repeat(63), 'zz'.repeat(64)]) assert.ok(!('sig' in desktopOffer(info(pkg({ sig })), base)));
assert.equal(desktopOffer({ id: 'x', name: 'x', open: true, version: '1' }, base), null);
// The native client is offered by the same rules, and neither stands in for the other.
const native = { ...info(pkg()), native: { version: '0.2.0', linux: pkg({ url: '/desktop/schatter-native-0.2.0-x86_64.AppImage' }) } };
assert.equal(desktopOffer(native, base, 'native').href, 'https://chat.example/desktop/schatter-native-0.2.0-x86_64.AppImage');
assert.equal(desktopOffer(native, base).href, 'https://chat.example/desktop/Schatter-1.0.0.AppImage');
assert.equal(desktopOffer(info(pkg()), base, 'native'), null);
assert.equal(desktopOffer({ ...native, native: { version: '0.2.0', linux: pkg({ url: 'https://other.example/x' }) } }, base, 'native'), null);

ua('Mozilla/5.0 (Windows NT 10.0; Win64; x64) Chrome/130');
assert.equal(desktopOffer(info(pkg()), base).href, 'https://chat.example/desktop/w.exe');
ua('Mozilla/5.0 (Linux; Android 14) Chrome/130');
assert.equal(desktopOffer(info(pkg()), base), null);

assert.ok(newerVersion('0.10.0', '0.9.0'));
assert.ok(!newerVersion('0.9.0', '0.10.0'));
assert.ok(!newerVersion('1.0.0', '1.0.0'));
assert.ok(!newerVersion('1.0', '0.1.0'));
assert.ok(shouldNotice('0.2.0', '0.1.0', ''));
assert.ok(!shouldNotice('0.1.0', '0.1.0', ''));
assert.ok(!shouldNotice('0.1.0', '0.2.0', ''));
assert.ok(!shouldNotice('0.2.0', '0.1.0', '0.2.0'));
assert.ok(shouldNotice('0.3.0', '0.1.0', '0.2.0'));

// The app is told of a newer version only by a server it reaches over HTTPS.
ua('Mozilla/5.0 (X11; Linux x86_64) Electron/44');
assert.equal(desktopUpdate(info(pkg()), base)?.href, 'https://chat.example/desktop/Schatter-1.0.0.AppImage');
for (const plain of ['http://chat.example', 'http://localhost:8080', 'http://192.168.1.5', 'ws://chat.example', '']) {
  assert.equal(desktopUpdate(info(pkg()), plain), null, plain);
}

// This computer and networks of one's own, read from the whole name as `URL` gives it.
const host = (address) => new URL(address).hostname;
for (const own of [
  'http://localhost', 'http://LOCALHOST:8080', 'http://localhost.', 'http://dev.localhost', 'http://127.0.0.1', 'http://127.9.9.9',
  'http://[::1]:3000', 'http://10.0.0.7', 'http://172.16.0.1', 'http://172.31.255.255', 'http://192.168.178.20',
  'http://[fd12:3456:789a::1]', 'http://[fc00::1]', 'http://nas.local', 'http://NAS.Local.',
  // Other ways to write 127.0.0.1, which `URL` brings into one form.
  'http://2130706433', 'http://0x7f.1', 'http://127.1',
  // A name without a dot, and the endings nobody outside can own.
  'http://nas:3000', 'http://homeserver', 'http://box.lan', 'http://chat.internal', 'http://pi.home.arpa', 'http://fritz.box', 'http://nas.fritz.box',
  // What a link gives itself, what an overlay network hands out, and IPv4 written as IPv6.
  'http://169.254.1.1', 'http://[fe80::1]', 'http://100.64.0.1', 'http://100.127.255.255', 'http://[::ffff:10.0.0.1]', 'http://[::ffff:7f00:1]',
]) {
  assert.ok(privateHost(host(own)), own);
}
for (const other of [
  'http://chat.example', 'http://10.example.org', 'http://127.0.0.1.example.org', 'http://192.168.1.5.example.org', 'http://localhost.example.org',
  'http://example.localx', 'http://172.15.0.1', 'http://172.32.0.1', 'http://192.169.0.1', 'http://11.0.0.1',
  'http://8.8.8.8', 'http://[2001:db8::1]', 'http://[fb00::1]', 'http://[::ffff:8.8.8.8]', 'http://0.0.0.0', 'http://100.63.0.1', 'http://100.128.0.1',
  'http://lan.example.org', 'http://internal.example.org', 'http://box.example',
]) {
  assert.ok(!privateHost(host(other)), other);
}

// Without HTTPS the app reaches only those; a page that came over HTTPS reaches none, and a
// page that came without (a server at home, opened in a browser) is not held to more than it was.
const app = { https: false, desktop: true };
assert.equal(plainHttpRefused('http://chat.example', app), 'app');
assert.equal(plainHttpRefused('http://10.example.org', app), 'app');
assert.equal(plainHttpRefused('http://192.168.1.5:8080', app), null);
assert.equal(plainHttpRefused('http://localhost:8080', app), null);
assert.equal(plainHttpRefused('https://chat.example', app), null);
assert.equal(plainHttpRefused('http://chat.example', { https: true, desktop: false }), 'page');
assert.equal(plainHttpRefused('http://localhost', { https: true, desktop: false }), 'page');
assert.equal(plainHttpRefused('http://chat.example', { https: false, desktop: false }), null);

// An address typed without a scheme is HTTPS unless it is one of one's own.
assert.equal(parseServerAddress('chat.example')?.base, 'https://chat.example');
assert.equal(parseServerAddress('localhost:8080')?.base, 'http://localhost:8080');
assert.equal(parseServerAddress('192.168.1.5')?.base, 'http://192.168.1.5');
assert.equal(parseServerAddress('[::1]:3000')?.base, 'http://[::1]:3000');
assert.equal(parseServerAddress('10.example.org')?.base, 'https://10.example.org');
assert.equal(parseServerAddress('127.0.0.1.example.org/#invite=abc')?.base, 'https://127.0.0.1.example.org');
assert.equal(parseServerAddress('http://chat.example')?.base, 'http://chat.example');
assert.equal(parseServerAddress('ftp://chat.example'), null);
console.log('ok');
