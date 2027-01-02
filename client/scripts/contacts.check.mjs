// Self-check for the contacts kept on this device (src/lib/contacts.svelte.ts):
// `node scripts/contacts.check.mjs`.
import assert from 'node:assert/strict';
import { createServer } from 'vite';
import { svelte } from '@sveltejs/vite-plugin-svelte';

const kept = new Map();
let full = false;
globalThis.localStorage = {
  getItem: (k) => kept.get(k) ?? null,
  setItem: (k, v) => {
    if (full) throw new Error('full');
    kept.set(k, v);
  },
};

const vite = await createServer({
  configFile: false,
  logLevel: 'silent',
  server: { middlewareMode: true, hmr: false, ws: false },
  appType: 'custom',
  plugins: [svelte()],
});
try {
  const { Contacts, MAX_CONTACTS, contactName } = await vite.ssrLoadModule('/src/lib/contacts.svelte.ts');
  const KEY = 'schatter.contacts';
  const [ada, eve] = ['ab'.repeat(32), 'cd'.repeat(32)];

  // By the key and nothing else: whoever takes the name is not the contact.
  const c = new Contacts();
  assert.equal(c.has(ada), false);
  assert.equal(c.save(ada, 'Ada'), true);
  assert.equal(c.has(ada), true);
  assert.equal(c.has(eve), false);
  assert.equal(c.savedAs(ada, 'Ada'), undefined);
  assert.equal(c.savedAs(ada, 'Eve'), 'Ada');
  assert.equal(c.savedAs(eve, 'Ada'), undefined);
  assert.equal(new Contacts().savedAs(ada, 'Eve'), 'Ada', 'it is there again at the next start');

  // Two windows: neither undoes what the other saved.
  const other = new Contacts();
  other.save(eve, 'Eve');
  c.save(ada, 'Ada');
  assert.deepEqual(Object.keys(JSON.parse(kept.get(KEY))).sort(), [ada, eve]);
  c.remove(eve);
  assert.equal(c.has(eve), false);
  assert.deepEqual(JSON.parse(kept.get(KEY)), { [ada]: 'Ada' });

  // A name is bounded and cleaned, and a long one is no rename of itself.
  assert.equal(contactName(`a${String.fromCodePoint(0x202e)}b`), '');
  assert.equal([...contactName('\u{1f469}'.repeat(5000))].length, 32);
  c.save(eve, 'x'.repeat(40));
  assert.equal(c.savedAs(eve, 'x'.repeat(40)), undefined);

  // Whatever lies there, it starts; what reads of it is kept.
  for (const broken of ['{', 'null', '7', '"x"', '[1]', `{"x":"Ada","__proto__":"y","${ada.toUpperCase()}":"Ada"}`]) {
    kept.set(KEY, broken);
    const b = new Contacts();
    assert.equal(b.has(ada) || b.has('x') || b.has('0') || b.has('constructor'), false, broken);
  }
  kept.set(KEY, JSON.stringify({ [ada]: 5, [eve]: 'E\nve' }));
  const odd = new Contacts();
  assert.ok(odd.has(ada) && odd.has(eve));
  assert.equal(odd.savedAs(ada, 'Ada'), undefined);
  assert.equal(odd.savedAs(eve, 'Ada'), undefined);

  // It has an end, and says so; whom it has can still be saved anew.
  const id = (n) => n.toString(16).padStart(64, '0');
  kept.set(KEY, JSON.stringify(Object.fromEntries(Array.from({ length: MAX_CONTACTS + 9 }, (_, n) => [id(n + 1), 'x']))));
  const many = new Contacts();
  assert.equal(many.has(id(MAX_CONTACTS + 1)), false);
  assert.equal(many.save(ada, 'Ada'), false);
  assert.equal(many.has(ada), false);
  assert.equal(many.save(id(1), 'y'), true);
  many.remove(id(2));
  assert.equal(many.save(ada, 'Ada'), true);

  // No room in the browser: it is not said to be saved.
  full = true;
  assert.equal(new Contacts().save(eve, 'Eve'), false);
  // Nor to be removed, where it would be back after a reload.
  const kind = new Contacts();
  assert.equal(kind.remove(ada), false);
  assert.ok(kind.has(ada) && new Contacts().has(ada));
  full = false;
  assert.equal(kind.remove(ada), true);

  // Where the server has no name for somebody, what stands in for one is not their name.
  kept.clear();
  const nameless = new Contacts();
  assert.equal(nameless.save(eve, 'cdcdcdcd…'), true);
  assert.equal(nameless.has(eve), true);
  assert.equal(nameless.savedAs(eve, 'Eve'), undefined);
} finally {
  await vite.close();
}
console.log('contacts: ok');
