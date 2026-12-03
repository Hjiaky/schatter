// markup.ts under fast-check: no exception, nothing slow, and nothing in the
// rendered elements that runs (rendered as Rich.svelte renders, in jsdom).
// Usage: node fuzz-markup.mjs <seconds>
import fc from 'fast-check';
import { JSDOM } from 'jsdom';
import { parseMarkup, plainText } from '../../client/src/lib/markup.ts';
import { message } from './gen.mjs';
import { render, checkDom, record } from './common.mjs';

const seconds = Number(process.argv[2] ?? 60);
const { window } = new JSDOM('<!doctype html><body></body>');
const doc = window.document;
let runs = 0;
let slowest = { ms: 0, len: 0 };
const property = fc.property(message(10_000), (s) => {
  runs++;
  const t0 = performance.now();
  const blocks = parseMarkup(s);
  plainText(s);
  const ms = performance.now() - t0;
  if (ms > slowest.ms) slowest = { ms, len: s.length };
  if (ms > 50 && new TextEncoder().encode(s).length <= 10_240) {
    // timing is noisy: confirm before calling it slow
    const t1 = performance.now();
    parseMarkup(s); plainText(s);
    const again = performance.now() - t1;
    if (again > 50) record('ts-markup-slow', s, `${again.toFixed(1)} ms for ${s.length} code units`);
  }
  for (const l of linksOf(blocks)) {
    if (l.text !== l.href) throw new Error(`link text differs from href: ${JSON.stringify(l)}`);
    const u = new URL(l.href);
    if (u.protocol !== 'http:' && u.protocol !== 'https:') throw new Error(`link to ${u.protocol}`);
  }
  const root = doc.createElement('div');
  render(doc, blocks, root);
  checkDom(window, root, s);
  return true;
});

function* linksOf(nodes) {
  for (const n of nodes) {
    if (n.t === 'link') yield n;
    if (n.c) yield* linksOf(n.c);
  }
}

const end = Date.now() + seconds * 1000;
let failures = 0;
const seen = new Set();
while (Date.now() < end) {
  const out = fc.check(property, { numRuns: 2000, seed: Date.now() ^ (Math.random() * 2 ** 31) });
  if (out.failed) {
    failures++;
    const why = String(out.errorInstance ?? out.error).split('\n')[0].slice(0, 60);
    if (seen.has(why)) continue;
    seen.add(why);
    record('ts-markup-fail', out.counterexample?.[0], String(out.errorInstance ?? out.error));
    console.log('FAIL', JSON.stringify(out.counterexample?.[0]).slice(0, 300), String(out.errorInstance ?? out.error).slice(0, 300));
  }
}
console.log(JSON.stringify({ target: 'ts-markup', seconds, runs, failures, slowest }));
