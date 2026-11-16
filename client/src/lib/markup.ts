// The small markdown subset messages are shown with. The text on the wire is
// what the author typed; this only decides how it is displayed. It produces
// a tree that is rendered as elements, never as HTML.

export type Inline =
  | { t: 'text'; text: string }
  | { t: 'link'; text: string; href: string }
  | { t: 'code'; text: string }
  /** A member pinged by id; shown with their current name. */
  | { t: 'mention'; id: string }
  | { t: 'b' | 'i' | 'spoiler'; c: Inline[] };

export type Block = { t: 'p' | 'quote'; c: Inline[] } | { t: 'pre'; text: string };

const URL_RE = /\bhttps?:\/\/[^\s<>"'`]+/gi;
/** The same, matching only at one position. */
const URL_AT = new RegExp(URL_RE.source, 'iy');

/** Plain text with bare http(s) addresses turned into links. */
function linked(text: string, out: Inline[]): void {
  let last = 0;
  for (const m of text.matchAll(URL_RE)) {
    // Trailing punctuation is almost never part of the link.
    const url = m[0].replace(/[.,;:!?)\]}*|]+$/, '') || m[0];
    try {
      const { protocol } = new URL(url);
      if (protocol !== 'http:' && protocol !== 'https:') continue;
    } catch {
      continue;
    }
    if (m.index > last) out.push({ t: 'text', text: text.slice(last, m.index) });
    out.push({ t: 'link', text: url, href: url });
    last = m.index + url.length;
  }
  if (last < text.length) out.push({ t: 'text', text: text.slice(last) });
}

const MENTION_AT = /<@([0-9a-f]{64})>/y;

const MARKS = [
  ['**', 'b'],
  ['||', 'spoiler'],
  ['*', 'i'],
] as const;

/** Where the span opened by `mark` at `from` closes, or -1 if it does not. */
function closing(text: string, mark: string, from: number): number {
  // An opening mark hugs the text it opens; `2 * 3` opens nothing.
  if (/\s|^$/.test(text[from + mark.length] ?? '')) return -1;
  for (let at = text.indexOf(mark, from + mark.length + 1); at >= 0; at = text.indexOf(mark, at + 1)) {
    if (!/\s/.test(text[at - 1])) return at;
  }
  return -1;
}

export function parseInline(text: string, depth = 0): Inline[] {
  const out: Inline[] = [];
  let plain = 0;
  const flush = (to: number) => {
    if (to > plain) linked(text.slice(plain, to), out);
  };
  for (let i = 0; i < text.length; ) {
    // An address is taken whole, whatever marks it contains.
    URL_AT.lastIndex = i;
    const url = text[i] === 'h' || text[i] === 'H' ? URL_AT.exec(text) : null;
    if (url) {
      i += url[0].length;
      continue;
    }
    MENTION_AT.lastIndex = i;
    const mention = text[i] === '<' ? MENTION_AT.exec(text) : null;
    if (mention) {
      flush(i);
      out.push({ t: 'mention', id: mention[1] });
      plain = i = i + mention[0].length;
      continue;
    }
    if (text[i] === '`') {
      const end = text.indexOf('`', i + 1);
      if (end > i + 1) {
        flush(i);
        out.push({ t: 'code', text: text.slice(i + 1, end) });
        plain = i = end + 1;
        continue;
      }
    }
    const mark = depth < 8 ? MARKS.find(([m]) => text.startsWith(m, i)) : undefined;
    const end = mark ? closing(text, mark[0], i) : -1;
    if (mark && end >= 0) {
      flush(i);
      out.push({ t: mark[1], c: parseInline(text.slice(i + mark[0].length, end), depth + 1) });
      plain = i = end + mark[0].length;
      continue;
    }
    i += mark ? mark[0].length : 1;
  }
  flush(text.length);
  return out;
}

export function parseMarkup(content: string): Block[] {
  const blocks: Block[] = [];
  const lines = content.split('\n');
  let run: string[] = [];
  let quoting = false;
  const flush = () => {
    if (run.length > 0) blocks.push({ t: quoting ? 'quote' : 'p', c: parseInline(run.join('\n')) });
    run = [];
  };
  for (let i = 0; i < lines.length; i++) {
    const line = lines[i];
    if (line.startsWith('```')) {
      const end = lines.findIndex((l, j) => j > i && l.trimEnd() === '```');
      if (end > i) {
        flush();
        // The rest of the opening line is a language name; it is not shown.
        blocks.push({ t: 'pre', text: lines.slice(i + 1, end).join('\n') });
        i = end;
        continue;
      }
    }
    const quote = line.startsWith('> ') || line === '>';
    if (quote !== quoting) flush();
    quoting = quote;
    run.push(quote ? line.slice(2) : line);
  }
  flush();
  return blocks;
}

/** The text of a message without its marks, for one-line previews. */
export function plainText(content: string, nameOf: (id: string) => string = (id) => id.slice(0, 8)): string {
  const flat = (nodes: Inline[]): string =>
    nodes
      .map((n) =>
        'c' in n ? (n.t === 'spoiler' ? '▒▒▒' : flat(n.c)) : n.t === 'mention' ? `@${nameOf(n.id)}` : n.text,
      )
      .join('');
  return parseMarkup(content)
    .map((b) => (b.t === 'pre' ? b.text : flat(b.c)))
    .join(' ')
    .replace(/\s+/g, ' ')
    .trim();
}
