// Holds the interface to its translations. docs/ARCHITECTURE.md, "Languages".
//
//   node client/scripts/i18n.check.mjs            everything
//   node client/scripts/i18n.check.mjs Chat       only what concerns files whose path contains "Chat"
//
// 1. Every language has the keys of English, with the same {placeholders} and <tags>, and every
//    form a counted text needs in that language (x_one, x_other, …).
// 2. Every key belongs to the file it is in (`chat.` in chat.ts) and is used somewhere.
// 3. No words are written into markup: text between tags, and title, aria-label, placeholder,
//    alt, label and tip, come from t(). An exception is written where it is, with its reason:
//      <!-- i18n-check: a name, not a word -->
//    on the line of the text or the line above it.

import { readdirSync, readFileSync } from 'node:fs';
import { dirname, join, relative, resolve } from 'node:path';
import { fileURLToPath, pathToFileURL } from 'node:url';
import { parse } from 'svelte/compiler';

const src = resolve(dirname(fileURLToPath(import.meta.url)), '../src');
const only = process.argv[2] ?? '';
const SOURCE = 'en';
/** Attributes a person reads or hears. */
const SPOKEN = new Set(['title', 'aria-label', 'aria-description', 'aria-placeholder', 'placeholder', 'alt', 'label', 'tip']);
/** Not words: the app's name, and what is the same in every language. */
const NOT_WORDS = /\b(?:Schatter|Opus|WebRTC|GIF|PNG|JPEG|Ctrl|Alt|Shift|Esc|Enter|Tab|kbit\/s|Mbit\/s|fps|dB|ms|px|KB|MB|GB|Hz)\b/g;

const walk = (dir) =>
  readdirSync(dir, { withFileTypes: true }).flatMap((e) =>
    e.isDirectory() ? walk(join(dir, e.name)) : [join(dir, e.name)],
  );
const rel = (file) => relative(src, file);
const problems = [];
const report = (file, line, what) => {
  if (!only || rel(file).includes(only)) problems.push(`${rel(file)}${line ? ':' + line : ''}  ${what}`);
};

// --- the tables ---------------------------------------------------------

const locales = readdirSync(join(src, 'locales'), { withFileTypes: true })
  .filter((e) => e.isDirectory())
  .map((e) => e.name);
const areas = readdirSync(join(src, 'locales', SOURCE))
  .filter((f) => f.endsWith('.ts') && f !== 'index.ts')
  .map((f) => f.slice(0, -3));

const tables = {};
for (const locale of locales) {
  tables[locale] = {};
  for (const area of areas) {
    const file = join(src, 'locales', locale, `${area}.ts`);
    try {
      tables[locale][area] = (await import(pathToFileURL(file).href)).default;
    } catch (e) {
      tables[locale][area] = {};
      report(file, 0, `cannot be read: ${e.message.split('\n')[0]}`);
    }
  }
  const index = readFileSync(join(src, 'locales', locale, 'index.ts'), 'utf8');
  for (const area of areas) {
    if (!index.includes(`./${area}'`)) report(join(src, 'locales', locale, 'index.ts'), 0, `does not take in ${area}.ts`);
  }
}

const marks = (text) => [...text.matchAll(/\{\w+\}|<\/?\w+>/g)].map((m) => m[0]).sort().join(' ');
const COUNTED = /_(zero|one|two|few|many|other)$/;

/** Words that wait for what shows them: encrypted channels are built in packages, and the first
    brought the words of all (docs/design/channel-encryption.md, §12). Goes with package W. */
const PLANNED = 'encrypted.';

const keys = new Map(); // key -> file it is defined in
for (const area of areas) {
  const file = join(src, 'locales', SOURCE, `${area}.ts`);
  for (const [key, text] of Object.entries(tables[SOURCE][area])) {
    if (!key.startsWith(`${area}.`)) report(file, 0, `'${key}' does not start with '${area}.'`);
    if (keys.has(key)) report(file, 0, `'${key}' is defined twice`);
    if (typeof text !== 'string' || !text.trim()) report(file, 0, `'${key}' has no text`);
    keys.set(key, file);
  }
}

for (const locale of locales) {
  const forms = new Intl.PluralRules(locale).resolvedOptions().pluralCategories;
  for (const area of areas) {
    const file = join(src, 'locales', locale, `${area}.ts`);
    const mine = tables[locale][area];
    const theirs = tables[SOURCE][area];
    // A counted text may have more or fewer forms than English has; its base must exist there.
    const bases = new Set(Object.keys(theirs).filter((k) => COUNTED.test(k)).map((k) => k.replace(COUNTED, '')));
    for (const base of bases) {
      for (const form of forms) {
        if (!(`${base}_${form}` in mine)) report(file, 0, `'${base}_${form}' is missing: ${locale} counts with ${forms.join(', ')}`);
      }
      if (!marks(mine[`${base}_other`] ?? '').includes('{count}') && marks(theirs[`${base}_other`] ?? '').includes('{count}')) {
        report(file, 0, `'${base}_other' does not say {count}`);
      }
    }
    for (const key of Object.keys(theirs)) {
      if (COUNTED.test(key)) continue;
      if (!(key in mine)) report(file, 0, `'${key}' is missing`);
      else if (marks(mine[key]) !== marks(theirs[key])) {
        report(file, 0, `'${key}' has other placeholders than English: [${marks(mine[key])}] for [${marks(theirs[key])}]`);
      }
    }
    for (const key of Object.keys(mine)) {
      const known = COUNTED.test(key) ? bases.has(key.replace(COUNTED, '')) : key in theirs;
      if (!known) report(file, 0, `'${key}' is not a key of English`);
      else if (typeof mine[key] !== 'string' || !mine[key].trim()) report(file, 0, `'${key}' has no text`);
    }
  }
}

