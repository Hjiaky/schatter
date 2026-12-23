// Self-check for src/lib/markup.ts: `node scripts/markup.check.mjs`.
import assert from 'node:assert/strict';
import { readFileSync } from 'node:fs';
import { MAX_PIECES, linkLabel, parseInline, parseMarkup, plainText } from '../src/lib/markup.ts';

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

// fix-11: hostile markup is linear, bounded, and cannot draw one address as another.
{
  // The fastest of a few runs, so that a busy machine does not fail the check.
  const fastest = (f) => {
    let best = Infinity;
    for (let k = 0; k < 5; k++) {
      const t0 = performance.now();
      f();
      best = Math.min(best, performance.now() - t0);
    }
    return best;
  };
  // R23-1, R23-2, R23-4, R17-2: shapes that were quadratic, at the 10 000 characters the native
  // client reads (the server allows 4000). Each was 50-150 ms; linear, each is a few.
  const shapes = {
    'marks that never close': '*a '.repeat(3333),
    'bold that never closes': '**a '.repeat(2500),
    'spoilers that never close': '||a '.repeat(2500),
    'nested, then never closing': '*a'.repeat(8) + '*a '.repeat(3325),
    'punctuation after an address': 'https://a' + '.'.repeat(10000) + 'a',
    'runs of trailing punctuation': 'https://a' + '.|*)'.repeat(2500) + 'a',
    'fences that never close': '```x\n'.repeat(2000),
    'addresses the web refuses': 'http://['.repeat(1250),
  };
  for (const [name, text] of Object.entries(shapes)) {
    const ms = fastest(() => parseMarkup(text));
    assert.ok(ms < 20, `${name}: ${ms.toFixed(1)} ms for ${text.length} characters`);
    const plain = fastest(() => plainText(text));
    assert.ok(plain < 20, `${name} (plainText): ${plain.toFixed(1)} ms`);
  }
  // Doubling the text about doubles the time, whatever the machine (quadratic would be 4x).
  const small = fastest(() => parseMarkup('*a '.repeat(4000)));
  const large = fastest(() => parseMarkup('*a '.repeat(16000)));
  assert.ok(large < 8 * small + 5, `4x the text took ${(large / small).toFixed(1)}x the time`);

  // A message makes at most MAX_PIECES formatted pieces; the rest is text.
  const pieces = (nodes) => nodes.reduce((n, x) => n + (x.t === 'text' ? 0 : 1 + (x.c ? pieces(x.c) : 0)), 0);
  const count = (content) => parseMarkup(content).reduce((n, b) => n + (b.t === 'pre' ? 1 : pieces(b.c)), 0);
  for (const content of ['||a'.repeat(1333), '*a'.repeat(2000), '`a` '.repeat(1000), 'http://a.b '.repeat(363),
    `<@${'a'.repeat(64)}>`.repeat(59), '**'.repeat(8) + 'a' + '*x'.repeat(1990), '> *a*\nb\n'.repeat(500)]) {
    assert.ok(count(content) <= MAX_PIECES, `${count(content)} pieces from ${JSON.stringify(content.slice(0, 20))}`);
  }
  assert.ok(count('*a* '.repeat(MAX_PIECES)) === MAX_PIECES, 'an honest message keeps its marks');
  assert.equal(plainText('*a* '.repeat(MAX_PIECES + 1)), `${'a '.repeat(MAX_PIECES)}*a*`);

  // R17-3, R23-3, R23-5: a direction control ends an address; none is ever inside a link.
  const link = (url) => ({ t: 'link', text: url, href: url });
  const rlo = '\u202e';
  assert.deepEqual(parseInline(`see https://files.example/report${rlo}fdp.exe now`), [
    text('see '),
    link('https://files.example/report'),
    text(`${rlo}fdp.exe now`),
  ]);
  assert.deepEqual(parseInline(`${rlo}https://evil.example/moc.knab.www//:sptth`), [
    text(rlo),
    link('https://evil.example/moc.knab.www//:sptth'),
  ]);
  for (const c of ['\u061c', '\u200e', '\u200f', '\u202a', '\u202b', '\u202c', '\u202d', '\u202e', '\u2066', '\u2067', '\u2068', '\u2069']) {
    assert.deepEqual(parseInline(`http://a.b/x${c}y`), [link('http://a.b/x'), text(`${c}y`)], `U+${c.codePointAt(0).toString(16)}`);
    assert.deepEqual(parseInline(`http://${c}x`), [text(`http://${c}x`)]);
  }
  // R17-4: a host that is not plain ASCII is shown as the browser goes to it.
  assert.equal(linkLabel('https://\u0430\u0440\u0440\u04cf\u0435.com/login'), 'https://xn--80ak6aa92e.com/login');
  assert.equal(linkLabel('https://b\u00fccher.example/Stra\u00dfe?q=\u00fc'), 'https://xn--bcher-kva.example/Stra\u00dfe?q=\u00fc');
  assert.equal(linkLabel('https://a.example/\u00fc'), 'https://a.example/\u00fc');
  assert.equal(linkLabel('HTTP://\uff47oogle.com'), 'HTTP://google.com');
  assert.equal(linkLabel('https://\u00fc@bank.example'), 'https://%C3%BC@bank.example');

  // R23-6..8: what the native client (native/src/ui/markup.rs) reads the same way.
  // A word starts after anything but a letter, digit (any script) or `_`.
  for (const before of ['\u00df', '\u4e2d', '\u{1d688}', '_', '9', '\u0661']) {
    assert.deepEqual(parseInline(`${before}http://a.b`), [text(`${before}http://a.b`)], before);
  }
  assert.deepEqual(parseInline('(http://a.b)'), [text('('), link('http://a.b'), text(')')]);
  // Whitespace is Unicode's White_Space: NEL is, U+FEFF is not.
  assert.deepEqual(parseInline('http://x\ufeff y'), [link('http://x\ufeff'), text(' y')]);
  assert.deepEqual(parseInline('http://x\u0085y'), [link('http://x'), text('\u0085y')]);
  assert.deepEqual(parseInline('*a\u0085*'), [text('*a\u0085*')]);
  assert.deepEqual(parseInline('*a\ufeff*'), [{ t: 'i', c: [text('a\ufeff')] }]);
  assert.equal(parseMarkup('```\nx\n```\ufeff')[0].t, 'p');
  assert.deepEqual(parseMarkup('```\nx\n```\u0085'), [{ t: 'pre', text: 'x' }]);
  assert.equal(plainText('a\u0085b\ufeffc'), 'a b\ufeffc');
  // An address is skipped whole only where it would be one: at a word start, with more than
  // punctuation after the scheme.
  assert.deepEqual(parseInline('http://*****'), [text('http://'), { t: 'b', c: [text('*')] }]);
  assert.deepEqual(parseInline('nhttp://x*|*'), [text('nhttp://x'), { t: 'i', c: [text('|')] }]);
  // One that the browser's parser refuses stays text, whole.
  assert.deepEqual(parseInline('http://[*a*'), [text('http://[*a*')]);
}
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

// The vectors the native client's tests read (`native/src/ui/markup.rs`): what this parser makes
// of each text. After a change to markup.ts: `node scripts/markup-vectors.gen.mjs`.
{
  const { vectors } = await import('./markup-vectors.gen.mjs');
  const file = readFileSync(new URL('./markup.vectors.json', import.meta.url), 'utf8').trimEnd();
  assert.deepEqual(JSON.parse(file), JSON.parse(JSON.stringify(vectors)), 'markup.vectors.json is out of date');
}
console.log('markup ok');
