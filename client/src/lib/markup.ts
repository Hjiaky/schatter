// The small markdown subset messages are shown with. The text on the wire is
// what the author typed; this only decides how it is displayed. It produces
// a tree that is rendered as elements, never as HTML.
//
// A message is anyone's to write and a server's to send, so the parse is
// linear in the text (times the bounded depth of nested marks), and a
// message makes at most MAX_PIECES formatted pieces; past that, the rest is
// plain text. The native client reads messages by the same rules
// (`native/src/ui/markup.rs`): what whitespace is, where a word starts, where
// an address ends and which addresses are skipped whole.

export type Inline =
  | { t: 'text'; text: string }
  | { t: 'link'; text: string; href: string }
  | { t: 'code'; text: string }
  /** A member pinged by id; shown with their current name. */
  | { t: 'mention'; id: string }
  | { t: 'b' | 'i' | 'spoiler'; c: Inline[] };

export type Block = { t: 'p' | 'quote'; c: Inline[] } | { t: 'pre'; text: string };

/** How deep marks nest before the rest is plain text. */
const MAX_DEPTH = 8;
/**
 * The most formatted pieces (links, mentions, code, bold, italic, spoilers) one message makes.
 * Each is an element on the page; past this, the rest of the message is plain text.
 */
export const MAX_PIECES = 100;

/** Whitespace as both clients count it: Unicode's White_Space (Rust's `char::is_whitespace`). */
const SPACE = '\\t\\n\\v\\f\\r \\u0085\\u00a0\\u1680\\u2000-\\u200a\\u2028\\u2029\\u202f\\u205f\\u3000';
const SPACE_RE = new RegExp(`[${SPACE}]`);
const SPACES = new RegExp(`[${SPACE}]+`, 'g');
/** One code unit (or none, at an end) is whitespace. Every whitespace character is one code unit. */
export const isSpace = (c: string | undefined) => c === undefined || SPACE_RE.test(c);

/**
 * Characters that change the direction text is drawn in. An address ends at one, so none is
 * ever inside a link, where it would draw one address as another.
 */
const BIDI = /[؜‎‏‪-‮⁦-⁩]/;
/** What ends an address besides whitespace and BIDI. */
const STOPS = '<>"\'`';
/** Trailing punctuation is almost never part of an address. */
const TRAILING = '.,;:!?)]}*|';
/** Letters, digits (Rust's `char::is_alphanumeric`) and `_`: an address starts only after none of these. */
const WORDISH = /[\p{Alphabetic}\p{N}_]/u;

/** Whether `i` starts a word: the character before it is not a letter, digit or `_`. */
function atWord(text: string, i: number): boolean {
  if (i === 0) return true;
  let from = i - 1;
  const unit = text.charCodeAt(from);
  if (unit >= 0xdc00 && unit <= 0xdfff && from > 0) {
    const high = text.charCodeAt(from - 1);
    if (high >= 0xd800 && high <= 0xdbff) from--;
  }
  return !WORDISH.test(String.fromCodePoint(text.codePointAt(from) ?? 0));
}

/** The length of `http://` or `https://` (any case) at `i`, or 0. */
function schemeAt(text: string, i: number): number {
  const low = (k: number) => {
    const c = text.charCodeAt(i + k);
    return c >= 65 && c <= 90 ? c + 32 : c;
  };
  if (low(0) !== 104 || low(1) !== 116 || low(2) !== 116 || low(3) !== 112) return 0;
  const at = low(4) === 115 ? 5 : 4;
  return text.startsWith('://', i + at) ? at + 3 : 0;
}

/**
 * The bare address at `i`: `span`, all of it up to whitespace, a STOP or a BIDI character, and
 * `len`, the address without trailing punctuation. None when nothing but punctuation follows
 * the scheme. Linear: one pass forward, one back.
 */
function addressAt(text: string, i: number): { span: number; len: number } | null {
  const scheme = schemeAt(text, i);
  if (!scheme) return null;
  let end = i + scheme;
  while (end < text.length) {
    const c = text[end];
    if (SPACE_RE.test(c) || STOPS.includes(c) || BIDI.test(c)) break;
    end++;
  }
  let trimmed = end;
  while (trimmed > i + scheme && TRAILING.includes(text[trimmed - 1])) trimmed--;
  if (trimmed === i + scheme) return null;
  return { span: end - i, len: trimmed - i };
}

/** What a message's text may spend on formatted pieces. */
type Budget = { left: number };

/** Plain text with bare http(s) addresses turned into links. */
function linked(text: string, out: Inline[], budget: Budget): void {
  let plain = 0;
  for (let i = 0; i < text.length; ) {
    const c = text[i];
    const found = (c === 'h' || c === 'H') && atWord(text, i) ? addressAt(text, i) : null;
    if (!found) {
      i++;
      continue;
    }
    const url = text.slice(i, i + found.len);
    if (budget.left > 0 && isWebAddress(url)) {
      if (i > plain) out.push({ t: 'text', text: text.slice(plain, i) });
      out.push({ t: 'link', text: url, href: url });
      budget.left--;
      plain = i + found.len;
    }
    // Taken whole either way: a later `h` inside it starts nothing.
    i += found.len;
  }
  if (plain < text.length) out.push({ t: 'text', text: text.slice(plain) });
}

function isWebAddress(url: string): boolean {
  try {
    const { protocol } = new URL(url);
    return protocol === 'http:' || protocol === 'https:';
  } catch {
    return false;
  }
}

/**
 * A link's address as it is shown: as typed, except a host that is not plain ASCII, which is
 * shown as the browser goes to it (`xn--…`), so `аррӏе.com` in Cyrillic cannot pass for
 * `apple.com`.
 */
