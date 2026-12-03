// Self-check for src/lib/colour.ts and the places colours go into styles: `node scripts/colour.check.mjs`.
// fix-11 (R17-1): a server's group or sound colour that carries `;` must not add declarations.
import assert from 'node:assert/strict';
import { readdirSync, readFileSync } from 'node:fs';
import { cssColour } from '../src/lib/colour.ts';

for (const ok of ['#000000', '#a1B2c3', '#FFFFFF']) assert.equal(cssColour(ok), ok);
for (const bad of [
  '#000; position: fixed; inset: 0',
  '#000;background:url(https://evil.example/x.png)',
  'red',
  '#abc',
  '#aabbccdd',
  '#aabbcc ',
  ' #aabbcc',
  '#aabbcc\n',
  'url(https://evil.example)',
  'var(--x)',
  '',
  null,
  undefined,
  5,
  { toString: () => '#aabbcc' },
]) {
  assert.equal(cssColour(bad), undefined, JSON.stringify(bad));
}

// Every `style:` that takes a colour from data goes through cssColour.
const dir = new URL('../src/components/', import.meta.url);
for (const file of readdirSync(dir).filter((f) => f.endsWith('.svelte'))) {
  const source = readFileSync(new URL(file, dir), 'utf8');
  for (const [directive] of source.matchAll(/style:[\w-]+=\{[^}]*\.colou?r\b[^}]*\}/g)) {
    assert.ok(directive.includes('cssColour('), `${file}: ${directive} takes a colour unchecked`);
  }
}
console.log('colour ok');
