// What the app takes a server's own key's word for (vouch.js), against servers that lie: with no
// Electron, `node vouch.check.mjs`. That Chromium heeds it is check.mjs's `vouch`. Needs openssl.
import assert from 'node:assert/strict';
import { execFileSync } from 'node:child_process';
import { createHash, generateKeyPairSync, sign, X509Certificate } from 'node:crypto';
import { mkdtempSync, readFileSync, rmSync } from 'node:fs';
import https from 'node:https';
import tls from 'node:tls';
import { tmpdir } from 'node:os';
import { join } from 'node:path';
import { ask, tlsPayload, Vouched, wordIn } from './vouch.js';

const dir = mkdtempSync(join(tmpdir(), 'schatter-vouch-'));
const made = (name) => {
  const [key, cert] = ['key', 'cert'].map((f) => join(dir, `${name}-${f}.pem`));
  execFileSync('openssl', ['req', '-x509', '-newkey', 'ec', '-pkeyopt', 'ec_paramgen_curve:P-256', '-nodes', '-keyout', key, '-out', cert, '-days', '30', '-subj', '/CN=localhost', '-addext', 'subjectAltName=IP:127.0.0.1'], { stdio: 'ignore' });
  const pem = { key: readFileSync(key), cert: readFileSync(cert) };
  const hash = createHash('sha256').update(new X509Certificate(pem.cert).raw).digest('hex');
  return { ...pem, hash };
};
const person = () => {
  const { publicKey, privateKey } = generateKeyPairSync('ed25519');
  const id = publicKey.export({ format: 'der', type: 'spki' }).subarray(-32).toString('hex');
  return { id, sign: (text) => sign(null, Buffer.from(text), privateKey).toString('hex') };
};
const [its, renewed, theirs] = ['its', 'renewed', 'theirs'].map(made);
const [server, other] = [person(), person()];
const vouching = (who, hash) => (nonce, res) => res.end(JSON.stringify({ server: who.id, sig: who.sign(tlsPayload(nonce, hash)) }));
const no = (status) => (_nonce, res) => res.writeHead(status).end();

const heard = [];
let answer = null;
const host = https.createServer({ key: its.key, cert: its.cert }, (req, res) => {
  heard.push(req.url);
  answer(new URL(req.url, 'https://x').searchParams.get('nonce'), res);
});
const now = (pair, how) => {
  host.setSecureContext({ key: pair.key, cert: pair.cert });
  answer = how;
};
await new Promise((r) => host.listen(0, '127.0.0.1', r));
const base = `https://127.0.0.1:${host.address().port}`;
// What Chromium shows for a certificate, and what comes of it; `held` where nothing did yet.
const judged = (v, pair, errorCode = -202, hostname = '127.0.0.1') =>
  new Promise((done) => {
    v.judge({ hostname, errorCode, certificate: { fingerprint: `sha256/${Buffer.from(pair.hash, 'hex').toString('base64')}` } }, done);
    setTimeout(() => done('held'), 400);
  });
const fresh = (within, context) => new Vouched((url) => ask(url, within, context), 5_000);

