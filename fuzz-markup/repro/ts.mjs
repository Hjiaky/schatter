// Plain reproductions of the TypeScript findings of review 23, without the
// fuzzer: `node repro/ts.mjs` from fuzz-markup/.
import { parseMarkup, plainText } from '../../client/src/lib/markup.ts';

const ms = (f) => { const t0 = performance.now(); f(); return (performance.now() - t0).toFixed(1); };

console.log('R23-2: the trailing-punctuation regex of linked() backtracks quadratically');
for (const n of [1000, 4000, 10000]) {
  const s = 'https://a' + '.'.repeat(n) + 'a';
  const re = 'https://a' + '.'.repeat(n) + 'a';
  console.log(`  ${n} dots: parseMarkup ${ms(() => parseMarkup(s))} ms; the regex alone ${ms(() => re.replace(/[.,;:!?)\]}*|]+$/, ''))} ms`);
}

console.log('R23-1: closing() scans to the end for every mark that opens: quadratic in marks');
for (const [name, make] of [['*a ', (n) => '*a '.repeat(n / 3)], ['**a ', (n) => '**a '.repeat(n / 4)], ['nest 8 then *a ', (n) => '*a'.repeat(8) + '*a '.repeat(n / 3 - 8)]]) {
  for (const n of [1200, 4000, 10000]) console.log(`  ${name} x ${n} chars: parseMarkup ${ms(() => parseMarkup(make(n)))} ms, plainText ${ms(() => plainText(make(n)))} ms`);
}
const page = Array.from({ length: 50 }, () => '*a '.repeat(1333));
console.log(`  a history page of 50 such messages (4000 chars each): ${ms(() => page.forEach((m) => parseMarkup(m)))} ms`);

console.log('R23-3: a direction override before a link (see inputs/bidi-link-web.png)');
console.log('  ' + JSON.stringify(parseMarkup('‮https://evil.example/moc.knab.www//:sptth')));

console.log('R23-5..8: where the web client differs from the native one (compare with `cargo run --release --bin markup_diff`)');
for (const s of ['http://[', 'http://‮', 'ßhttp://a.b', 'http://x﻿', 'http://*****', '*_﻿***', 'ok \u0085 *a\u0085*'])
  console.log('  ' + JSON.stringify(s) + ' -> ' + JSON.stringify(parseMarkup(s)));
