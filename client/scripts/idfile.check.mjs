// Self-check for src/lib/idfile.ts: `node scripts/idfile.check.mjs`.
import assert from 'node:assert/strict';
import { readFileSync } from 'node:fs';
import { IdFileError, lockIdFile, looksLikeIdentity, openLocked, passwordProblem, readIdFile } from '../src/lib/idfile.ts';

// What both clients write, and what carries a key by another name, is an identity file.
assert.ok(looksLikeIdentity(JSON.stringify({ type: 'schatter-identity', v: 1, secret: '5a'.repeat(32), name: 'Hedda' })));
assert.ok(looksLikeIdentity(JSON.stringify({ type: 'schatter-identity', v: 2 })));
assert.ok(looksLikeIdentity(JSON.stringify({ secret: 'x' })));
assert.ok(looksLikeIdentity(JSON.stringify({ secretKey: 'x', name: 'n' })));
// Anything else is a file like any other: it can be sent.
for (const other of ['', 'hello', '{', '[]', '[{"secret":1}]', 'null', '42', '"secret"', JSON.stringify({ type: 'note', text: 'secret' })]) {
  assert.equal(looksLikeIdentity(other), false, other);
}

// The files core/tests/idfile.rs is held to as well: each side opens what the other wrote, and
// writes the same bytes.
const vectors = JSON.parse(readFileSync(new URL('../../core/tests/identity-files.json', import.meta.url), 'utf8'));
const why = (fn) => {
  try {
    fn();
  } catch (e) {
    assert.ok(e instanceof IdFileError, String(e));
    return e.key;
  }
  return null;
};
for (const v of vectors.password) {
  const { locked } = readIdFile(JSON.stringify(v.file));
  assert.equal(locked.pub, v.file.pub, v.what);
  for (const password of [v.password, ...v.also]) {
    assert.equal(openLocked(locked, password), v.secret, v.what);
    const { m, t, p, salt, nonce } = v;
    const made = lockIdFile({ secret: v.secret, pub: v.file.pub, name: v.name }, password, { cost: { m, t, p }, salt, nonce });
    assert.deepEqual(JSON.parse(made), v.file, v.what);
  }
}
for (const v of vectors.keyring) assert.equal(why(() => openLocked(readIdFile(JSON.stringify(v.file)).locked, '12345678')), 'core.identity.elsewhere', v.what);
for (const v of vectors.refused) assert.equal(why(() => readIdFile(v.text)), v.why, v.what);
for (const v of vectors.shut) assert.equal(why(() => openLocked(readIdFile(v.text).locked, v.password)), v.why, v.what);
// Text that is no text, which only JavaScript can hold: refused, as the other clients refuse it.
assert.equal(why(() => readIdFile(JSON.stringify({ ...vectors.password[1].file, name: '\ud800' }))), 'core.identity.damaged');
assert.deepEqual(readIdFile(JSON.stringify({ type: 'schatter-identity', v: 1, secret: '5A'.repeat(32) })), { secret: '5a'.repeat(32), name: '' });

// Neither too short nor cut: by characters, not by bytes.
for (const [password, problem] of [
  ['', 'Short'],
  ['1234567', 'Short'],
  ['ü🔑üüüüü', 'Short'],
  ['x'.repeat(257), 'Long'],
  ['\ufdfa'.repeat(15), 'Long'],
  ['x'.repeat(10_000_000), 'Long'],
]) {
  assert.equal(passwordProblem(password), `core.identity.password${problem}`);
}
assert.equal(passwordProblem('12345678'), null);
assert.equal(passwordProblem('x'.repeat(256)), null);

// A new file has a salt and a nonce of its own.
const own = { secret: vectors.password[0].secret, pub: vectors.password[0].file.pub, name: 'Mo' };
const [one, two] = [lockIdFile(own, 'a password of mine'), lockIdFile(own, 'a password of mine')].map((x) => JSON.parse(x));
assert.ok(one.nonce !== two.nonce && one.kdf.salt !== two.kdf.salt && !JSON.stringify(one).includes(own.secret));
assert.equal(openLocked(readIdFile(JSON.stringify(one)).locked, 'a password of mine'), own.secret);
console.log('idfile ok');
