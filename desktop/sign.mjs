// The release key's side of the updater (update.js has the app's side).
//
//   node sign.mjs keygen <private-key-file>   makes the key; prints what goes into RELEASE_KEY
//   node sign.mjs check                       fails unless update.js holds a usable RELEASE_KEY
//   node sign.mjs sign <package>...           writes <package>.sig beside each package, the desktop
//                                             app's and the native client's
//   node sign.mjs agent                       lists the keys of the SSH agent that can be RELEASE_KEY
//   node sign.mjs sign --agent <package>...   signs with the one that is
//
// `--agent` is for a key that never leaves a hardware token: gpg-agent with `enable-ssh-support`
// hands out the authentication key of an OpenPGP card, and an agent signs the very bytes it is
// given, which is what the app checks. Without it, `sign` takes the private key from the variable SCHATTER_RELEASE_KEY (the PEM itself) or from
// the file SCHATTER_RELEASE_KEY_FILE names. What it writes is held against RELEASE_KEY first, so
// a release signed with another key than the app knows fails here and not at its users.
import { createHash, createPrivateKey, generateKeyPairSync, sign, verify } from 'node:crypto';
import { createReadStream, readFileSync, statSync, writeFileSync } from 'node:fs';
import net from 'node:net';
import path from 'node:path';
import { RELEASE_KEY, releaseKey, signedText } from './update.js';

const fail = (why) => {
  console.error(why);
  process.exit(1);
};
const [command, ...args] = process.argv.slice(2);

// The agent's protocol (draft-ietf-sshm-ssh-agent): every message and every text in one has its
// length in front.
const ED25519 = 'ssh-ed25519';
const text = (b) => {
  const len = Buffer.alloc(4);
  len.writeUInt32BE(Buffer.byteLength(b));
  return Buffer.concat([len, Buffer.from(b)]);
};
function* texts(b) {
  for (let at = 0; at + 4 <= b.length; ) {
    const end = at + 4 + b.readUInt32BE(at);
    if (end > b.length) throw new Error('the SSH agent answered something unreadable');
    yield b.subarray(at + 4, end);
    at = end;
  }
}
/** Asks the agent one thing. A token waits for its PIN or a touch, so there is no hurry. */
function askAgent(type, body = Buffer.alloc(0)) {
  const at = process.env.SSH_AUTH_SOCK || (process.platform === 'win32' ? '\\\\.\\pipe\\openssh-ssh-agent' : '');
  if (!at) fail('no SSH agent: SSH_AUTH_SOCK is not set (README.md, "Desktop app: releases")');
  return new Promise((done, failed) => {
    let got = Buffer.alloc(0);
    const socket = net.connect(at, () => socket.write(text(Buffer.concat([Buffer.from([type]), body]))));
    socket.on('error', failed);
    socket.on('close', () => failed(new Error('the SSH agent hung up')));
    socket.on('data', (b) => {
      got = Buffer.concat([got, b]);
      if (got.length < 5 || got.length < 4 + got.readUInt32BE(0)) return;
      done({ type: got[4], body: got.subarray(5, 4 + got.readUInt32BE(0)) });
      socket.destroy();
    });
  });
}
/** The agent's Ed25519 keys: as RELEASE_KEY has them, as the agent names them, and their label. */
async function agentKeys() {
  const { type, body } = await askAgent(11);
  if (type !== 12) fail('the SSH agent does not list its keys');
  const all = [...texts(body.subarray(4))];
  const keys = [];
  for (let i = 0; i + 1 < all.length; i += 2) {
    const [kind, key] = texts(all[i]);
    if (kind?.toString() === ED25519 && key?.length === 32) keys.push({ hex: key.toString('hex'), blob: all[i], label: all[i + 1].toString() });
  }
  return keys;
}
async function agentSigner() {
  const mine = (await agentKeys()).find((k) => k.hex === RELEASE_KEY.toLowerCase());
  if (!mine) fail('the SSH agent does not hold the RELEASE_KEY of desktop/update.js. Is the token plugged in? `node sign.mjs agent` lists what it holds');
  return async (data) => {
    const { type, body } = await askAgent(13, Buffer.concat([text(mine.blob), text(data), Buffer.alloc(4)]));
    if (type !== 14) fail('the SSH agent did not sign (no PIN, no touch, or refused)');
    const [answer] = texts(body);
    const [kind, sig] = texts(answer);
    if (kind.toString() !== ED25519) fail('the SSH agent signed with another kind of key');
    return sig;
  };
}
function fileSigner() {
  const { SCHATTER_RELEASE_KEY: pem, SCHATTER_RELEASE_KEY_FILE: from } = process.env;
  if (!pem && !from) fail('no private key: set SCHATTER_RELEASE_KEY or SCHATTER_RELEASE_KEY_FILE, or sign with --agent');
  const key = createPrivateKey(pem || readFileSync(from));
  if (key.asymmetricKeyType !== 'ed25519') fail('the private key is not an Ed25519 key');
  return (data) => sign(null, data, key);
}

if (command === 'keygen' && args.length === 1) {
  const { publicKey, privateKey } = generateKeyPairSync('ed25519');
  // `wx`: a key that is there is never written over.
  writeFileSync(args[0], privateKey.export({ type: 'pkcs8', format: 'pem' }), { flag: 'wx', mode: 0o600 });
  console.log(publicKey.export({ type: 'spki', format: 'der' }).subarray(-32).toString('hex'));
} else if (command === 'check' && !args.length) {
  if (!releaseKey(RELEASE_KEY)) fail('desktop/update.js holds no RELEASE_KEY: the app could never update itself (README.md, "Desktop app: releases")');
} else if (command === 'agent' && !args.length) {
  const keys = await agentKeys().catch((e) => fail(e.message));
  if (!keys.length) fail('the SSH agent holds no Ed25519 key');
  for (const k of keys) console.log(`${k.hex}  ${k.label.replace(/[^\x20-\x7e]/g, '?')}`);
} else if (command === 'sign' && args.some((a) => a !== '--agent')) {
  if (!releaseKey(RELEASE_KEY)) fail('desktop/update.js holds no RELEASE_KEY');
  const signer = args.includes('--agent') ? await agentSigner().catch((e) => fail(e.message)) : fileSigner();
  for (const at of args.filter((a) => a !== '--agent')) {
    const file = path.basename(at);
    const app = /^Schatter-(\d{1,6}\.\d{1,6}\.\d{1,6})(?:\.AppImage|-setup\.exe)$/.exec(file)?.[1];
    const version = app ?? /^schatter-native-(\d{1,6}\.\d{1,6}\.\d{1,6})(?:-x86_64\.AppImage|-windows-x86_64-setup\.exe)$/.exec(file)?.[1];
    if (!version) fail(`${file} is not the name of a package that updates itself`);
    const hash = createHash('sha256');
    for await (const chunk of createReadStream(at)) hash.update(chunk);
    const o = { file, version, size: statSync(at).size, sha256: hash.digest('hex') };
    // The native client's packages, under a first line of their own (native/src/offer.rs).
    const text = app ? signedText(o) : Buffer.from(`schatter-native-v1\n${file}\n${version}\n${o.size}\n${o.sha256}`);
    const sig = (await signer(text)).toString('hex');
    if (!verify(null, text, releaseKey(RELEASE_KEY), Buffer.from(sig, 'hex'))) fail('the private key does not belong to the RELEASE_KEY in desktop/update.js');
    writeFileSync(`${at}.sig`, `${sig}\n`);
    console.log(`${file}.sig`);
  }
} else {
  fail('usage: node sign.mjs keygen <private-key-file> | check | agent | sign [--agent] <package>...');
}
