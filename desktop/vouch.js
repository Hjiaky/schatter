// Servers no certificate authority vouches for: their own key does (docs/ARCHITECTURE.md →
// "Certificates without an authority"). The page cannot see a certificate, so main asks the
// server for its key's word on a connection of its own, notes which certificate it holds for, and
// lets Chromium take that one certificate for that host, for everything: the WebSocket, pictures,
// files, uploads and the app's own updates.
import { createHash, randomBytes, verify } from 'node:crypto';
import https from 'node:https';
import tls from 'node:tls';
import { releaseKey } from './update.js';

const ID = /^[0-9a-f]{64}$/;
/** Servers known at once; the one said longest ago goes first. */
const MAX_SERVERS = 256;
/** The longest answer read. */
const MAX_WORD = 1024;

/** What the server's key signs: `tls_payload` in proto/src/lib.rs. */
export const tlsPayload = (nonce, certificate) => `schatter-tls-v1\n${nonce}\n${certificate}`;

/** The id of the server whose key vouches, in `body`, for `certificate` over `nonce`; or null. */
export function wordIn(body, nonce, certificate) {
  try {
    const { server, sig } = JSON.parse(body);
    if (!ID.test(server) || typeof sig !== 'string' || !/^[0-9a-f]{128}$/.test(sig)) return null;
    return verify(null, Buffer.from(tlsPayload(nonce, certificate)), releaseKey(server), Buffer.from(sig, 'hex')) ? server : null;
  } catch {
    return null;
  }
}

let usual = null;
/** The usual authorities and the ones this computer trusts, as Chromium takes them. */
function authorities() {
  if (!usual) {
    const ca = [...tls.rootCertificates];
    try {
      ca.push(...tls.getCACertificates('system'));
    } catch {
      // A store that does not read: without it, then.
    }
    usual = tls.createSecureContext({ ca, minVersion: 'TLSv1.3' });
  }
  return usual;
}

/**
 * Asks the server at `url` (an origin) on a connection of its own: the certificate it shows
 * (SHA-256, hex), whether an authority vouches for it, and whose key does (an id or null).
 * Throws where it does not answer.
 */
export function ask(url, within = 10_000, secureContext = authorities()) {
  return new Promise((resolve, reject) => {
    const nonce = randomBytes(32).toString('hex');
    const req = https.get(
      // Nothing is told to whoever answers but the nonce, so the certificate is looked at here
      // rather than refused. `agent`: no connection of before, whose certificate was another.
      `${url}/api/tls?nonce=${nonce}`,
      { rejectUnauthorized: false, agent: false, secureContext, headers: { 'user-agent': 'schatter' } },
      (res) => {
        const certificate = createHash('sha256').update(res.socket.getPeerCertificate().raw).digest('hex');
        const authority = res.socket.authorized === true;
        // Not now, which is not no.
        if (res.statusCode === 429 || res.statusCode >= 500) return req.destroy(new Error(`status ${res.statusCode}`));
        let body = '';
        res.setEncoding('latin1');
        res.on('data', (d) => {
          body += d;
          if (body.length > MAX_WORD) end('');
        });
        const end = (text) => {
          resolve({ certificate, authority, id: res.statusCode === 200 ? wordIn(text, nonce, certificate) : null });
          req.destroy();
        };
        res.on('end', () => end(body));
        res.on('error', reject);
      },
    );
    const timer = setTimeout(() => req.destroy(new Error('too slow')), within);
    req.on('close', () => {
      clearTimeout(timer);
      reject(new Error('closed'));
    });
    req.on('error', reject);
  });
}

/** `given` as the origin of a server with HTTPS, or null. */
function origin(given) {
  try {
    const u = new URL(given);
    return typeof given === 'string' && given.length <= 300 && u.protocol === 'https:' && u.origin === given ? u : null;
  } catch {
    return null;
  }
}

/** What is known of the servers the page goes to, for as long as the app runs. */
export class Vouched {
  /** By origin: the host, the id it has to have (or null), whether only its key's word counts, the certificate last found to be its own, and whether Chromium refused one its authority vouches for here. */
  servers = new Map();

