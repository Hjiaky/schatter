// Self-check for src/lib/format.ts: `node scripts/format.check.mjs`.
import assert from 'node:assert/strict';
import { FORMATS, format, formatted } from '../src/lib/format.ts';
import { parseMarkup } from '../src/lib/markup.ts';

/** `text` with the selection written as [ ], after the format `kind`; the result written the same way. */
function press(kind, marked) {
  const start = marked.indexOf('[');
  const end = marked.indexOf(']') - 1;
  const text = marked.replace('[', '').replace(']', '');
  const e = format(text, start, end, kind);
  const out = text.slice(0, e.from) + e.insert + text.slice(e.to);
  return out.slice(0, e.start) + '[' + out.slice(e.start, e.end) + ']' + out.slice(e.end);
}

// Around the selection, which stays selected; a second press takes the marks away again.
assert.equal(press('bold', 'a [b] c'), 'a **[b]** c');
assert.equal(press('bold', 'a **[b]** c'), 'a [b] c');
assert.equal(press('italic', '[b]'), '*[b]*');
assert.equal(press('italic', '*[b]*'), '[b]');
assert.equal(press('spoiler', 'a [b]'), 'a ||[b]||');
assert.equal(press('spoiler', 'a ||[b]||'), 'a [b]');
assert.equal(press('code', '[x = 1]'), '`[x = 1]`');
assert.equal(press('code', '`[x = 1]`'), '[x = 1]');

// A mark hugs its words, or markup.ts reads nothing: whitespace stays outside.
assert.equal(press('bold', 'a[ b ]c'), 'a **[b]** c');

// Nothing selected: the marks, and the caret between them; pressed again, they are gone.
assert.equal(press('bold', 'a []'), 'a **[]**');
assert.equal(press('bold', 'a **[]**'), 'a []');
assert.equal(press('italic', '[]'), '*[]*');
assert.equal(press('italic', '*[]*'), '[]');
assert.equal(press('bold', '[  ]'), '  **[]**');

// Bold and italic share a character and still do not take each other's marks.
assert.equal(press('italic', '**[b]**'), '***[b]***');
assert.equal(press('italic', '***[b]***'), '**[b]**');
assert.equal(press('bold', '***[b]***'), '*[b]*');
assert.equal(press('bold', '*[b]*'), '***[b]***');
assert.equal(press('bold', '**[]**'), '[]');
assert.equal(press('italic', '**[]**'), '***[]***');

// A code block: the fences on lines of their own.
assert.equal(press('block', '[a\nb]'), '```\n[a\nb]\n```');
assert.equal(press('block', 'x [a] y'), 'x \n```\n[a]\n```\n y');
assert.equal(press('block', '[]'), '```\n[]\n```');

// A quote: every line the selection touches, and off again when all of them are quoted.
assert.equal(press('quote', 'a[]b'), '> ab[]');
assert.equal(press('quote', 'one\nt[wo\nth]ree\nfour'), 'one\n[> two\n> three]\nfour');
assert.equal(press('quote', 'one\n[> two\n> three]\nfour'), 'one\n[two\nthree]\nfour');
assert.equal(press('quote', '[one\n]two'), '[> one]\ntwo');
assert.equal(press('quote', '[> one\ntwo]'), '[> > one\n> two]');
assert.equal(press('quote', '[]'), '> []');
assert.equal(press('quote', '>[]'), '[]');

// A selection from nowhere changes the text somewhere, and never outside it.
for (const { id } of FORMATS) {
  for (const [s, e] of [[-5, 99], [99, -5], [NaN, NaN], [3, 1]]) {
    const edit = format('abc', s, e, id);
    for (const n of [edit.from, edit.to, edit.start, edit.end]) assert.ok(Number.isInteger(n) && n >= 0, `${id} ${s} ${e}`);
    assert.ok(edit.from <= edit.to && edit.to <= 3 && edit.start <= edit.end);
  }
}

// What a button puts down is read by markup.ts as what the button says.
const made = (kind, marked) => parseMarkup(press(kind, marked).replace('[', '').replace(']', ''));
assert.deepEqual(made('bold', '[b]'), [{ t: 'p', c: [{ t: 'b', c: [{ t: 'text', text: 'b' }] }] }]);
assert.deepEqual(made('italic', '[b]'), [{ t: 'p', c: [{ t: 'i', c: [{ t: 'text', text: 'b' }] }] }]);
assert.deepEqual(made('spoiler', '[b]'), [{ t: 'p', c: [{ t: 'spoiler', c: [{ t: 'text', text: 'b' }] }] }]);
assert.deepEqual(made('code', '[b]'), [{ t: 'p', c: [{ t: 'code', text: 'b' }] }]);
assert.deepEqual(made('block', 'a [b] c'), [{ t: 'p', c: [{ t: 'text', text: 'a ' }] }, { t: 'pre', text: 'b' }, { t: 'p', c: [{ t: 'text', text: ' c' }] }]);
assert.deepEqual(made('quote', '[b]'), [{ t: 'quote', c: [{ t: 'text', text: 'b' }] }]);

// A preview is for what has marks that are read; plain words, an address and lone marks have none.
for (const text of ['**b**', '*i*', '||s||', '`c`', '> q', '```\nx\n```', 'a *b* c']) assert.ok(formatted(text), text);
for (const text of ['', 'plain words', '2 * 3 * 4', 'https://example.org/a*b*', '**open', '```\nopen']) assert.ok(!formatted(text), text);

console.log('format ok');