// --- the sources --------------------------------------------------------

const sources = walk(src).filter(
  (f) => /\.(ts|svelte)$/.test(f) && !rel(f).startsWith('locales') && !rel(f).startsWith('specimen'),
);
const texts = new Map(sources.map((f) => [f, readFileSync(f, 'utf8')]));
const all = [...texts.values()].join('\n');

// A key built at run time, t(`settings.tab.${id}` as Key), uses every key that starts like it.
const built = [...all.matchAll(/`([a-z][\w.]*[._])\$\{/g)].map((m) => m[1]);
for (const [key, file] of keys) {
  const name = COUNTED.test(key) ? key.replace(COUNTED, '') : key;
  const used = all.includes(`'${name}'`) || all.includes(`"${name}"`) || built.some((prefix) => key.startsWith(prefix));
  if (!used && !key.startsWith(PLANNED)) report(file, 0, `'${key}' is used nowhere`);
}

// Words in markup.
const hasWords = (text) => /\p{L}{2,}/u.test(text.replace(NOT_WORDS, ''));
for (const [file, text] of texts) {
  if (!file.endsWith('.svelte')) continue;
  const lines = text.split('\n');
  const lineOf = (at) => text.slice(0, at).split('\n').length;
  const excused = (line) => /i18n-check:/.test(lines[line - 1] ?? '') || /i18n-check:/.test(lines[line - 2] ?? '');
  const flag = (node, what) => {
    const line = lineOf(node.start + (node.raw ?? node.data).search(/\S/));
    if (!excused(line)) report(file, line, `${what}: ${node.data.trim().replace(/\s+/g, ' ').slice(0, 60)}`);
  };
  let ast;
  try {
    ast = parse(text, { modern: true, filename: file });
  } catch (e) {
    report(file, 0, `cannot be read: ${e.message.split('\n')[0]}`);
    continue;
  }
  // Quoted words in an expression that is shown. What is compared, looked up or handed to a
  // function is a value, not a text: kind === 'text', t('chat.send'), names['x'].
  const quoted = (node) => {
    if (!node || typeof node !== 'object') return;
    if (Array.isArray(node)) return node.forEach(quoted);
    if (node.type === 'Literal' || node.type === 'TemplateElement') {
      const said = node.type === 'Literal' ? node.value : node.value?.cooked;
      if (typeof said === 'string' && hasWords(said)) flag({ ...node, data: said, raw: 'x' }, 'words in an expression');
      return;
    }
    if (node.type === 'CallExpression') return quoted(node.callee.type === 'MemberExpression' ? node.callee.object : null);
    if (node.type === 'BinaryExpression' && /^[!=]==?$/.test(node.operator)) return;
    if (node.type === 'MemberExpression') return quoted(node.object);
    if (node.type === 'ConditionalExpression') return quoted([node.consequent, node.alternate]);
    for (const [name, value] of Object.entries(node)) {
      if (name === 'loc' || name === 'typeAnnotation' || name === 'typeArguments') continue;
      if (value && typeof value === 'object') quoted(value);
    }
  };
  const visit = (node, inAttribute) => {
    if (!node || typeof node !== 'object') return;
    if (Array.isArray(node)) return node.forEach((n) => visit(n, inAttribute));
    if (node.type === 'Text') {
      if (!inAttribute && hasWords(node.data)) flag(node, 'words in markup');
      return;
    }
    if (node.type === 'Attribute') {
      if (!SPOKEN.has(node.name) || !Array.isArray(node.value)) return;
      for (const part of node.value) {
        if (part.type === 'Text' && hasWords(part.data)) flag(part, `words in ${node.name}`);
        if (part.type === 'ExpressionTag') quoted(part.expression);
      }
      return;
    }
    // Code in markup: {muted ? 'Unmute' : 'Mute'} writes words as much as text does.
    if (node.type === 'ExpressionTag') return quoted(node.expression);
    if (node.type === 'Script' || node.type === 'StyleSheet') return;
    for (const [name, value] of Object.entries(node)) {
      if (name === 'expression' || name === 'metadata' || name === 'parent') continue;
      if (value && typeof value === 'object') visit(value, inAttribute);
    }
  };
  visit(ast.fragment, false);
}

if (problems.length) {
  console.error(problems.join('\n'));
  console.error(`\n${problems.length} problem${problems.length === 1 ? '' : 's'} with the translations.`);
  process.exit(1);
}
console.log(`i18n ok: ${keys.size} texts in ${locales.length} languages`);