  /**
   * `askAt` is {@link ask}. `hold` is how long a refusal is held back: Chromium keeps one, by
   * certificate and host, for half an hour, and would go on refusing a server the person takes
   * meanwhile. It gives a connection up by itself after 30 seconds and keeps nothing then.
   */
  constructor(askAt = ask, hold = 35_000) {
    this.askAt = askAt;
    this.hold = hold;
  }

  /**
   * The page is about to go to `base`, whose key is `id` (null on the first visit); `byKey`: that
   * key's word let it in before, and is the only one that counts. Answers what to do:
   * `go` on, as Chromium decides or as is settled here; ask the person about a `new` server, whose
   * key is `id`; `changed`: it is another server; `none`: its key no longer vouches; `away`: no
   * answer. `look`: also where an authority was enough so far.
   */
  async lookAt(base, id, byKey, look) {
    const at = origin(base);
    if (!at || (id !== null && !ID.test(id))) return { state: 'go' };
    const before = this.servers.get(base);
    const s = { host: at.hostname.replace(/^\[|\]$/g, ''), id, byKey: byKey === true, certificate: null, refused: false };
    if (before && before.id === id && before.byKey === s.byKey) Object.assign(s, before);
    this.servers.delete(base);
    this.servers.set(base, s);
    if (this.servers.size > MAX_SERVERS) this.servers.delete(this.servers.keys().next().value);
    if (id !== null && !s.byKey && look !== true) return { state: 'go' };
    let found;
    try {
      found = await this.askAt(base);
      // Once more before that is an alarm: a server that renews its certificate just then vouches
      // for the new one while the old one is still looked at.
      if (!found.id && s.byKey) found = await this.askAt(base);
    } catch {
      // Chromium may know a way there (a proxy) that this does not.
      return { state: s.byKey ? 'away' : 'go' };
    }
    if (found.authority && !s.byKey && !s.refused) return { state: 'go' };
    if (!found.id) return { state: s.byKey ? 'none' : 'go' };
    if (id === null) return { state: 'new', id: found.id };
    if (found.id !== id) return { state: 'changed' };
    s.certificate = found.certificate;
    s.byKey = true;
    return { state: 'go' };
  }

  /** Whether the server at `base` was let in on its key's word. */
  tookKey(base) {
    return this.servers.get(base)?.byKey === true;
  }

  /** For `setCertificateVerifyProc`: 0 takes the certificate, -2 refuses it, -3 leaves it to Chromium. */
  async judge({ hostname, certificate, errorCode }, answer) {
    const host = hostname.replace(/^\[|\]$/g, '').toLowerCase();
    const at = [...this.servers].filter(([, s]) => s.host === host);
    const shown = Buffer.from(String(certificate?.fingerprint).replace(/^sha256\//, ''), 'base64').toString('hex');
    if (at.some(([, s]) => s.certificate === shown)) return answer(0);
    const fine = errorCode === 0;
    const strict = at.some(([, s]) => s.byKey);
    if (!at.length || (fine && !strict)) return answer(-3);
    // A certificate not seen before, renewed or someone else's: which port it is for is not said,
    // so each server at this host is asked.
    let word = false;
    const all = await Promise.all(at.map(([base, s]) => this.askAt(base).then((f) => ({ ...f, s }), () => null)));
    for (const found of all) {
      if (!found || found.certificate !== shown) continue;
      if (found.id) word = true;
      // Node and Chromium do not trust the same authorities everywhere; Chromium's word is the one
      // that counts, and the person is asked at the next look.
      if (found.id && !fine) found.s.refused = true;
      if (found.id && found.id === found.s.id) {
        found.s.certificate = shown;
        found.s.byKey = true;
        return answer(0);
      }
      // Another server at the same host, for which an authority is enough.
      if (fine && !found.s.byKey) return answer(-3);
    }
    // Held back too where a question was not answered: it says nothing about the server.
    if (!strict && !word && !all.includes(null)) return answer(-3);
    setTimeout(() => answer(-2), this.hold);
  }
}
