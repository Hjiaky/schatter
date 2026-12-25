// What a copied piece of the message list reads as (#75): in one message the text that is selected,
// over more than one a line per message, "Name (time): text", with nothing of the layout in it (no
// names on their own lines, no times, no labels, no empty rows).
import type { Block, Inline } from './markup';

/** One message the selection touches: who wrote it, when, and the part of its text that is selected. */
export interface CopyPart {
  name: string;
  time: string;
  text: string;
  /** What is selected of it, as it is seen; empty for files, which `text` names. */
  selected: string;
}

/** A message's text as it reads, line by line: marks dropped, quotes kept as "> ", code as typed. */
export function blocksText(blocks: Block[], nameOf: (id: string) => string): string {
  const flat = (nodes: Inline[]): string =>
    nodes.map((n) => ('c' in n ? flat(n.c) : n.t === 'mention' ? `@${nameOf(n.id)}` : n.text)).join('');
  return blocks
    .map((b) =>
      b.t === 'pre'
        ? b.text
        : b.t === 'quote'
          ? flat(b.c)
              .split('\n')
              .map((line) => (line ? `> ${line}` : '>'))
              .join('\n')
          : flat(b.c),
    )
    .join('\n');
}

/** Line ends made one kind, spaces at line ends dropped, runs of empty lines made one, the ends trimmed. */
function tidy(text: string): string {
  return text
    .replace(/\r\n?/g, '\n')
    .replace(/[ \t]+$/gm, '')
    .replace(/\n{3,}/g, '\n\n')
    .trim();
}

/**
 * The plain text for a copied selection. What is selected in one message, all of it or a part, is
 * copied as it is; over more than one it is one line per message, "Name (time): text". Messages
 * with nothing selected in their text are left out.
 */
export function formatCopy(parts: CopyPart[]): string {
  const kept = parts.map((p) => ({ ...p, text: tidy(p.text) })).filter((p) => p.text);
  if (kept.length === 1) return tidy(kept[0].selected) || kept[0].text;
  return kept.map((p) => `${p.name} (${p.time}): ${p.text}`).join('\n');
}

const BLOCKS = new Set(['DIV', 'P', 'PRE', 'BLOCKQUOTE', 'LI', 'UL', 'OL']);

/** The text of a piece of the page as it reads: blocks on lines of their own, buttons and hints left out. */
function nodeText(root: Node): string {
  let out = '';
  const walk = (node: Node) => {
    for (const child of node.childNodes) {
      if (child.nodeType === 3) {
        out += child.nodeValue ?? '';
      } else if (child.nodeType === 1) {
        const el = child as Element;
        if (el.matches('button, .edited')) continue;
        if (el.tagName === 'BR') {
          out += '\n';
          continue;
        }
        const block = BLOCKS.has(el.tagName);
        if (block && out && !out.endsWith('\n')) out += '\n';
        walk(el);
        if (block && out && !out.endsWith('\n')) out += '\n';
      }
    }
  };
  walk(root);
  return out;
}

/**
 * What of `el` the range covers: null if nothing, else its text and whether that is all of it.
 * Only the element's own text counts; what lies around it in the range does not.
 */
export function selectedIn(range: Range, el: Element): { text: string; whole: boolean } | null {
  if (!range.intersectsNode(el)) return null;
  const all = document.createRange();
  all.selectNodeContents(el);
  const part = all.cloneRange();
  if (range.compareBoundaryPoints(Range.START_TO_START, all) > 0) part.setStart(range.startContainer, range.startOffset);
  if (range.compareBoundaryPoints(Range.END_TO_END, all) < 0) part.setEnd(range.endContainer, range.endOffset);
  const text = nodeText(part.cloneContents());
  return { text, whole: tidy(text) === tidy(nodeText(all.cloneContents())) };
}