const checks = {
  async 'a word is one server’s, for one certificate and one nonce'() {
    const nonce = 'ab'.repeat(32);
    const body = (o) => JSON.stringify({ server: server.id, sig: server.sign(tlsPayload(nonce, its.hash)), ...o });
    assert.equal(wordIn(body(), nonce, its.hash), server.id);
    assert.equal(wordIn(body(), 'cd'.repeat(32), its.hash), null);
    assert.equal(wordIn(body(), nonce, theirs.hash), null);
    for (const wrong of [body({ server: other.id }), body({ server: 5 }), body({ sig: [] }), body({ sig: '' }), 'null', '', '<html>', '[]']) assert.equal(wordIn(wrong, nonce, its.hash), null, wrong);
  },
  async 'a new server is asked about, and taken once its key is'() {
    now(its, vouching(server, its.hash));
    const v = fresh();
    assert.deepEqual(await v.lookAt(base, null, false, false), { state: 'new', id: server.id });
    assert.equal(await judged(v, its), 'held', 'taken before the person said so');
    assert.deepEqual(await v.lookAt(base, server.id, true, false), { state: 'go' });
    assert.ok(v.tookKey(base));
    heard.length = 0;
    assert.equal(await judged(v, its), 0);
    assert.deepEqual(heard, [], 'asked twice for one certificate');
    // Another host with the same certificate is another matter.
    assert.equal(await judged(v, its, -202, 'example.org'), -3);
  },
  async 'a renewed certificate is asked about and taken'() {
    now(its, vouching(server, its.hash));
    const v = fresh();
    await v.lookAt(base, server.id, true, false);
    now(renewed, vouching(server, renewed.hash));
    assert.equal(await judged(v, renewed), 0);
  },
  async 'whoever is in between is refused, with an authority or without'() {
    now(its, vouching(server, its.hash));
    const v = fresh();
    await v.lookAt(base, server.id, true, false);
    const old = server.sign(tlsPayload('ab'.repeat(32), theirs.hash));
    const lies = {
      none: [vouching(server, its.hash), (_n, res) => res.end(JSON.stringify({ server: server.id, sig: old })), no(404), (_n, res) => res.end('x'.repeat(100_000))],
      changed: [vouching(other, theirs.hash)],
      away: [no(503), no(429), (_n, res) => res.destroy()],
    };
    for (const [state, hows] of Object.entries(lies))
      for (const how of hows) {
        now(theirs, how);
        // errorCode 0: an authority vouches for theirs.
        for (const code of [-202, 0]) assert.equal(await judged(v, theirs, code), 'held', `${state} ${how}`);
        assert.equal((await v.lookAt(base, server.id, true, false)).state, state, String(how));
      }
    now(theirs, () => {});
    assert.equal((await fresh(200).lookAt(base, server.id, true, false)).state, 'away');
  },
  async 'a certificate renewed between the two looks is no alarm'() {
    let asked = 0;
    now(its, (nonce, res) => vouching(server, asked++ ? its.hash : renewed.hash)(nonce, res));
    assert.deepEqual(await fresh().lookAt(base, server.id, true, false), { state: 'go' });
    assert.equal(asked, 2);
  },
  async 'a question that is not answered is no refusal for Chromium to keep'() {
    const v = fresh();
    await v.lookAt(base, server.id, false, false);
    for (const how of [no(503), no(429), (_n, res) => res.destroy()]) {
      now(its, how);
      assert.equal(await judged(v, its), 'held', String(how));
    }
    now(its, vouching(server, its.hash));
    assert.equal(await judged(v, its), 0);
  },
  async 'an authority Chromium does not know is none, and the person is asked'() {
    const context = tls.createSecureContext({ ca: its.cert });
    now(its, vouching(server, its.hash));
    for (const [id, state] of [[null, { state: 'new', id: server.id }], [other.id, { state: 'changed' }]]) {
      const v = fresh(5_000, context);
      assert.deepEqual(await v.lookAt(base, id, false, true), { state: 'go' });
      assert.equal(await judged(v, its), 'held');
      assert.deepEqual(await v.lookAt(base, id, false, true), state);
    }
  },
  async 'a refusal is given in the end'() {
    now(theirs, vouching(other, theirs.hash));
    const v = new Vouched(ask, 50);
    await v.lookAt(base, server.id, false, false);
    assert.equal(await judged(v, theirs), -2);
  },
  async 'where an authority vouches, or nobody does, all is as it was'() {
    const context = tls.createSecureContext({ ca: its.cert });
    now(its, vouching(server, its.hash));
    const v = fresh(5_000, context);
    for (const id of [null, server.id]) {
      assert.deepEqual(await v.lookAt(base, id, false, true), { state: 'go' });
      assert.ok(!v.tookKey(base));
      assert.equal(await judged(v, its, 0), -3);
    }
    // It knows the server and its authority's word ran out: the key's does.
    assert.equal(await judged(v, its, -201), 0);
    assert.ok(v.tookKey(base));
    // From then on nothing else does.
    now(theirs, no(404));
    assert.equal(await judged(v, theirs, 0), 'held');
    // An older server.
    now(its, no(404));
    const w = fresh();
    assert.deepEqual(await w.lookAt(base, null, false, false), { state: 'go' });
    assert.equal(await judged(w, its), -3);
    // None the page named.
    assert.equal(await judged(fresh(), its), -3);
  },
  async 'what the page names is an origin with HTTPS, and there is an end to them'() {
    const v = new Vouched(async () => assert.fail('asked'));
    for (const bad of ['http://a.example', 'https://a.example/x', 'https://u@a.example', 'nonsense', 5, null, `https://${'a'.repeat(300)}.example`]) assert.deepEqual(await v.lookAt(bad, server.id, true, true), { state: 'go' });
    assert.deepEqual(await v.lookAt('https://a.example', 'short', true, true), { state: 'go' });
    assert.equal(v.servers.size, 0);
    for (let i = 0; i < 300; i++) await v.lookAt(`https://a${i}.example`, server.id, false, false);
    assert.equal(v.servers.size, 256);
  },
};
let failed = 0;
for (const [name, check] of Object.entries(checks)) {
  try {
    await check();
    console.log(`ok ${name}`);
  } catch (e) {
    failed++;
    console.error(`FAIL ${name}\n${e.stack}`);
  }
}
rmSync(dir, { recursive: true, force: true });
process.exit(failed ? 1 : 0);
