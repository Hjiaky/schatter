// The marks of markup.ts, put around what is selected in the composer. Nothing is formatted
// here: the text gets the characters a person would have typed, and markup.ts reads them.

import { isSpace, parseMarkup, type Inline } from './markup.ts';

export type Format = 'bold' | 'italic' | 'spoiler' | 'code' | 'block' | 'quote';

/** Every format there is, as it is typed: what stands before the words and what after. `↵` is a new line. */
export const FORMATS: readonly { id: Format; open: string; close: string }[] = [
  { id: 'bold', open: '**', close: '**' },
  { id: 'italic', open: '*', close: '*' },
  { id: 'spoiler', open: '||', close: '||' },
  { id: 'code', open: '`', close: '`' },
  { id: 'block', open: '```↵', close: '↵```' },
  { id: 'quote', open: '> ', close: '' },
];

const INLINE: Partial<Record<Format, string>> = { bold: '**', italic: '*', spoiler: '||', code: '`' };

/** One change to a text: `insert` takes the place of `from`..`to`, then `start`..`end` is selected. */
export interface Edit {
  from: number;
  to: number;
  insert: string;
  start: number;
  end: number;
}

/** How many of `c` stand in a row before `i` (step -1) or from `i` on (step 1). */
function run(text: string, c: string, i: number, step: 1 | -1): number {
  let n = 0;
  for (let k = step < 0 ? i - 1 : i; text[k] === c; k += step) n++;
  return n;
}

/** Whether `mark` already stands on both sides of `s`..`e`. Three stars are bold and italic, two only bold. */
function marked(text: string, mark: string, s: number, e: number): boolean {
  if (mark !== '*' && mark !== '**') return text.slice(s - mark.length, s) === mark && text.startsWith(mark, e);
  const stars = Math.min(run(text, '*', s, -1), run(text, '*', e, 1));
  return mark === '*' ? stars === 1 || stars >= 3 : stars >= 2;
}

/**
 * The change that gives the selection `start`..`end` of `text` a format, or takes it away
 * where it has it. Without a selection the marks are put down with the caret between them.
 */
export function format(text: string, start: number, end: number, kind: Format): Edit {
  // A selection is whatever a field says it is: brought into the text, in order.
  const within = (n: number) => Math.max(0, Math.min(Math.trunc(n) || 0, text.length));
  let s = Math.min(within(start), within(end));
  let e = Math.max(within(start), within(end));

  if (kind === 'quote') {
    // Whole lines; a selection that ends at the start of a line does not take that line.
    if (e > s && text[e - 1] === '\n') e--;
    const from = text.lastIndexOf('\n', s - 1) + 1;
    const at = text.indexOf('\n', e);
    const to = at < 0 ? text.length : at;
    const lines = text.slice(from, to).split('\n');
    const quoted = lines.every((l) => l.startsWith('> ') || l === '>');
    const insert = lines.map((l) => (quoted ? l.slice(2) : `> ${l}`)).join('\n');
    const after = from + insert.length;
    return { from, to, insert, start: s === e ? after : from, end: after };
  }

  if (kind === 'block') {
    // The fences stand on lines of their own.
    const before = s > 0 && text[s - 1] !== '\n' ? '\n' : '';
    const after = e < text.length && text[e] !== '\n' ? '\n' : '';
    const inner = s + before.length + 4;
    return { from: s, to: e, insert: `${before}\`\`\`\n${text.slice(s, e)}\n\`\`\`${after}`, start: inner, end: inner + e - s };
  }

  const mark = INLINE[kind]!;
  // A mark hugs its words: the whitespace at the ends of the selection stays outside.
  while (s < e && isSpace(text[s])) s++;
  while (e > s && isSpace(text[e - 1])) e--;
  const n = mark.length;
  if (marked(text, mark, s, e) && (s < e || text.slice(s - n, s + n) === mark + mark)) {
    return { from: s - n, to: e + n, insert: text.slice(s, e), start: s - n, end: e - n };
  }
  return { from: s, to: e, insert: mark + text.slice(s, e) + mark, start: s + n, end: e + n };
}

/** Whether `text` is shown as anything but the words typed: a draft without marks needs no preview. */
export function formatted(text: string): boolean {
  const marks = (nodes: Inline[]): boolean => nodes.some((n) => n.t === 'code' || 'c' in n);
  return parseMarkup(text).some((b) => b.t !== 'p' || marks(b.c));
}
