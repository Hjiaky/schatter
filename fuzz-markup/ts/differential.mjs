// The native parser (native/src/ui/markup.rs, through ../rust markup_diff)
// against the web one (markup.ts) on the same text. Differences are sorted
// into kinds, the first of each kind minimised and written to findings/.
// Usage: node differential.mjs <seconds>
import fc from 'fast-check';
import { spawn } from 'node:child_process';
import { createInterface } from 'node:readline';
import { parseMarkup } from '../../client/src/lib/markup.ts';
import { wellFormed } from './gen.mjs';
import { record } from './common.mjs';

const seconds = Number(process.argv[2] ?? 60);
const bin = new URL('../rust/target/release/markup_diff', import.meta.url).pathname;
const rust = spawn(bin, [], { stdio: ['pipe', 'pipe', 'inherit'] });
const lines = createInterface({ input: rust.stdout });
const waiting = [];
lines.on('line', (l) => waiting.shift()(JSON.parse(l)));
const native = (s) => new Promise((resolve) => { waiting.push(resolve); rust.stdin.write(JSON.stringify(s) + '\n'); });

/** Adjacent text made one, as both render it. */
function norm(nodes) {
  const out = [];
  for (const n of nodes) {
    const m = n.c ? { ...n, c: norm(n.c) } : n;
    const last = out[out.length - 1];
    if (m.t === 'text' && last?.t === 'text') out[out.length - 1] = { t: 'text', text: last.text + m.text };
    else if (!(m.t === 'text' && m.text === '')) out.push(m);
  }
  return out;
}
/** JSON with keys in one order (serde_json sorts them, JS keeps insertion order). */
const canon = (v) => JSON.stringify(v, (_, x) => (x && typeof x === 'object' && !Array.isArray(x) ? Object.fromEntries(Object.entries(x).sort()) : x));
const normBlocks = (bs) => bs.map((b) => (b.c ? { ...b, c: norm(b.c) } : b));
function links(nodes, out = []) {
  for (const n of nodes) {
    if (n.t === 'link') out.push(n.href);
    if (n.c) links(n.c, out);
  }
  return out;
}
const shape = (nodes) => nodes.map((n) => (n.c ? `${n.t}(${shape(n.c)})` : n.t)).join(',');

/** What kind of difference, or null for none. */
async function kind(s) {
  const a = normBlocks(parseMarkup(s));
  const b = normBlocks(await native(s));
  if (canon(a) === canon(b)) return null;
  const la = links(a), lb = links(b);
  if (JSON.stringify(la) !== JSON.stringify(lb)) {
    const onlyTs = la.filter((l) => !lb.includes(l)), onlyRs = lb.filter((l) => !la.includes(l));
    if (onlyTs.length && !onlyRs.length) return 'link-only-in-web';
    if (onlyRs.length && !onlyTs.length) return 'link-only-in-native';
    return 'link-differs';
  }
  if (a.map((x) => x.t).join() !== b.map((x) => x.t).join()) return 'blocks-differ';
  if (shape(a.flatMap((x) => x.c ?? [])) !== shape(b.flatMap((x) => x.c ?? []))) return 'marks-differ';
  return 'text-differs';
}

/** Greedy delta debugging on code points, keeping the kind. */
async function minimise(s, k) {
  let cur = [...s];
  const until = Date.now() + 5000;
  for (let chunk = Math.max(1, cur.length >> 1); chunk >= 1 && Date.now() < until; chunk = chunk > 1 ? chunk >> 1 : 0) {
    for (let i = 0; i + chunk <= cur.length && Date.now() < until; ) {
      const trial = cur.slice(0, i).concat(cur.slice(i + chunk));
      if ((await kind(trial.join(''))) === k) cur = trial;
      else i += chunk;
    }
  }
  return cur.join('');
}

const counts = {};
const examples = {};
let runs = 0;
const end = Date.now() + seconds * 1000;
while (Date.now() < end) {
  const batch = fc.sample(wellFormed(4000), { numRuns: 200, seed: Date.now() ^ (Math.random() * 2 ** 31) });
  for (const s of batch) {
    if (Date.now() > end) break;
    runs++;
    const k = await kind(s);
    if (!k) continue;
    counts[k] = (counts[k] ?? 0) + 1;
    examples[k] ??= [];
    if (examples[k].length < 4 && Date.now() < end) {
      const m = await minimise(s, k);
      if (!examples[k].includes(m)) {
        examples[k].push(m);
        record(`diff-${k}`, m, JSON.stringify({ web: normBlocks(parseMarkup(m)), native: normBlocks(await native(m)) }));
      }
    }
  }
}
rust.stdin.end();
console.log(JSON.stringify({ target: 'differential', seconds, runs, counts, examples }, null, 1));
