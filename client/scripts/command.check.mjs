// Self-check for a bot's commands (src/lib/command.ts): `node scripts/command.check.mjs`.
// docs/design/bots-proposal.md section 15: every limit at its end and one past it, names, kinds
// and keys, runs that fit and runs that do not, and input that is hostile in size or shape.
// `readList` and `readRun` never throw.
import assert from 'node:assert/strict';
import { COMMAND_LIMITS, commandsPayload, fits, readList, readRun, readableLine, runMeta, runWords } from '../src/lib/command.ts';

const list = (...commands) => JSON.stringify({ v: 1, list: commands });
const ok = (l, what) => assert.ok(readList(l), what);
const none = (l, what) => assert.equal(readList(l), null, what);
const rep = (c, n) => c.repeat(n);
const options = (n) => Array.from({ length: n }, (_, i) => ({ id: `o${i}`, label: `O${i}` }));

const deploy = {
  name: 'deploy',
  desc: 'Deploy a branch',
  args: [
    { name: 'target', kind: 'choice', need: true, options: [{ id: 'staging', label: 'Staging' }, { id: 'live', label: 'Live' }] },
    { name: 'who', kind: 'member' },
    { name: 'times', kind: 'number', need: false },
    { name: 'note', kind: 'text' },
  ],
};
const where = { name: 'where', desc: 'Say where', args: [{ name: 'place', kind: 'channel', need: true }] };

// --- lists ------------------------------------------------------------------------
const read = readList(list(deploy, where, { name: 'ping', desc: 'Pong' }));
assert.equal(read.length, 3);
assert.equal(read[0].args[0].need, true);
assert.equal(read[0].args[1].need, false, 'need absent is false');
assert.deepEqual(read[2].args, [], 'no args is none');
assert.deepEqual(readList(list()), [], 'an empty list is a list');

for (const l of [undefined, null, 5, {}, '', '[]', '{}', 'null', '{', 'not json', JSON.stringify({ v: 1 }), JSON.stringify({ list: [] })]) none(l, `no list in ${String(l)}`);
for (const v of [0, 2, '1', 1.5, null, true]) none(JSON.stringify({ v, list: [] }), `version ${JSON.stringify(v)}`);
none(JSON.stringify({ v: 1, list: [], x: 1 }), 'an unknown key');
none('{"v":1,\n"list":[]}', 'a line break');
none(JSON.stringify({ v: 1, list: [] }) + rep(' ', COMMAND_LIMITS.listBytes), 'larger than a list may be');

const many = (n) => Array.from({ length: n }, (_, i) => ({ name: `c${i}`, desc: 'D' }));
ok(list(...many(COMMAND_LIMITS.commands)), '20 commands');
none(list(...many(COMMAND_LIMITS.commands + 1)), '21 commands');
ok(list({ name: rep('a', 24), desc: rep('d', 100) }), 'a name of 24, a description of 100');
none(list({ name: rep('a', 25), desc: 'D' }), 'a name of 25');
none(list({ name: 'a', desc: rep('d', 101) }), 'a description of 101');
ok(list({ name: 'a', desc: rep('ü', 100) }), 'characters, not bytes');
for (const name of ['', 'Deploy', 'de-ploy', 'de_ploy', 'a b', 'ä', '/a', 5, null]) none(list({ name, desc: 'D' }), `name ${JSON.stringify(name)}`);
for (const desc of ['', ' ', '　', 'a\nb', 'a\tb', 'a‮b', 'a b', '\u0000', 5]) none(list({ name: 'a', desc }), `description ${JSON.stringify(desc)}`);
none(list({ name: 'a', desc: 'D' }, { name: 'a', desc: 'E' }), 'a name twice');
none(list({ name: 'a', desc: 'D', x: 1 }), 'an unknown key in a command');

const arg = (a) => list({ name: 'a', desc: 'D', args: [a] });
const args = (n) => list({ name: 'a', desc: 'D', args: Array.from({ length: n }, (_, i) => ({ name: `a${i}`, kind: 'text' })) });
ok(args(COMMAND_LIMITS.args), '4 arguments');
none(args(COMMAND_LIMITS.args + 1), '5 arguments');
none(list({ name: 'a', desc: 'D', args: [{ name: 'x', kind: 'text' }, { name: 'x', kind: 'number' }] }), 'an argument twice');
none(list({ name: 'a', desc: 'D', args: {} }), 'args not a list');
for (const kind of ['text', 'number', 'member', 'channel']) ok(arg({ name: 'x', kind }), kind);
for (const kind of ['role', 'Text', '', 5, null]) none(arg({ name: 'x', kind }), `kind ${JSON.stringify(kind)}`);
for (const need of [1, 'yes', null]) none(arg({ name: 'x', kind: 'text', need }), `need ${JSON.stringify(need)}`);
none(arg({ name: 'x', kind: 'text', x: 1 }), 'an unknown key in an argument');
none(arg({ name: 'x', kind: 'text', options: options(2) }), 'options beside a kind that has none');
none(arg({ name: 'x', kind: 'choice' }), 'a choice without options');
ok(arg({ name: 'x', kind: 'choice', options: options(12) }), '12 options');
none(arg({ name: 'x', kind: 'choice', options: options(13) }), '13 options');
none(arg({ name: 'x', kind: 'choice', options: options(1) }), '1 option');
none(arg({ name: 'x', kind: 'choice', options: [{ id: 'a', label: 'A' }, { id: 'a', label: 'B' }] }), 'an option twice');
none(arg({ name: 'x', kind: 'choice', options: [{ id: 'A', label: 'A' }, { id: 'b', label: 'B' }] }), 'an id in capitals');
none(arg({ name: 'x', kind: 'choice', options: [{ id: 'a', label: rep('l', 41) }, { id: 'b', label: 'B' }] }), 'a label of 41');
none(arg({ name: 'x', kind: 'choice', options: [{ id: 'a', label: 'A', x: 1 }, { id: 'b', label: 'B' }] }), 'an unknown key in an option');
// Deep, wide and odd: nothing throws.
none(`{"v":1,"list":[${rep('[', 100_000)}`, 'nested without end');
none(JSON.stringify({ v: 1, list: [{ name: 'a', desc: 'D', args: [{ name: 'x', kind: 'choice', options: { length: 2 } }] }] }), 'a list that is no list');
none('{"v":1,"list":[{"name":"a","desc":"D","__proto__":{"x":1}}]}', 'a key named like the prototype is a key not written down');

