// The release key's side of the updater (update.js has the app's side).
//
//   node sign.mjs keygen <private-key-file>   makes the key; prints what goes into RELEASE_KEY
//   node sign.mjs check                       fails unless update.js holds a usable RELEASE_KEY
//   node sign.mjs sign <package>...           writes <package>.sig beside each package
//
// `sign` takes the private key from the variable SCHATTER_RELEASE_KEY (the PEM itself) or from
// the file SCHATTER_RELEASE_KEY_FILE names. What it writes is held against RELEASE_KEY first, so
// a release signed with another key than the app knows fails here and not at its users.
import { createHash, createPrivateKey, generateKeyPairSync, sign } from 'node:crypto';
import { createReadStream, readFileSync, statSync, writeFileSync } from 'node:fs';
import path from 'node:path';
import { RELEASE_KEY, releaseKey, signedBy, signedText } from './update.js';

const fail = (why) => {
  console.error(why);
  process.exit(1);
};
const [command, ...args] = process.argv.slice(2);

if (command === 'keygen' && args.length === 1) {
  const { publicKey, privateKey } = generateKeyPairSync('ed25519');
  // `wx`: a key that is there is never written over.
  writeFileSync(args[0], privateKey.export({ type: 'pkcs8', format: 'pem' }), { flag: 'wx', mode: 0o600 });
  console.log(publicKey.export({ type: 'spki', format: 'der' }).subarray(-32).toString('hex'));
} else if (command === 'check' && !args.length) {
  if (!releaseKey(RELEASE_KEY)) fail('desktop/update.js holds no RELEASE_KEY: the app could never update itself (README.md, "Desktop app: releases")');
} else if (command === 'sign' && args.length) {
  if (!releaseKey(RELEASE_KEY)) fail('desktop/update.js holds no RELEASE_KEY');
  const { SCHATTER_RELEASE_KEY: pem, SCHATTER_RELEASE_KEY_FILE: from } = process.env;
  if (!pem && !from) fail('no private key: set SCHATTER_RELEASE_KEY or SCHATTER_RELEASE_KEY_FILE');
  const key = createPrivateKey(pem || readFileSync(from));
  if (key.asymmetricKeyType !== 'ed25519') fail('the private key is not an Ed25519 key');
  for (const at of args) {
    const file = path.basename(at);
    const version = /^Schatter-(\d{1,6}\.\d{1,6}\.\d{1,6})(?:\.AppImage|-setup\.exe)$/.exec(file)?.[1];
    if (!version) fail(`${file} is not the name of a package`);
    const hash = createHash('sha256');
    for await (const chunk of createReadStream(at)) hash.update(chunk);
    const o = { file, version, size: statSync(at).size, sha256: hash.digest('hex') };
    const sig = sign(null, signedText(o), key).toString('hex');
    if (!signedBy(o, sig, RELEASE_KEY)) fail('the private key does not belong to the RELEASE_KEY in desktop/update.js');
    writeFileSync(`${at}.sig`, `${sig}\n`);
    console.log(`${file}.sig`);
  }
} else {
  fail('usage: node sign.mjs keygen <private-key-file> | check | sign <package>...');
}
