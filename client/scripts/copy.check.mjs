// Self-check for src/lib/copy.ts: `node scripts/copy.check.mjs`.
import assert from 'node:assert/strict';
import { blocksText, formatCopy } from '../src/lib/copy.ts';
import { parseMarkup } from '../src/lib/markup.ts';

const part = (name, time, text, whole = true) => ({ name, time, text, whole });
const nameOf = (id) => (id === 'a'.repeat(64) ? 'Ada' : id.slice(0, 8));
const text = (content) => blocksText(parseMarkup(content), nameOf);

// The case of the issue: one line per message, "Name (time): text", no empty rows between.
assert.equal(
  formatCopy([
    part('Heribert', '13:45', 'Heribert invites you to a game of pool (2 players).'),
    part('Heribert', '15:54', 'Noch da?'),
  ]),
  'Heribert (13:45): Heribert invites you to a game of pool (2 players).\nHeribert (15:54): Noch da?',
);
// Empty rows and spaces the layout left around a text are not copied.
assert.equal(formatCopy([part('A', '1:00', '\n\n  hi  \n\n\n\n'), part('B', '1:01', 'yo\n')]), 'A (1:00): hi\nB (1:01): yo');
// Inside a text, one empty line stays (it was typed), more become one, and Windows line ends one kind.
assert.equal(formatCopy([part('A', '1:00', 'one\r\n\r\ntwo\n\n\n\nthree')]), 'A (1:00): one\n\ntwo\n\nthree');
// A part of one message's text is copied as it is, without name or time.
assert.equal(formatCopy([part('A', '1:00', ' lo wor ', false)]), 'lo wor');
// A whole single message keeps who and when.
assert.equal(formatCopy([part('A', '1:00', 'hello')]), 'A (1:00): hello');
// Partly selected messages at the edges of a longer selection are still named.
assert.equal(
  formatCopy([part('A', '1:00', 'end of it', false), part('B', '1:01', 'all'), part('C', '1:02', 'start', false)]),
  'A (1:00): end of it\nB (1:01): all\nC (1:02): start',
);
// Messages with nothing selected in their text are left out; nothing selected copies nothing.
assert.equal(formatCopy([part('A', '1:00', '  '), part('B', '1:01', 'x', false)]), 'x');
assert.equal(formatCopy([part('A', '1:00', '\n')]), '');
assert.equal(formatCopy([]), '');

// A message's text: marks dropped, lines kept, mentions by name, quotes and code as typed.
assert.equal(text('**bold** and *it* and ||secret||'), 'bold and it and secret');
assert.equal(text(`hi <@${'a'.repeat(64)}>`), 'hi @Ada');
assert.equal(text('one\ntwo'), 'one\ntwo');
assert.equal(text('> quoted\n> more\n>\nreply'), '> quoted\n> more\n>\nreply');
assert.equal(text('look:\n```js\nlet x = 1;\n```\ndone'), 'look:\nlet x = 1;\ndone');
assert.equal(text('see https://a.example/x.'), 'see https://a.example/x.');
assert.equal(text(''), '');

console.log('copy: ok');
