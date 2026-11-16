// Self-check for src/lib/markup.ts: `node scripts/markup.check.mjs`.
import assert from 'node:assert/strict';
import { parseInline, parseMarkup, plainText } from '../src/lib/markup.ts';

const text = (s) => ({ t: 'text', text: s });

assert.deepEqual(parseInline('plain'), [text('plain')]);
assert.deepEqual(parseInline('a **b** c'), [text('a '), { t: 'b', c: [text('b')] }, text(' c')]);
assert.deepEqual(parseInline('*i* and ||s||'), [
  { t: 'i', c: [text('i')] },
  text(' and '),
  { t: 'spoiler', c: [text('s')] },
]);
assert.deepEqual(parseInline('**a *b* c**'), [
  { t: 'b', c: [text('a '), { t: 'i', c: [text('b')] }, text(' c')] },
]);
// Nothing is parsed inside code; unclosed marks stay as typed.
assert.deepEqual(parseInline('`**x**`'), [{ t: 'code', text: '**x**' }]);
assert.deepEqual(parseInline('2 * 3 * 4'), [text('2 * 3 * 4')]);
assert.deepEqual(parseInline('**open'), [text('**open')]);
assert.deepEqual(parseInline('a ` b'), [text('a ` b')]);
// Addresses become links, whole, and only http(s).
assert.deepEqual(parseInline('see https://a.example/x_*y*_z.'), [
  text('see '),
  { t: 'link', text: 'https://a.example/x_*y*_z', href: 'https://a.example/x_*y*_z' },
  text('.'),
]);
assert.deepEqual(parseInline('javascript:alert(1)'), [text('javascript:alert(1)')]);
assert.deepEqual(parseInline('**https://a.example**'), [
  { t: 'b', c: [{ t: 'link', text: 'https://a.example', href: 'https://a.example' }] },
]);
// Markup is data: angle brackets are text like any other.
assert.deepEqual(parseInline('<img src=x onerror=alert(1)>'), [text('<img src=x onerror=alert(1)>')]);

assert.deepEqual(parseMarkup('a\nb\n> q1\n> q2\nc'), [
  { t: 'p', c: [text('a\nb')] },
  { t: 'quote', c: [text('q1\nq2')] },
  { t: 'p', c: [text('c')] },
]);
assert.deepEqual(parseMarkup('x\n```rust\nlet *a* = 1;\n```\ny'), [
  { t: 'p', c: [text('x')] },
  { t: 'pre', text: 'let *a* = 1;' },
  { t: 'p', c: [text('y')] },
]);
// A fence that never closes is ordinary text.
assert.deepEqual(parseMarkup('```\nopen'), [{ t: 'p', c: [text('```\nopen')] }]);
assert.equal(plainText('**hi** ||secret||\n> there `x`'), 'hi ▒▒▒ there x');

// Hostile input stays cheap.
const start = performance.now();
parseMarkup('*'.repeat(4000));
parseMarkup('**a '.repeat(1000));
parseMarkup('`'.repeat(4000));
assert.ok(performance.now() - start < 500, 'parsing must not blow up');
console.log('markup ok');
