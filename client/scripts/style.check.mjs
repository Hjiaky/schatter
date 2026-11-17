// Holds every stylesheet to the tokens: no colour, type size, weight, radius,
// control height, layer or duration of its own, no variable that nobody defines, no breakpoint
// outside the three. docs/design/identity.md, section 10.1.
//
//   node client/scripts/style.check.mjs
//
// An exception is written where it is, with its reason:
//   /* style-check: a mask, not a colour */
// on the same line as the value or on the line above it.

import { readdirSync, readFileSync } from 'node:fs';
import { dirname, join, relative, resolve } from 'node:path';
import { fileURLToPath } from 'node:url';

const src = resolve(dirname(fileURLToPath(import.meta.url)), '../src');
const BREAKPOINTS = [640, 760, 1040];

const walk = (dir) =>
  readdirSync(dir, { withFileTypes: true }).flatMap((e) =>
    e.isDirectory() ? walk(join(dir, e.name)) : [join(dir, e.name)],
  );

/** The CSS of a file with the line each piece starts on: [{ css, line }]. */
function sheets(file, text) {
  if (file.endsWith('.css')) return [{ css: text, line: 1 }];
  const out = [];
  for (const m of text.matchAll(/<style[^>]*>([\s\S]*?)<\/style>/g)) {
    const start = m.index + m[0].indexOf('>') + 1;
    out.push({ css: m[1], line: text.slice(0, start).split('\n').length });
  }
  return out;
}

const files = walk(src).filter((f) => /\.(css|svelte)$/.test(f));
const texts = new Map(files.map((f) => [f, readFileSync(f, 'utf8')]));

// Every variable somebody sets: in a stylesheet, or from markup with style:--name.
const defined = new Set();
for (const text of texts.values()) {
  for (const m of text.matchAll(/(?:^|[\s;{"])(--[\w-]+)\s*:/g)) defined.add(m[1]);
  for (const m of text.matchAll(/style:(--[\w-]+)/g)) defined.add(m[1]);
}

const COLOR = /#[0-9a-f]{3,8}\b|\b(?:rgba?|hsla?|oklch|oklab|lab|lch)\([^)]*\)|\b(?:white|black|red|gray|grey)\b/gi;
const TIME = /(?<![\w-])\d*\.?\d+m?s\b/g;
const withoutVars = (value) => {
  // var(--x, fallback) may nest one level of brackets.
  let out = value;
  for (let i = 0; i < 3; i++) out = out.replace(/var\([^()]*\)/g, 'VAR');
  return out;
};

const rules = [
  {
    name: 'a colour written out',
    test: (prop, value) => {
      // A colour function built from tokens is a token: hsl(var(--h) 16% 42%).
      const found = (value.match(COLOR) ?? []).filter((c) => !c.includes('var(--'));
      return found.length ? found.join(', ') : null;
    },
  },
  {
    name: 'a type size that is not a token',
    test: (prop, value) =>
      prop === 'font-size' && !/^(var\(--(fs-[sml]|emoji)\)|inherit|[\d.]+em)$/.test(value) ? value : null,
  },
  {
    name: 'a weight that is not a token',
    test: (prop, value) => (prop === 'font-weight' && !/^(var\(--w(-strong)?\)|inherit)$/.test(value) ? value : null),
  },
  {
    name: 'a radius that is not a token',
    test: (prop, value) =>
      /^border(-\w+){0,2}-radius$/.test(prop) &&
      !value.split(/\s+/).every((v) => /^(0|50%|inherit|var\(--radius(-xs|-s|-l|-full)?\))$/.test(v))
        ? value
        : null,
  },
  {
    name: 'the height of a control, written out (--h-control, -row, -icon, -small, -chip, -count)',
    test: (prop, value) => (/^(min-)?height$/.test(prop) && /^(40|36|32|28|26|18)px$/.test(value) ? value : null),
  },
  {
    // 0, 1 and -1 order things inside one component; anything above is a layer of the app.
    name: 'a layer that is not a token',
    test: (prop, value) => (prop === 'z-index' && !/^(var\(--z-\w+\)|-?1|0)$/.test(value) ? value : null),
  },
  {
    name: 'a duration that is not a token',
    test: (prop, value) => {
      if (!/^(transition|animation)(-duration|-delay)?$/.test(prop)) return null;
      const found = withoutVars(value).match(TIME);
      return found ? found.join(', ') : null;
    },
  },
];

const problems = [];
for (const [file, text] of texts) {
  const themeFile = file.includes(`${join('src', 'theme')}`);
  for (const { css, line: firstLine } of sheets(file, text)) {
    const lines = css.split('\n');
    const excused = (line) => /style-check:/.test(lines[line] ?? '') || /style-check:/.test(lines[line - 1] ?? '');
    const lineOf = (index) => css.slice(0, index).split('\n').length - 1;
    const report = (index, what) => {
      const line = lineOf(index);
      if (!excused(line)) problems.push(`${relative(resolve(src, '..'), file)}:${firstLine + line}  ${what}`);
    };
    const bare = css.replace(/\/\*[\s\S]*?\*\//g, (c) => c.replace(/[^\n]/g, ' '));

    for (const m of bare.matchAll(/var\(\s*(--[\w-]+)/g)) {
      if (!defined.has(m[1])) report(m.index, `var(${m[1]}) is defined nowhere`);
    }
    for (const m of bare.matchAll(/@media[^{]*/g)) {
      for (const w of m[0].matchAll(/(\d+)px/g)) {
        if (!BREAKPOINTS.includes(Number(w[1]))) report(m.index, `a breakpoint outside ${BREAKPOINTS.join(', ')}: ${w[0]}`);
      }
    }
    // The theme files are where values are allowed to be.
    if (themeFile) continue;
    for (const m of bare.matchAll(/(?<![\w-])([a-z-]+)\s*:\s*([^;{}]+);/g)) {
      const prop = m[1];
      const value = m[2].trim().replace(/\s+/g, ' ');
      if (prop.startsWith('--')) continue;
      for (const rule of rules) {
        const found = rule.test(prop, value);
        if (found) report(m.index, `${rule.name}: ${prop}: ${found}`);
      }
    }
  }
}

if (problems.length) {
  console.error(problems.join('\n'));
  console.error(`\n${problems.length} problem${problems.length === 1 ? '' : 's'}. docs/design/identity.md, section 6, lists the tokens.`);
  process.exit(1);
}
console.log(`style check: ${files.length} files, no problems`);
