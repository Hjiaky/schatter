// Holds every theme to its contract: it sets the colour tokens, all of them and
// nothing else, and writing stays readable on every surface it can stand on.
// docs/design/identity.md, section 7.
//
//   node client/scripts/theme.check.mjs            check
//   node client/scripts/theme.check.mjs --table    also print every measured pair

import { readFileSync } from 'node:fs';
import { dirname, resolve } from 'node:path';
import { fileURLToPath } from 'node:url';
import { contrast, hex, oklch } from './color.mjs';

const file = resolve(dirname(fileURLToPath(import.meta.url)), '../src/theme/themes.css');
const table = process.argv.includes('--table');

/** What a theme sets. `color-scheme` tells the browser which controls to draw. */
export const TOKENS = [
  'color-scheme',
  '--surface-rail',
  '--surface-side',
  '--surface',
  '--fill',
  '--fill-hover',
  '--ring',
  '--shadow',
  '--text',
  '--text-2',
  '--text-3',
  '--accent-l',
  '--accent-c',
  '--accent-h',
  '--accent-lift',
  '--on-accent',
  '--danger',
  '--on-danger',
  '--live',
  '--veil',
];

const SURFACES = ['--surface-rail', '--surface-side', '--surface', '--fill'];
/** [writing, grounds, least contrast]. Quiet text never stands on a hovered control. */
const PAIRS = [
  ['--text', [...SURFACES, '--fill-hover'], 4.5],
  ['--text-2', [...SURFACES, '--fill-hover'], 4.5],
  ['--text-3', SURFACES, 4.5],
  ['--danger', SURFACES, 4.5],
  ['--on-danger', ['--danger'], 4.5],
  ['--live', SURFACES, 3],
];

/** Every block of the file: [{ name, decls: Map }]. */
export function themes(css) {
  const bare = css.replace(/\/\*[\s\S]*?\*\//g, '');
  const out = [];
  for (const m of bare.matchAll(/([^{}]+)\{([^{}]*)\}/g)) {
    const selector = m[1].trim().replace(/\s+/g, ' ');
    const ids = [...selector.matchAll(/data-theme=['"]([\w-]+)['"]/g)].map((x) => x[1]);
    const decls = new Map();
    for (const d of m[2].split(';')) {
      const at = d.indexOf(':');
      if (at < 0) continue;
      const name = d.slice(0, at).trim();
      if (decls.has(name)) throw new Error(`${selector}: ${name} is set twice`);
      decls.set(name, d.slice(at + 1).trim());
    }
    out.push({ name: ids.join(', ') || selector, ids, selector, decls });
  }
  return out;
}

function check(theme) {
  const problems = [];
  const rows = [];
  const { decls } = theme;
  for (const t of TOKENS) if (!decls.has(t)) problems.push(`does not set ${t}`);
  for (const t of decls.keys()) if (!TOKENS.includes(t)) problems.push(`sets ${t}, which is not a colour token`);
  if (problems.length) return { problems, rows };

  const number = (name) => {
    const v = Number(decls.get(name));
    if (!Number.isFinite(v)) problems.push(`${name} is not a number: ${decls.get(name)}`);
    return v;
  };
  const [l, c, lift] = [number('--accent-l'), number('--accent-c'), number('--accent-lift')];
  number('--accent-h');
  const colour = (name, hue) => {
    if (name === '--accent') return oklch(l, c, hue);
    if (name === '--accent-strong') return oklch(l + lift, c, hue);
    const value = decls.get(name);
    const ref = /^var\((--[\w-]+)\)$/.exec(value);
    if (ref) return colour(ref[1], hue);
    return hex(value);
  };
  const measure = (fg, bg, least, hue) => {
    let ratio;
    try {
      ratio = contrast(colour(fg, hue), colour(bg, hue));
    } catch (e) {
      problems.push(`${fg} on ${bg}: ${e.message}`);
      return Infinity;
    }
    return ratio;
  };

  const ownHue = Number(decls.get('--accent-h'));
  for (const [fg, grounds, least] of PAIRS) {
    for (const bg of grounds) {
      const ratio = measure(fg, bg, least, ownHue);
      rows.push([fg, bg, ratio, least]);
      if (ratio < least) problems.push(`${fg} on ${bg} is ${ratio.toFixed(2)}:1, needs ${least}:1`);
    }
  }
  // The accent may take any hue a person picks (settings, Appearance), so it
  // has to hold at every hue, not only at the theme's own.
  const accentPairs = [
    ...SURFACES.map((bg) => ['--accent', bg, 4.5]),
    ['--on-accent', '--accent', 4.5],
    ['--on-accent', '--accent-strong', 4.5],
  ];
  for (const [fg, bg, least] of accentPairs) {
    let worst = Infinity;
    let at = 0;
    for (let hue = 0; hue < 360; hue += 2) {
      const ratio = measure(fg, bg, least, hue);
      if (ratio < worst) [worst, at] = [ratio, hue];
    }
    rows.push([fg, bg, measure(fg, bg, least, ownHue), least, worst, at]);
    if (worst < least) problems.push(`${fg} on ${bg} is ${worst.toFixed(2)}:1 at hue ${at}, needs ${least}:1 at every hue`);
  }
  return { problems, rows };
}

if (process.argv[1] === fileURLToPath(import.meta.url)) {
  const all = themes(readFileSync(file, 'utf8'));
  let failed = 0;
  for (const theme of all) {
    const { problems, rows } = check(theme);
    if (table) {
      console.log(`\n${theme.name}`);
      for (const [fg, bg, ratio, least, worst, at] of rows) {
        const any = worst === undefined ? '' : `   any hue ≥ ${worst.toFixed(2)} (at ${at})`;
        console.log(`  ${fg.padEnd(12)} on ${bg.padEnd(16)} ${ratio.toFixed(2).padStart(5)}  (≥ ${least})${any}`);
      }
    }
    for (const p of problems) console.error(`${theme.name}: ${p}`);
    failed += problems.length;
  }
  if (failed) {
    console.error(`\n${failed} problem${failed === 1 ? '' : 's'}. docs/design/identity.md, section 7.`);
    process.exit(1);
  }
  console.log(`theme check: ${all.length} themes, every token set, every pair readable`);
}
