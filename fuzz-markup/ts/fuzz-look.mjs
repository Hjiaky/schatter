// What a server says of a card (look.ts lookOf/cardLook) through to the
// picture drawn of it (skin.ts skinPicture, stars), the case's plan
// (unbox.ts plan) and a stored accent (themes.ts cleanAccent): no
// exception, nothing slow, and no SVG that holds anything which runs or
// anything of the member's own text.
// Usage: node fuzz-look.mjs <seconds>
import fc from 'fast-check';
import { lookOf, cardLook, factsOf } from '../../client/src/lib/look.ts';
import { skinPicture, stars, TIERS } from '../../client/src/lib/skin.ts';
import { plan } from '../../client/src/lib/unbox.ts';
import { record } from './common.mjs';

globalThis.window ??= {};
const { cleanAccent } = await import('../../client/src/lib/themes.ts');

const seconds = Number(process.argv[2] ?? 60);
const num = fc.oneof(fc.integer(), fc.double(), fc.constantFrom(0, 1, 4, 5, -1, 1000, 1001, 0xffffffff, 2 ** 32, NaN, Infinity, -0, 1e308, 0.5));
const anyValue = fc.oneof(num, fc.string(), fc.boolean(), fc.constant(null), fc.constant(undefined), fc.array(num, { maxLength: 3 }));
const worn = fc.oneof(
  anyValue,
  fc.record({ tier: anyValue, seed: anyValue, heat: anyValue }, { requiredKeys: [] }),
  fc.record({ tier: fc.nat(6), seed: fc.oneof(fc.nat(), fc.constant(0xffffffff)), heat: fc.nat(1200) }),
  fc.constant(JSON.parse('{"__proto__": {"tier": 1}, "seed": 1, "heat": 1}')),
);
// The key of a person as a server could name it: anything.
const id = fc.oneof(fc.string({ unit: 'binary', maxLength: 200 }), fc.constantFrom('"><script>alert(1)</script>', "'/><svg onload=alert(1)>", 'a'.repeat(64)));
const SINK = /<script|\bon[a-z]+\s*=|javascript:|<foreignObject|xlink:href|<use|<iframe|<!ENTITY|<a[\s>]/i;
// The one href an SVG of skin.ts has: the metal, a PNG drawn here on a canvas (empty without a DOM).
const HREF = /\bhref\s*=\s*"([^"]*)"/gi;

let runs = 0, slowest = 0;
const property = fc.property(id, worn, fc.boolean(), fc.anything(), (key, w, small, accent) => {
  runs++;
  const t0 = performance.now();
  const look = cardLook(key, w);
  const strict = lookOf(w);
  if (strict && !TIERS.includes(strict.tier)) throw new Error(`lookOf gave tier ${strict.tier}`);
  if (strict && !(strict.heat >= 0 && strict.heat <= 1)) throw new Error(`lookOf gave heat ${strict.heat}`);
  factsOf(look);
  const url = skinPicture(look.seed, look.tier, look.heat, small);
  if (!url.startsWith('data:image/svg+xml,')) throw new Error('not an svg data url');
  const svg = decodeURIComponent(url.slice('data:image/svg+xml,'.length));
  if (SINK.test(svg)) throw new Error(`svg sink: ${svg.match(SINK)[0]}`);
  for (const [, h] of svg.matchAll(HREF)) if (h !== '' && !h.startsWith('data:image/png;')) throw new Error(`svg href ${h.slice(0, 40)}`);
  if (key.length > 8 && svg.includes(key)) throw new Error('svg holds the key itself');
  if (/NaN|undefined|Infinity/.test(svg)) throw new Error(`svg with ${svg.match(/NaN|undefined|Infinity/)[0]}`);
  for (const s of stars(look.seed)) if (!Number.isFinite(s.x + s.y + s.delay) || !s.sign) throw new Error('a star out of place');
  let n = 0;
  const p = plan(look, () => ({ tier: TIERS[n++ % 5], seed: String(n), heat: 0.5 }), () => Math.random());
  if (p.tiles[p.won] !== look || p.ticks.some((t) => !Number.isFinite(t.at))) throw new Error('plan');
  const a = cleanAccent(accent);
  if (a && !(a.hue >= 0 && a.hue < 360 && a.chroma >= 0 && a.chroma <= 0.3)) throw new Error(`accent ${JSON.stringify(a)}`);
  const ms = performance.now() - t0;
  slowest = Math.max(slowest, ms);
  if (ms > 250) record('ts-look-slow', { key, w }, `${ms.toFixed(1)} ms`);
  return true;
});
const end = Date.now() + seconds * 1000;
let failures = 0;
const seen = new Set();
while (Date.now() < end) {
  const out = fc.check(property, { numRuns: 300, seed: Date.now() ^ (Math.random() * 2 ** 31) });
  if (out.failed) {
    failures++;
    const why = String(out.errorInstance ?? out.error).split('\n')[0].slice(0, 60);
    if (seen.has(why)) continue;
    seen.add(why);
    record('ts-look-fail', out.counterexample, String(out.errorInstance ?? out.error));
    console.log('FAIL', JSON.stringify(out.counterexample).slice(0, 300), why);
  }
}
console.log(JSON.stringify({ target: 'ts-look', seconds, runs, failures, slowestMs: slowest }));
