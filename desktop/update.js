// The app updating itself, when the user asks for it: load the package a server offers, compare
// it with what the release key signed, and put it in place of the running one. What is offered
// comes from a server by way of the page, so every part of it is checked here. A server only
// passes packages on: one that the release key did not sign is no offer.
import { createHash, createPublicKey, verify } from 'node:crypto';
import fs from 'node:fs';
import path from 'node:path';

const VERSION = /^\d{1,6}\.\d{1,6}\.\d{1,6}$/;
/** No package is taken above this, whatever a server says (they are about 100 MB). */
export const MAX_SIZE = 1 << 30;

/**
 * The public half of the key that signs releases: Ed25519, 64 hex digits, as `node sign.mjs
 * keygen` prints it. Empty: this copy takes no update from anyone.
 */
export const RELEASE_KEY = 'aaa0ef7fe730e6167d933a6f13a5e3dbc4d679bee6f00372d992e516a6f38753';

/** The key of 64 hex digits as Node wants it, or null when it is not one. */
export function releaseKey(hex) {
  if (typeof hex !== 'string' || !/^[0-9a-f]{64}$/.test(hex)) return null;
  try {
    // An Ed25519 key in SPKI is these 12 bytes and the 32 of the key.
    return createPublicKey({ key: Buffer.from(`302a300506032b6570032100${hex}`, 'hex'), format: 'der', type: 'spki' });
  } catch {
    return null;
  }
}

/**
 * What the release key signs for one package. The name says which system it is for; version and
 * name are in it so that an old package cannot be handed out as a new one.
 */
export const signedText = ({ file, version, size, sha256 }) => Buffer.from(`schatter-desktop-v1\n${file}\n${version}\n${size}\n${sha256}`);

/** Whether `sig` (128 hex digits) is the signature of `key` under the package `o`. */
export function signedBy(o, sig, key) {
  const k = releaseKey(key);
  if (!k || typeof sig !== 'string' || !/^[0-9a-f]{128}$/i.test(sig)) return false;
  try {
    return verify(null, signedText(o), k, Buffer.from(sig, 'hex'));
  } catch {
    return false;
  }
}

/** Whether version `a` is above `b`, part by part as numbers. False unless both are `n.n.n`. */
export function newer(a, b) {
  if (typeof a !== 'string' || typeof b !== 'string' || !VERSION.test(a) || !VERSION.test(b)) return false;
  const [x, y] = [a, b].map((v) => v.split('.').map(Number));
  const i = x.findIndex((n, k) => n !== y[k]);
  return i >= 0 && x[i] > y[i];
}

/**
 * The offer as checked values, or null: a newer version than `own`, over HTTPS, under the one
 * name the server hands this system's package out by, with a hash and a size within bounds, and
 * all of that signed by the release key.
 */
export function offerOk(offer, platform, own, key = RELEASE_KEY) {
  if (!offer || typeof offer !== 'object') return null;
  const { url, sha256, size, version, sig } = offer;
  if (typeof url !== 'string' || url.length > 300 || !newer(version, own)) return null;
  if (typeof sha256 !== 'string' || !/^[0-9a-f]{64}$/i.test(sha256)) return null;
  if (!Number.isSafeInteger(size) || size < 1 || size > MAX_SIZE) return null;
  let u;
  try {
    u = new URL(url);
  } catch {
    return null;
  }
  const file = platform === 'win32' ? `Schatter-${version}-setup.exe` : `Schatter-${version}.AppImage`;
  if (u.protocol !== 'https:' || u.username || u.password || u.search || u.hash || u.pathname !== `/desktop/${file}`) return null;
  const o = { url: u.href, host: u.host, sha256: sha256.toLowerCase(), size, version, file };
  return signedBy(o, sig, key) ? o : null;
}

const hashOf = async (file) => {
  const hash = createHash('sha256');
  for await (const chunk of fs.createReadStream(file)) hash.update(chunk);
  return hash.digest('hex');
};

/** Whether `file` is still the package of offer `o`. */
export async function intact(o, file) {
  try {
    return (await fs.promises.stat(file)).size === o.size && (await hashOf(file)) === o.sha256;
  } catch {
    return false;
  }
}

/**
 * Loads the package of the checked offer `o` into the new file `file`. True when it is there
 * with the size and the hash that were said; otherwise nothing is left behind. It ends when the
 * sender is silent for `idle` ms, takes longer than `whole` ms or sends more than it said.
 * `progress` hears whole per cent.
 */
export async function download(o, file, fetchFn, progress = () => {}, idle = 30_000, whole = 30 * 60_000) {
  const abort = new AbortController();
  const end = setTimeout(() => abort.abort(), whole);
  let quiet = null;
  const kick = () => {
    clearTimeout(quiet);
    quiet = setTimeout(() => abort.abort(), idle);
  };
  // Our own end, whether or not the sender's stream heeds the signal.
  const ended = new Promise((_, reject) => abort.signal.addEventListener('abort', () => reject(new Error('too slow'))));
  ended.catch(() => {});
  let out = null;
  let reader = null;
  try {
    kick();
    const res = await Promise.race([fetchFn(o.url, { redirect: 'error', credentials: 'omit', cache: 'no-store', signal: abort.signal }), ended]);
    if (res.status !== 200 || !res.body) throw new Error('not there');
    reader = res.body.getReader();
    out = await fs.promises.open(file, 'wx', 0o600);
    const hash = createHash('sha256');
    let got = 0;
    let told = -1;
    for (;;) {
      const { done, value } = await Promise.race([reader.read(), ended]);
      if (done) break;
      kick();
      got += value.length;
      if (got > o.size) throw new Error('longer than said');
      hash.update(value);
      await out.write(value);
      const part = Math.floor((got * 100) / o.size);
      if (part !== told) progress((told = part));
    }
    if (got !== o.size || hash.digest('hex') !== o.sha256) throw new Error('not what was said');
    await out.close();
    return true;
  } catch {
    abort.abort();
    reader?.cancel().catch(() => {});
    await out?.close().catch(() => {});
    // Only what this call made: a file that was there before (`wx` refused) is not ours to remove.
    if (out) fs.rmSync(file, { force: true });
    return false;
  } finally {
    clearTimeout(end);
    clearTimeout(quiet);
  }
}

/**
 * Linux: puts the loaded AppImage `file` where the running one (`current`) is and gives the path
 * to start. A package still under the name it was released by takes the new version's name, so
 * the name keeps telling the truth; one the user named stays under that name.
 */
export function placeAppImage(file, current, own, version) {
  const named = path.basename(current) === `Schatter-${own}.AppImage`;
  const dest = named ? path.join(path.dirname(current), `Schatter-${version}.AppImage`) : current;
  fs.chmodSync(file, 0o755);
  fs.renameSync(file, dest);
  if (dest !== current) fs.rmSync(current, { force: true });
  return dest;
}
