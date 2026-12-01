// The app updating itself, when the user asks for it: load the package a server offers, compare
// it with what the server said about it, and put it in place of the running one. What is offered
// comes from a server by way of the page, so every part of it is checked here.
import { createHash } from 'node:crypto';
import fs from 'node:fs';
import path from 'node:path';

const VERSION = /^\d{1,6}\.\d{1,6}\.\d{1,6}$/;
/** No package is taken above this, whatever a server says (they are about 100 MB). */
export const MAX_SIZE = 1 << 30;

/** Whether version `a` is above `b`, part by part as numbers. False unless both are `n.n.n`. */
export function newer(a, b) {
  if (typeof a !== 'string' || typeof b !== 'string' || !VERSION.test(a) || !VERSION.test(b)) return false;
  const [x, y] = [a, b].map((v) => v.split('.').map(Number));
  const i = x.findIndex((n, k) => n !== y[k]);
  return i >= 0 && x[i] > y[i];
}

/**
 * The offer as checked values, or null: a newer version than `own`, over HTTPS, under the one
 * name the server hands this system's package out by, with a hash and a size within bounds.
 */
export function offerOk(offer, platform, own) {
  if (!offer || typeof offer !== 'object') return null;
  const { url, sha256, size, version } = offer;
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
  return { url: u.href, host: u.host, sha256: sha256.toLowerCase(), size, version, file };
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
