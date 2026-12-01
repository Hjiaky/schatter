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

// The same at the size a server could hand on, for every mark there is and for what else
// looks ahead: each of these took seconds while a mark that did not close was looked for
// from every mark anew. Read once, they take a few milliseconds; the bound leaves a slow
// machine room and still fails what grows with the square.
const SIZE = 120_000;
const fill = (unit) => unit.repeat(Math.ceil(SIZE / unit.length)).slice(0, SIZE);
for (const [what, hostile] of Object.entries({
  italic: fill('*a '),
  bold: fill('**a '),
  spoiler: fill('||a '),
  'every mark': fill('*a **b ||c '),
  'marks inside a span': `**x ${fill('*a ')}y**`,
  'marks eight deep': `**x ||y **z ||w **v ||u **t ||s ${fill('*a ')}s|| t** u|| v** w|| z** y|| x**`,
  code: fill('`a\n'),
  'a fence on every line': fill('```x\n'),
  'an address that ends in signs': `http://a${'!'.repeat(SIZE)}a`,
  mentions: fill('<@'),
})) {
  const before = performance.now();
  parseMarkup(hostile);
  plainText(hostile);
  const took = performance.now() - before;
  assert.ok(took < 1000, `${what}: ${Math.round(took)} ms for ${SIZE} characters`);
}
// What they parse to is what it was: nothing closes, so nothing is a span.
assert.deepEqual(parseInline('*a *b *c'), [text('*a *b *c')]);
assert.deepEqual(parseInline('*a *b* *c'), [{ t: 'i', c: [text('a *b')] }, text(' *c')]);
assert.deepEqual(parseInline('**a *b **c*'), [text('**a '), { t: 'i', c: [text('b *')] }, text('c*')]);
assert.deepEqual(parseInline('http://a!!!a!!!'), [{ t: 'link', text: 'http://a!!!a', href: 'http://a!!!a' }, text('!!!')]);
assert.deepEqual(parseMarkup('```a\n```b\nx\n```\n```c'), [{ t: 'pre', text: '```b\nx' }, { t: 'p', c: [text('```c')] }]);
console.log('markup ok');
