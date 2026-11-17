// Self-check for desktopOffer and newerVersion in src/lib/protocol.ts: `node scripts/desktop.check.mjs`.
import assert from 'node:assert/strict';
import { desktopOffer, newerVersion, shouldNotice } from '../src/lib/protocol.ts';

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
assert.equal(desktopOffer(info(pkg({ sha256: 'a'.repeat(63) })), base), null);
assert.equal(desktopOffer({ id: 'x', name: 'x', open: true, version: '1' }, base), null);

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
console.log('ok');