// --- runs -----------------------------------------------------------------------------
const bot = rep('a', 64);
const who = rep('b', 64);
const run = (cmd, rest = {}) => readRun(JSON.stringify({ ...rest, cmd }));
const fine = run({ bot, name: 'deploy', args: { target: 'live', who, times: 2.5, note: 'now' } });
assert.deepEqual(fine, { bot, name: 'deploy', args: [['target', 'live'], ['who', who], ['times', 2.5], ['note', 'now']] });
assert.ok(fits(fine, read[0]));
for (const meta of [undefined, null, 5, '', '{}', '[]', 'null', 'not json', JSON.stringify({ cmd: 'deploy' }), JSON.stringify({ cmd: null })])
  assert.equal(readRun(meta), null, `no run in ${String(meta)}`);
assert.equal(run({ bot, name: 'deploy', args: {} }, { at: [who] }), null, 'a command is cmd alone');
assert.equal(run({ bot, name: 'deploy', args: {} }, { ui: {} }), null, 'and carries no panel');
assert.equal(run({ bot: 'B', name: 'deploy', args: {} }), null, 'a bot that is no key');
assert.equal(run({ bot, name: 'Deploy', args: {} }), null, 'a name that is none');
assert.equal(run({ bot, name: 'deploy' }), null, 'no args');
assert.equal(run({ bot, name: 'deploy', args: [] }), null, 'args a list');
assert.equal(run({ bot, name: 'deploy', args: {}, x: 1 }), null, 'an unknown key');
assert.equal(run({ bot, name: 'deploy', args: { a: 1, b: 2, c: 3, d: 4, e: 5 } }), null, 'five arguments');
for (const value of [null, true, [], {}, '', ' ', 'a\nb', 'a‮b', rep('x', 201), 1e300, -1e16])
  assert.equal(run({ bot, name: 'deploy', args: { x: value } }), null, `value ${JSON.stringify(value)?.slice(0, 20)}`);
assert.equal(readRun(rep('{', 100_000)), null, 'nested without end');
assert.equal(readRun(JSON.stringify({ cmd: { bot, name: 'a', args: {} } }) + rep(' ', COMMAND_LIMITS.meta)), null, 'too large to look at');

// What fits and what does not.
const r = (args) => ({ bot, name: 'deploy', args: Object.entries(args) });
assert.ok(fits(r({ target: 'staging' }), read[0]), 'only what is needed');
assert.ok(!fits(r({}), read[0]), 'a needed one missing');
assert.ok(!fits(r({ target: 'moon' }), read[0]), 'an option that is none');
assert.ok(!fits(r({ target: 1 }), read[0]), 'a number for a choice');
assert.ok(!fits(r({ target: 'live', times: '2' }), read[0]), 'a text for a number');
assert.ok(!fits(r({ target: 'live', who: 'Mia' }), read[0]), 'a name for a member');
assert.ok(!fits(r({ target: 'live', extra: 'x' }), read[0]), 'an argument not declared');
assert.ok(!fits({ ...r({ target: 'live' }), name: 'where' }, read[0]), 'another command');
assert.ok(fits({ bot, name: 'where', args: [['place', '0123abcd']] }, read[1]), 'a channel');
assert.ok(!fits({ bot, name: 'where', args: [['place', 'general']] }, read[1]), 'a channel by its name');

// --- what is sent and what is said ----------------------------------------------------------------
assert.equal(runMeta(fine), JSON.stringify({ cmd: { bot, name: 'deploy', args: { target: 'live', who, times: 2.5, note: 'now' } } }));
assert.deepEqual(readRun(runMeta(fine)), fine, 'what is sent reads back the same');
assert.equal(commandsPayload('s', 5, '{"v":1,"list":[]}'), 'schatter-commands-v1\ns\n5\n{"v":1,"list":[]}');
const names = { member: (id) => (id === who ? 'Mia' : undefined), channel: (id) => (id === '0123abcd' ? 'ops' : undefined) };
assert.deepEqual(runWords(fine, { ...names, list: read }), ['deploy', 'Live', 'Mia', '2.5', 'now'], 'labels and names where known');
assert.deepEqual(runWords(fine, names), ['deploy', 'live', 'Mia', '2.5', 'now'], 'ids where the list is not known');
assert.equal(readableLine({ bot, name: 'where', args: [['place', '0123abcd']] }, names), '/where #ops');
// Markup stays text: nothing here is ever read as such.
const marked = run({ bot, name: 'deploy', args: { note: '<b>**x**</b>' } });
assert.deepEqual(runWords(marked, names), ['deploy', '<b>**x**</b>']);

console.log('command: ok');
