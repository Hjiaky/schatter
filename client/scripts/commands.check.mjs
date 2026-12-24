// Self-check for src/lib/commands.ts: `node scripts/commands.check.mjs`.
import assert from 'node:assert/strict';
import { MAX_LISTED, commandOk, commandsFor, commandsIn } from '../src/lib/commands.ts';

// What may stand on a button: the same list as in `commands_read_as_what_they_are` (server/src/ws.rs).
const longest = `/${'ß'.repeat(47)}`;
for (const good of ['/s', '/status', '/stumm 1h', '/größe', '/7', '/a **b** @c', '/状態', longest]) {
  assert.equal(commandOk(good), true, JSON.stringify(good));
}
for (const bad of [
  '', '/', 'status', ' /status', '/ status', '//status', '/-x', '/status ', '/a  b',
  '/a\nb', '/a\rb', '/a\tb', '/a\0b', '/a\u007fb', '/a\u0085b', '/a\u00a0b',
  '/a\u3000b', '/a\u2028b', '/a\u202eb', '/a\u2066b', '/a\u200bb',
  '/a\u200db', '/a\u3164b', '/a\ufeff', '/\u{1f980}', `${longest}x`,
  // What JSON brings and Rust has no string for.
  '/a\ud83e', 7, null, undefined, ['/a'], { length: 2 },
]) {
  assert.equal(commandOk(bad), false, JSON.stringify(bad));
}

// Out of a `meta`: all of a list or none of it.
const meta = (cmds) => JSON.stringify({ cmds });
assert.deepEqual(commandsIn(meta(['/a', '/b c'])), ['/a', '/b c']);
for (const none of [undefined, '', '{', 'null', '7', '[]', '{}', meta(null), meta('/a'), meta({ 0: '/a' }), meta([]), meta(['/a', '/a']), meta(['/a', 'b']), meta([...'123456789'].map((n) => `/${n}`))]) {
  assert.deepEqual(commandsIn(none), [], String(none));
}

// While typing: from the newest message on, each once, and not what stands there already.
const offered = [['/status', '/alt'], ['/stumm 1h', '/status'], ['/hilfe']];
assert.deepEqual(commandsFor('/', offered), ['/hilfe', '/stumm 1h', '/status', '/alt']);
assert.deepEqual(commandsFor('/ST', offered), ['/stumm 1h', '/status']);
assert.deepEqual(commandsFor('/status', offered), []);
assert.deepEqual(commandsFor('/x', offered), []);
for (const draft of ['', 'status', ' /', `/${'a'.repeat(4000)}`]) assert.deepEqual(commandsFor(draft, offered), []);
const many = Array.from({ length: 40 }, (_, n) => [`/c${n}`]);
assert.equal(commandsFor('/', many).length, MAX_LISTED);

console.log('commands: ok');
