// copy.ts under fast-check: blocksText and formatCopy on any message, and
// selectedIn on random selections over a rendered message list (jsdom).
// Usage: node fuzz-copy.mjs <seconds>
import fc from 'fast-check';
import { JSDOM } from 'jsdom';
import { parseMarkup } from '../../client/src/lib/markup.ts';
import { message } from './gen.mjs';
import { render, record } from './common.mjs';

const { window } = new JSDOM('<!doctype html><body></body>');
// copy.ts reads `document` and `Range` as globals.
globalThis.document = window.document;
globalThis.Range = window.Range;
const { blocksText, formatCopy, selectedIn } = await import('../../client/src/lib/copy.ts');

const seconds = Number(process.argv[2] ?? 60);
const doc = window.document;
let runs = 0, slowest = 0;
const property = fc.property(
  fc.array(fc.tuple(fc.string({ maxLength: 40 }), message(3000)), { minLength: 1, maxLength: 4 }),
  fc.array(fc.nat(), { minLength: 4, maxLength: 4 }),
  (msgs, picks) => {
    runs++;
    const t0 = performance.now();
    const list = doc.createElement('div');
    const els = [];
    for (const [name, text] of msgs) {
      const blocks = parseMarkup(text);
      const flat = blocksText(blocks, (id) => id.slice(0, 8));
      if (flat.length > text.length * 2 + 16) throw new Error(`blocksText grew ${text.length} -> ${flat.length}`);
      const row = doc.createElement('div');
      const head = doc.createElement('button');
      head.textContent = name;
      const body = doc.createElement('div');
      render(doc, blocks, body);
      row.append(head, body);
      list.appendChild(row);
      els.push(body);
    }
    doc.body.replaceChildren(list);
    // A selection between two random text positions in the list.
    const texts = [];
    const walker = doc.createTreeWalker(list, 4);
    for (let n = walker.nextNode(); n; n = walker.nextNode()) texts.push(n);
    if (texts.length) {
      const a = texts[picks[0] % texts.length], b = texts[picks[1] % texts.length];
      const range = doc.createRange();
      const ao = picks[2] % (a.length + 1), bo = picks[3] % (b.length + 1);
      range.setStart(a, ao);
      range.setEnd(b, bo); // collapses if before the start: also a case
      const parts = [];
      for (const el of els) {
        const got = selectedIn(range, el);
        if (got) parts.push({ name: 'n', time: 't', ...got });
      }
      const out = formatCopy(parts);
      const all = parts.reduce((k, p) => k + p.text.length + 8, 0);
      if (out.length > all + 16) throw new Error('formatCopy grew');
    }
    const ms = performance.now() - t0;
    slowest = Math.max(slowest, ms);
    if (ms > 50 * msgs.length) record('ts-copy-slow', msgs, `${ms.toFixed(1)} ms`);
    return true;
  },
);
const end = Date.now() + seconds * 1000;
let failures = 0;
const seen = new Set();
while (Date.now() < end) {
  const out = fc.check(property, { numRuns: 200, seed: Date.now() ^ (Math.random() * 2 ** 31) });
  if (out.failed) {
    failures++;
    const why = String(out.errorInstance ?? out.error).split('\n')[0].slice(0, 60);
    if (seen.has(why)) continue;
    seen.add(why);
    record('ts-copy-fail', out.counterexample, String(out.errorInstance ?? out.error));
    console.log('FAIL', JSON.stringify(out.counterexample).slice(0, 300), why);
  }
}
console.log(JSON.stringify({ target: 'ts-copy', seconds, runs, failures, slowestMs: slowest }));
