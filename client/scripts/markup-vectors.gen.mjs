// Writes `markup.vectors.json`: texts and what the web client's parser makes of each. The native
// client's tests (`native/src/ui/markup.rs`) read the same file, so a message reads the same in
// both. `markup.check.mjs` fails where the file is not what the parser gives, so run this after
// a change to `src/lib/markup.ts`: `node scripts/markup-vectors.gen.mjs`.
import { writeFileSync } from 'node:fs';
import { linkLabel, parseMarkup, plainText } from '../src/lib/markup.ts';

const id = 'a1b2c3d4'.repeat(8);
const hand = [
  '',
  'plain',
  'a **b** c',
  '*i* and ||s||',
  '**a *b* c**',
  '***x***',
  '`**x**`',
  '``',
  '2 * 3 * 4',
  '**open',
  'a ` b',
  '**bold *it***',
  'a\n\nb',
  'a\r\nb',
  '  indented  ',
  'see https://a.example/x_*y*_z.',
  'javascript:alert(1)',
  '**https://a.example**',
  '<img src=x onerror=alert(1)>',
  `<@${id}> hi <@${id}>`,
  '<@ABC> <@' + 'A'.repeat(64) + '>',
  `**<@${id}>** \`<@${id}>\``,
  'a\nb\n> q1\n> q2\nc',
  '> a\n>\n> b',
  '>no space',
  '> **q** `c`',
  'x\n```rust\nlet *a* = 1;\n```\ny',
  '```\nopen',
  '```a\n```b\nx\n```\n```c',
  '```\nx\n```  \nz',
  '```\nx\n```\u0085',
  '```\nx\n```﻿',
  '``` js\ncode\n```',
  '> ```\n> x\n> ```',
  // Not read as marks, as lists or as headings: the web client shows them as typed.
  '~~strike~~',
  '# heading\n## second',
  '- one\n- two\n1. three',
  '* one\n* two',
  '[label](https://a.example)',
  '![img](https://a.example/x.png)',
  ':smile: :custom_name: :+1:',
  '#general @everyone @here @role',
  '\\*not bold\\*',
  '_under_ __dunder__',
  '*a*b*',
  '**a**b**c**',
  '||a|| ||b||',
  '|||a|||',
  '*|a|*',
  '👍🎉😀',
  '👨‍👩‍👧‍👦 🇩🇪 👍🏽 ❤️',
  '*😀* **😀** ||😀|| `😀`',
  'ü*ü*ü',
  'مرحبا **بالعالم**',
  'a‮b‬c',
  '**a‮b**',
  '‮https://evil.example/moc.knab.www//:sptth',
  'https://evil.example/report‮fdp.exe',
  'http://a.b/x⁦y',
  'http://x\u0085y',
  'http://x﻿ y',
  '*a\u0085*',
  '*a﻿*',
  '(http://a.b)',
  '"http://a.b"',
  '<http://a.b>',
  'http://a.b, http://c.d; http://e.f! http://g.h?',
  'http://a.b/(x)',
  'http://a.b/x).',
  'http://a.b/*x*',
  'http://*****',
  'nhttp://x*|*',
  'ßhttp://a.b',
  '_http://a.b',
  '9http://a.b',
  'HTTP://A.B/Path',
  'HtTpS://a.b',
  'http://',
  'https://.',
  'http://[',
  'http://[*a*',
  'http://[::1]/x',
  'http://[::1]:80/x',
  'http://[zz]/x',
  'http://x:port',
  'http://x:99999',
  'http://x:',
  'http://@a.b',
  'http://u:p@a.b/x',
  'http://a b',
  'http://a%b.c',
  'http://a^b.c',
  'http://a|b.c',
  'http://a\\b.c/x',
  'http://a_b.c',
  'http://-a.b',
  'http://a..b',
  'http://1.2.3.4/x',
  'http://256.1.1.1',
  'http://0x7f.1',
  'http://аpple.com/login',
  'https://bücher.example:8080/Straße?q=ü',
  'https://u@münchen.de',
  'https://a.example/ü',
  'HTTP://ｇoogle.com',
  'https://中文.example/',
  'https://\u{1f600}.example/',
  'http://a.b/​',
  'http://a.b#frag?x=*a*',
  'http://a.b?x=1&y=2',
  'http://a.b/`x`',
  'https://a' + '.'.repeat(30) + 'a',
  'https://a' + '.|*)'.repeat(10) + 'a',
  'http://a!!!a!!!',
  'a ' + '*a '.repeat(50),
  '**a '.repeat(30),
  '||a '.repeat(30),
  '*a'.repeat(12) + '*a '.repeat(30),
  '```x\n'.repeat(20),
  '**||*a*||**',
  '**||*a **b ||c *d* c|| b** *||**',
  '*'.repeat(30) + 'x' + '*'.repeat(30),
  '`' + '*a '.repeat(20),
  '*a* '.repeat(120),
  '`a` '.repeat(120),
  `<@${id}>`.repeat(120),
  'http://a.b '.repeat(120),
  '> *a*\nb\n'.repeat(60),
  '*a* `b` https://c.d '.repeat(40) + '\n> **e**\n```\nx\n```',
];

// More, from pieces that meet in odd ways, the same ones every run.
const pieces = ['*', '**', '||', '|', '`', '```\n', '\n', '\n> ', '> ', ' ', ' ', 'a', 'b', 'ab', '.', ',', '!', ')', '(',
  `<@${id}>`, '<@', '>', 'http://a.b', 'https://x.org/p?q=1', 'http://', 'https://[::1]', 'http://x:1', 'h', 'H',
  'ü', '\u{1f600}', '‮', '⁧', '\u0085', '﻿', ' ', '\t', '~~', '# ', '- ', '1. ', ':smile:',
  '#general', '@everyone', '\\', '[a](http://b.c)', 'http://[', '_', '9', 'ß', 'а'];
let seed = 0x2545f4914f6cdd1dn;
const next = () => {
  seed ^= (seed << 13n) & 0xffffffffffffffffn;
  seed ^= seed >> 7n;
  seed ^= (seed << 17n) & 0xffffffffffffffffn;
  return Number(seed % 1000003n);
};
const generated = [];
for (let n = 0; n < 700; n++) {
  const len = 1 + (next() % 14);
  let s = '';
  for (let k = 0; k < len; k++) s += pieces[next() % pieces.length];
  generated.push(s);
}

/** The links of a tree, in order, as they are shown. */
const labels = (nodes, out = []) => {
  for (const n of nodes) {
    if (n.t === 'link') out.push(linkLabel(n.text));
    if (n.c) labels(n.c, out);
  }
  return out;
};

const vectors = [...hand, ...generated].map((input) => {
  const blocks = parseMarkup(input);
  return {
    input,
    blocks,
    links: blocks.flatMap((b) => (b.c ? labels(b.c) : [])),
    plain: plainText(input),
  };
});
export { vectors };
if (process.argv[1]?.endsWith('markup-vectors.gen.mjs')) {
  writeFileSync(new URL('./markup.vectors.json', import.meta.url), JSON.stringify(vectors, null, 0).replace(/\},\{"input"/g, '},\n{"input"') + '\n');
  console.log(vectors.length, 'vectors');
}
