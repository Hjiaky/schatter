// Self-check for what is kept of how streams ran (src/lib/streamlog.ts): `node scripts/streamlog.check.mjs`.
import assert from 'node:assert/strict';
import { StreamLog } from '../src/lib/streamlog.ts';

const log = new StreamLog();
const names = new Map([['t1', 'screen 01234567'], ['own', 'screen']]);
const report = (n, more = {}) => [
  { id: 'p', type: 'candidate-pair', timestamp: n * 5000, nominated: true, state: 'succeeded', currentRoundTripTime: 0.04, availableOutgoingBitrate: 3e6 },
  { id: 'c', type: 'codec', timestamp: n * 5000, mimeType: 'video/VP8\nforged line' },
  { id: 'i', type: 'inbound-rtp', kind: 'video', timestamp: n * 5000, trackIdentifier: 't1', codecId: 'c', frameWidth: 1920, frameHeight: 1080, framesDecoded: n * 100, totalDecodeTime: n * 0.5, bytesReceived: n * 625_000, packetsLost: n * 3, freezeCount: n, ...more },
  { id: 'other', type: 'inbound-rtp', kind: 'video', timestamp: n * 5000, trackIdentifier: 'not watched' },
  { id: 's', type: 'media-source', timestamp: n * 5000, trackIdentifier: 'own', framesPerSecond: 60 },
  { id: 'o', type: 'outbound-rtp', kind: 'video', timestamp: n * 5000, mediaSourceId: 's', rid: 'h', bytesSent: n * 1000, framesEncoded: n * 10, qualityLimitationReason: 'bandwidth' },
];
const lines = () => log.text('head').trimEnd().split('\n');

assert.ok(log.empty);
log.look(report(1), names, 'status=connected', new Date(0));
log.look(report(2), names, 'status=connected', new Date(5000));
assert.equal(lines().length, 7, 'the head, and three lines for each look');
const [, , , , line, watch, send] = lines();
assert.equal(line, '1970-01-01T00:00:05Z line status=connected rtt_s=0.04 may_send=3000000');
// What was added since the last look, not since the start.
assert.equal(watch, '1970-01-01T00:00:05Z watch screen 01234567 1920x1080 codec=video/VP8 forged line kbit=1000 decoded=100 freezes=1 lost=3 decode_ms=5');
assert.equal(send, '1970-01-01T00:00:05Z send screen size=h source_fps=60 kbit=1.6 encoded=10 held_by=bandwidth');

// It has an end, and so has a line.
for (let i = 3; i < 1000; i++) log.look(report(i, { decoderImplementation: 'x'.repeat(5000) }), names, '');
assert.equal(lines().length, 2001);
assert.ok(lines().every((l) => l.length <= 400));
console.log('streamlog ok');
