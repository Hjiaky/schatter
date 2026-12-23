// Self-check for src/lib/idfile.ts: `node scripts/idfile.check.mjs`.
import assert from 'node:assert/strict';
import { looksLikeIdentity } from '../src/lib/idfile.ts';

// What both clients write, and what carries a key by another name, is an identity file.
assert.ok(looksLikeIdentity(JSON.stringify({ type: 'schatter-identity', v: 1, secret: '5a'.repeat(32), name: 'Hedda' })));
assert.ok(looksLikeIdentity(JSON.stringify({ type: 'schatter-identity', v: 2 })));
assert.ok(looksLikeIdentity(JSON.stringify({ secret: 'x' })));
assert.ok(looksLikeIdentity(JSON.stringify({ secretKey: 'x', name: 'n' })));
// Anything else is a file like any other: it can be sent.
for (const other of ['', 'hello', '{', '[]', '[{"secret":1}]', 'null', '42', '"secret"', JSON.stringify({ type: 'note', text: 'secret' })]) {
  assert.equal(looksLikeIdentity(other), false, other);
}
console.log('idfile ok');
