// Shared by the harnesses: render a tree the way Rich.svelte does (elements
// and text nodes, attributes set one by one), the checks on the result, and
// where findings are written.
import { appendFileSync, mkdirSync } from 'node:fs';

/** Rich.svelte, element for element: links get href, target and rel; mentions a span; spoilers a span with a button role. */
export function render(doc, blocks, root) {
  const inline = (nodes, parent) => {
    for (const n of nodes) {
      if (n.t === 'text') parent.appendChild(doc.createTextNode(n.text));
      else if (n.t === 'link') {
        const a = doc.createElement('a');
        a.setAttribute('href', n.href);
        a.setAttribute('target', '_blank');
        a.setAttribute('rel', 'noopener noreferrer nofollow');
        a.textContent = n.text;
        parent.appendChild(a);
      } else if (n.t === 'code') {
        const c = doc.createElement('code');
        c.textContent = n.text;
        parent.appendChild(c);
      } else if (n.t === 'mention') {
        const s = doc.createElement('span');
        s.className = 'at';
        s.textContent = '@' + n.id.slice(0, 8);
        parent.appendChild(s);
      } else {
        const el = doc.createElement(n.t === 'b' ? 'strong' : n.t === 'i' ? 'em' : 'span');
        if (n.t === 'spoiler') {
          el.className = 'spoiler';
          el.setAttribute('role', 'button');
          el.setAttribute('tabindex', '0');
        }
        inline(n.c, el);
        parent.appendChild(el);
      }
    }
  };
  for (const b of blocks) {
    if (b.t === 'pre') {
      const d = doc.createElement('div');
      const pre = doc.createElement('pre');
      const code = doc.createElement('code');
      code.textContent = b.text;
      pre.appendChild(code);
      d.appendChild(pre);
      root.appendChild(d);
    } else {
      const el = doc.createElement(b.t === 'quote' ? 'blockquote' : 'div');
      inline(b.c, el);
      root.appendChild(el);
    }
  }
}

const ALLOWED = new Set(['DIV', 'PRE', 'CODE', 'BLOCKQUOTE', 'A', 'SPAN', 'STRONG', 'EM']);
const ATTRS = new Set(['href', 'target', 'rel', 'class', 'role', 'tabindex']);

/**
 * What is rendered holds nothing that runs: only the elements and attributes
 * Rich.svelte makes, links only to http(s); and serialised and parsed again
 * (the DOM-parse oracle) it is the same tree, so no text became markup.
 */
export function checkDom(window, root, input) {
  const walk = (el) => {
    for (const e of el.querySelectorAll('*')) {
      if (!ALLOWED.has(e.tagName)) throw new Error(`element ${e.tagName}`);
      for (const a of e.attributes) {
        if (!ATTRS.has(a.name)) throw new Error(`attribute ${a.name}`);
      }
      if (e.tagName === 'A') {
        // Node's URL (ada) is a WHATWG parser like a browser's; jsdom's own
        // (whatwg-url) disagrees with it on some IDNA hosts.
        // One that does not parse is inert (the reparse turns NUL to U+FFFD).
        if (!URL.canParse(e.getAttribute('href'), 'https://base.invalid/')) continue;
        const u = new URL(e.getAttribute('href'), 'https://base.invalid/');
        if (u.protocol !== 'http:' && u.protocol !== 'https:') throw new Error(`href with ${u.protocol}`);
        if (u.href.startsWith('https://base.invalid/')) throw new Error(`relative href ${e.getAttribute('href')}`);
      }
    }
  };
  walk(root);
  const again = window.document.createElement('div');
  // parse5 (jsdom's parser) throws on a lone surrogate, which a browser
  // takes; a server's JSON holds none (serde refuses them), so they are
  // made U+FFFD before the reparse.
  again.innerHTML = root.innerHTML.toWellFormed();
  walk(again);
  if (again.querySelectorAll('*').length !== root.querySelectorAll('*').length) throw new Error('reparse changed the element count');
  // Text nodes can only differ where a serialiser cannot keep them (\r, \0): not markup.
  const norm = (t) => t.toWellFormed().replace(/\r\n?/g, '\n').replace(/\0/g, '');
  if (norm(again.textContent) !== norm(root.textContent)) throw new Error('reparse changed the text');
}

const FINDINGS = new URL('./findings/', import.meta.url);
/** Writes an input that broke something, to be minimised and confirmed by hand. */
export function record(kind, input, why) {
  mkdirSync(FINDINGS, { recursive: true });
  appendFileSync(new URL(`${kind}.jsonl`, FINDINGS), JSON.stringify({ why, input }) + '\n');
}
