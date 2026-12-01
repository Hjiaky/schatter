// What the harnesses feed the parsers: text a member could write, built from
// the pieces the parsers look for, the characters that make UTF-8 and UTF-16
// awkward, and anything at all.
import fc from 'fast-check';

const HEX = '0123456789abcdef';
export const TOKENS = [
  '*', '**', '***', '||', '|', '`', '``', '```', '```js', '\n', '\n\n', '> ', '>', '<', ' ', '  ', '\t', '\r', '\r\n',
  'h', 'H', 'http://', 'https://', 'HTTPS://', 'hTtP://', 'https://x.org', 'https://a.b/c?d=e#f', 'http://[::1]', 'https://ü.de',
  'https://xn--n3h.com', 'javascript:', 'JaVaScRiPt:alert(1)', 'data:text/html,<script>alert(1)</script>', 'vbscript:', 'file:///etc/passwd',
  '<script>', '</script>', '<img src=x onerror=alert(1)>', '" onmouseover="alert(1)', "' onclick='x'", '&lt;', '&amp;', '&#106;',
  'a', 'b', 'x', '1', '_', '__', '~', '~~', '[', ']', '(', ')', '[a](https://x.org)', '.', ',', ';', ':', '!', '?', '}', '{', '#', '%', '@', '/', '\\',
  'é', 'ü', 'ß', 'Ω', '中', 'é', '́', '😀', '👍🏽', '👨‍👩‍👧', '‍', '​', '‎', '‏', '‪', '‫', '‬',
  '‭', '‮', '⁦', '⁧', '⁨', '⁩', '﻿', ' ', ' ', ' ', '　', '\u0085', '\u000b', '\u000c',
  '\u0000', '\u0007', '\ud83d', '\ude00', '\udc00\ud800', '�', '￿', '🇩🇪', '#️⃣', '©️',
  '<@', '<@>', '<@' + 'a'.repeat(64) + '>', '<@' + 'A'.repeat(64) + '>', '<@' + 'f'.repeat(63) + '>', '<@' + '0'.repeat(65) + '>',
];

const hexId = fc.array(fc.constantFrom(...HEX), { minLength: 64, maxLength: 64 }).map((a) => `<@${a.join('')}>`);
const piece = fc.oneof(
  { weight: 10, arbitrary: fc.constantFrom(...TOKENS) },
  { weight: 2, arbitrary: hexId },
  { weight: 3, arbitrary: fc.string({ unit: 'binary', maxLength: 6 }) },
  { weight: 2, arbitrary: fc.string({ unit: 'grapheme', maxLength: 4 }) },
  { weight: 1, arbitrary: fc.string({ maxLength: 6 }) },
  // a long run of one piece: where super-linear time shows
  { weight: 1, arbitrary: fc.tuple(fc.constantFrom('*', '**', '||', '`', '*a ', '**a ', '||a ', '.', '_', '[', 'h', '<@', '```\n', '> '), fc.integer({ min: 10, max: 1500 })).map(([p, n]) => p.repeat(n)) },
);

/** A message, of up to roughly `max` code units. */
export const message = (max = 4000) => fc.array(piece, { maxLength: 200 }).map((a) => a.join('').slice(0, max));

/** For the differential: as above, but whole code points only (a server sends UTF-8, so a lone surrogate never reaches either client). */
export const wellFormed = (max = 4000) => message(max).map((s) => s.toWellFormed());