export function linkLabel(url: string): string {
  const start = schemeAt(url, 0);
  if (!start) return url;
  let end = start;
  while (end < url.length && !'/?#\\'.includes(url[end])) end++;
  // Printable ASCII only: nothing to mistake.
  if (/^[\x21-\x7e]*$/.test(url.slice(start, end))) return url;
  try {
    const u = new URL(url);
    const who = u.username || u.password ? `${u.username}${u.password ? `:${u.password}` : ''}@` : '';
    return url.slice(0, start) + who + u.host + url.slice(end);
  } catch {
    return url;
  }
}

const MENTION_AT = /<@([0-9a-f]{64})>/y;

const MARKS = [
  ['**', 'b'],
  ['||', 'spoiler'],
  ['*', 'i'],
] as const;

/** `closing` found no closer at all: none opened later in the same text can find one either. */
const NO_CLOSER = -2;

/** Where the span opened by `mark` at `from` closes; -1 if it opens nothing, NO_CLOSER if it does not close. */
function closing(text: string, mark: string, from: number): number {
  // An opening mark hugs the text it opens; `2 * 3` opens nothing.
  if (isSpace(text[from + mark.length])) return -1;
  for (let at = text.indexOf(mark, from + mark.length + 1); at >= 0; at = text.indexOf(mark, at + 1)) {
    if (!isSpace(text[at - 1])) return at;
  }
  return NO_CLOSER;
}

export function parseInline(text: string, depth = 0, budget: Budget = { left: MAX_PIECES }): Inline[] {
  const out: Inline[] = [];
  let plain = 0;
  const flush = (to: number) => {
    if (to > plain) linked(text.slice(plain, to), out, budget);
  };
  // The marks that found no closer from some position. A later opener of the same mark
  // looks at fewer places, so it finds none either; not looking again keeps this linear.
  const unclosed = new Set<string>();
  for (let i = 0; i < text.length; ) {
    // An address is taken whole, whatever marks it contains.
    const c = text[i];
    const address = (c === 'h' || c === 'H') && atWord(text, i) ? addressAt(text, i) : null;
    if (address) {
      i += address.span;
      continue;
    }
    if (budget.left > 0) {
      MENTION_AT.lastIndex = i;
      const mention = c === '<' ? MENTION_AT.exec(text) : null;
      if (mention) {
        flush(i);
        out.push({ t: 'mention', id: mention[1] });
        budget.left--;
        plain = i = i + mention[0].length;
        continue;
      }
      if (c === '`') {
        const end = text.indexOf('`', i + 1);
        if (end > i + 1) {
          flush(i);
          out.push({ t: 'code', text: text.slice(i + 1, end) });
          budget.left--;
          plain = i = end + 1;
          continue;
        }
      }
    }
    const mark = depth < MAX_DEPTH && budget.left > 0 ? MARKS.find(([m]) => text.startsWith(m, i)) : undefined;
    let end = -1;
    if (mark && !unclosed.has(mark[0])) {
      end = closing(text, mark[0], i);
      if (end === NO_CLOSER) unclosed.add(mark[0]);
    }
    if (mark && end >= 0) {
      flush(i);
      budget.left--;
      out.push({ t: mark[1], c: parseInline(text.slice(i + mark[0].length, end), depth + 1, budget) });
      plain = i = end + mark[0].length;
      continue;
    }
    i += mark ? mark[0].length : 1;
  }
  flush(text.length);
  return out;
}

/** `line` without the whitespace at its end; a loop, as a `\s+$` pattern backtracks. */
function trimEnd(line: string): string {
  let end = line.length;
  while (end > 0 && isSpace(line[end - 1])) end--;
  return line.slice(0, end);
}

export function parseMarkup(content: string): Block[] {
  const blocks: Block[] = [];
  const lines = content.split('\n');
  const budget: Budget = { left: MAX_PIECES };
  // The lines that can close a code block, in order; each opening line takes the first after it.
  const closers: number[] = [];
  lines.forEach((l, j) => {
    if (l.startsWith('```') && trimEnd(l) === '```') closers.push(j);
  });
  let next = 0;
  let run: string[] = [];
  let quoting = false;
  const flush = () => {
    if (run.length > 0) blocks.push({ t: quoting ? 'quote' : 'p', c: parseInline(run.join('\n'), 0, budget) });
    run = [];
  };
  for (let i = 0; i < lines.length; i++) {
    const line = lines[i];
    if (line.startsWith('```')) {
      while (next < closers.length && closers[next] <= i) next++;
      if (next < closers.length) {
        const end = closers[next];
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

/**
 * The text of a message without its marks, for one-line previews; `between` stands between its
 * blocks (a reply's quote keeps them apart with " · "). A link's host is written as the chat
 * writes it (Punycode where it is not plain ASCII), so a look-alike shows in a notification too.
 */
export function plainText(content: string, nameOf: (id: string) => string = (id) => id.slice(0, 8), between = ' '): string {
  const flat = (nodes: Inline[]): string =>
    nodes
      .map((n) =>
        'c' in n
          ? n.t === 'spoiler'
            ? '▒▒▒'
            : flat(n.c)
          : n.t === 'mention'
            ? `@${nameOf(n.id)}`
            : n.t === 'link'
              ? linkLabel(n.text)
              : n.text,
      )
      .join('');
  const one = parseMarkup(content)
    .map((b) => (b.t === 'pre' ? b.text : flat(b.c)))
    .filter((text) => between === ' ' || text.trim())
    .join(between)
    .replace(SPACES, ' ');
  return one.slice(one.startsWith(' ') ? 1 : 0, one.endsWith(' ') && one.length > 1 ? -1 : undefined);
}
