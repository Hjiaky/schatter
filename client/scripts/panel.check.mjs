// Self-check for the panel of a bot's message (src/lib/panel.ts): `node scripts/panel.check.mjs`.
// docs/design/bots-proposal.md section 12: every limit at its end and one past it, ids, kinds
// and keys, and input that is hostile in size or shape. `readPanel` never throws.
import assert from 'node:assert/strict';
import { PANEL_LIMITS, clockOf, progressAt, progressMoving, readPanel } from '../src/lib/panel.ts';

const meta = (ui, rest = {}) => JSON.stringify({ ...rest, ui });
const panel = (...blocks) => meta({ v: 1, blocks });
const ok = (m, what) => assert.ok(readPanel(m), what);
const none = (m, what) => assert.equal(readPanel(m), null, what);
const rep = (c, n) => c.repeat(n);

const fields = { k: 'fields', rows: [['Build', '4f2a91c']] };
const status = { k: 'status', state: 'busy', text: 'Deploying' };
const buttons = { k: 'buttons', items: [{ id: 'go', label: 'Go' }, { id: 'stop', label: 'Stop', tone: 'danger' }] };
const choice = { k: 'choice', id: 'shift', label: 'Shift', options: [{ id: 'a', label: 'A' }, { id: 'b', label: 'B' }] };

// --- what is read --------------------------------------------------------------
const all = readPanel(panel(fields, status, buttons, choice));
assert.deepEqual(all, { blocks: [fields, status, buttons, choice] });
ok(meta({ v: 1, blocks: [fields] }, { re: 'abc', all: true }), 'other keys of meta are not the panel\'s business');
for (const state of ['idle', 'busy', 'done', 'failed']) assert.equal(readPanel(panel({ ...status, state })).blocks[0].state, state);
none(panel({ ...status, state: 'running' }), 'a state that is not one');
none(panel({ ...status, state: 'Busy' }), 'a state in other case');

// --- no panel where there is none ---------------------------------------------------
for (const m of [undefined, null, '', '{}', '[]', 'null', '1', '"ui"', '{', 'not json', '{"ui":null}', '{"ui":[]}', '{"ui":"x"}', '{"ui":{}}', '{"files":[]}'])
  none(m, `no panel in ${String(m)}`);
for (const m of [5, {}, [], true]) none(m, 'not a string');

// --- ui: version, keys, count of blocks ----------------------------------------------
none(meta({ blocks: [fields] }), 'no version');
for (const v of [0, 2, '1', 1.5, null, [1], true]) none(meta({ v, blocks: [fields] }), `version ${JSON.stringify(v)}`);
none(meta({ v: 1, blocks: [fields], extra: 1 }), 'an unknown key in ui');
none(meta({ v: 1 }), 'no blocks');
none(meta({ v: 1, blocks: [] }), 'no block');
none(meta({ v: 1, blocks: {} }), 'blocks not a list');
ok(panel(...Array(PANEL_LIMITS.blocks).fill(fields)), '6 blocks');
none(panel(...Array(PANEL_LIMITS.blocks + 1).fill(fields)), '7 blocks');
none(panel(...Array(PANEL_LIMITS.blocks + 1).fill({ k: 'later' }), fields), 'unknown kinds count against the end too');

// --- unknown kinds ------------------------------------------------------------------
assert.deepEqual(readPanel(panel({ k: 'later', value: 3 }, fields)), { blocks: [fields] }, 'an unknown kind is left out');
assert.deepEqual(readPanel(panel(fields, { k: 'fields2' }, status)), { blocks: [fields, status] });
none(panel({ k: 'later', value: 3 }), 'nothing left');
none(panel({ k: 'later' }, { k: 'chart' }), 'nothing left, twice');
for (const b of [null, 1, 'fields', [], {}, { k: 1 }, { k: null }, { kind: 'fields' }]) none(panel(fields, b), `a block that is no block: ${JSON.stringify(b)}`);
none(panel(fields, { k: 'fields', rows: [] }), 'a known kind in a wrong form breaks the panel');
none(panel({ k: 'Fields', rows: [['a', 'b']] }, { k: 'later' }), 'kinds are case-sensitive; Fields is unknown, and nothing is left');

// --- fields ---------------------------------------------------------------------------
const rows = (n) => ({ k: 'fields', rows: Array.from({ length: n }, (_, i) => [`l${i}`, `v${i}`]) });
ok(panel(rows(PANEL_LIMITS.rows)), '8 rows');
none(panel(rows(PANEL_LIMITS.rows + 1)), '9 rows');
none(panel(rows(0)), '0 rows');
for (const row of [[], ['a'], ['a', 'b', 'c'], 'ab', { 0: 'a', 1: 'b' }, ['a', 1], [1, 'b'], ['a', null], ['a', ['b']]]) none(panel({ k: 'fields', rows: [row] }), `row ${JSON.stringify(row)}`);
none(panel({ k: 'fields', rows: 'x' }), 'rows not a list');
none(panel({ k: 'fields', rows: [['a', 'b']], more: 1 }), 'an unknown key in fields');

// --- texts: label 40, value and status text 120, in scalar values ----------------------------
const label = (s) => panel({ k: 'fields', rows: [[s, 'v']] });
const value = (s) => panel({ k: 'fields', rows: [['l', s]] });
ok(label(rep('a', 40)), 'label of 40');
none(label(rep('a', 41)), 'label of 41');
ok(value(rep('a', 120)), 'value of 120');
none(value(rep('a', 121)), 'value of 121');
ok(panel({ ...status, text: rep('a', 120) }), 'status text of 120');
none(panel({ ...status, text: rep('a', 121) }), 'status text of 121');
none(label(''), 'empty label');
none(value(''), 'empty value');
// Scalar values, not UTF-16 units: an emoji is one.
ok(label(rep('😀', 40)), '40 emoji, 80 units');
none(label(rep('😀', 41)), '41 emoji');
ok(value(rep('😀', 120)), '120 emoji');
none(value(rep('😀', 121)), '121 emoji');
ok(label('é'.repeat(20)), 'combining marks count as they are, one value each');
none(label('é'.repeat(21)), '42 values');
for (const bad of [' ', '   ', ' ', ' ', '　', ' ']) none(label(bad), `white space alone ${JSON.stringify(bad)}`);
ok(label(' a '), 'white space around is not white space alone');
for (const c of ['\u0000', '\n', '\t', '\r', '\u001b', '\u007f', '\u0085', '\u009f']) {
  none(label(`a${c}b`), `control character ${JSON.stringify(c)}`);
  none(value(`a${c}b`), `control character in a value ${JSON.stringify(c)}`);
  none(panel({ ...status, text: `a${c}` }), `control character in a status ${JSON.stringify(c)}`);
}
ok(label('a​b‮b'), 'format characters are not controls (the drawing isolates direction)');
ok(label('lone \ud800 surrogate'.replace('\ud800', 'x')), 'plain');
// A lone surrogate cannot be in JSON a server could have signed as text, but must not throw.
none(label('\ud800'.repeat(41)), 'lone surrogates, one past');
readPanel(label('\ud800'));
for (const t of [1, null, ['a'], {}, true]) none(panel({ k: 'fields', rows: [[t, 'v']] }), `label ${JSON.stringify(t)}`);
// Markup is only text to the parser: it passes as it was written.
assert.equal(readPanel(label('<b>x</b> [a](http://e.test) **y** @all')).blocks[0].rows[0][0], '<b>x</b> [a](http://e.test) **y** @all');

// --- status ----------------------------------------------------------------------------
none(panel({ k: 'status', state: 'idle' }), 'no text');
none(panel({ k: 'status', text: 'x' }), 'no state');
none(panel({ ...status, tone: 'danger' }), 'an unknown key in status');
none(panel({ ...status, text: '' }), 'empty text');

// --- buttons -----------------------------------------------------------------------------
const items = (n, p = 'b') => ({ k: 'buttons', items: Array.from({ length: n }, (_, i) => ({ id: `${p}${i}`, label: `L${i}` })) });
ok(panel(items(PANEL_LIMITS.items)), '5 buttons');
none(panel(items(PANEL_LIMITS.items + 1)), '6 buttons');
none(panel(items(0)), '0 buttons');
ok(panel(items(5, 'a'), items(5, 'b')), 'two rows of buttons');
none(panel(items(2, 'a'), items(2, 'b'), items(2, 'c')), 'three blocks of buttons');
none(panel(items(2, 'a'), fields, items(2, 'b'), items(2, 'c')), 'three blocks of buttons, apart');
ok(panel(items(1, 'a'), choice, items(1, 'b')), 'buttons and choices count apart');
for (const tone of ['primary', 'Danger', '', null, 1, ['danger']]) none(panel({ k: 'buttons', items: [{ id: 'a', label: 'A', tone }] }), `tone ${JSON.stringify(tone)}`);
assert.equal(readPanel(panel({ k: 'buttons', items: [{ id: 'a', label: 'A', tone: 'danger' }] })).blocks[0].items[0].tone, 'danger');
none(panel({ k: 'buttons', items: [{ id: 'a', label: 'A', style: 'x' }] }), 'an unknown key in an item');
none(panel({ k: 'buttons', items: [{ id: 'a' }] }), 'no label');
none(panel({ k: 'buttons', items: [{ label: 'A' }] }), 'no id');
none(panel({ k: 'buttons', items: ['a'] }), 'item not an object');
none(panel({ k: 'buttons', items: [{ id: 'a', label: 'A' }], tone: 'danger' }), 'an unknown key in buttons');
ok(panel({ k: 'buttons', items: [{ id: 'a', label: rep('a', 40) }] }), 'button label of 40');
none(panel({ k: 'buttons', items: [{ id: 'a', label: rep('a', 41) }] }), 'button label of 41');

// --- choice --------------------------------------------------------------------------------
const opts = (n) => ({ k: 'choice', id: 'c', label: 'C', options: Array.from({ length: n }, (_, i) => ({ id: `o${i}`, label: `O${i}` })) });
ok(panel(opts(2)), '2 options');
ok(panel(opts(PANEL_LIMITS.options)), '12 options');
none(panel(opts(1)), '1 option');
none(panel(opts(0)), '0 options');
none(panel(opts(PANEL_LIMITS.options + 1)), '13 options');
ok(panel({ ...opts(2), id: 'a' }, { ...opts(2), id: 'b', options: [{ id: 'x', label: 'X' }, { id: 'y', label: 'Y' }] }), 'two choices');
none(panel({ ...opts(2), id: 'a' }, { ...opts(2), id: 'b', options: [{ id: 'x', label: 'X' }, { id: 'y', label: 'Y' }] }, { ...opts(2), id: 'c', options: [{ id: 'm', label: 'M' }, { id: 'n', label: 'N' }] }), 'three choices');
none(panel({ ...opts(2), options: [{ id: 'a', label: 'A', extra: 1 }, { id: 'b', label: 'B' }] }), 'an unknown key in an option');
none(panel({ ...opts(2), more: 1 }), 'an unknown key in choice');
none(panel({ k: 'choice', label: 'C', options: opts(2).options }), 'no id');
none(panel({ k: 'choice', id: 'c', options: opts(2).options }), 'no label');
none(panel({ k: 'choice', id: 'c', label: 'C' }), 'no options');
none(panel({ ...opts(2), options: [{ id: 'a' }, { id: 'b', label: 'B' }] }), 'option without a label');

// --- ids ---------------------------------------------------------------------------------
const bid = (id) => panel({ k: 'buttons', items: [{ id, label: 'L' }] });
ok(bid('a'), 'one letter');
ok(bid(rep('a', 32)), 'id of 32');
none(bid(rep('a', 33)), 'id of 33');
ok(bid('a-b_c9'), 'all kinds of its characters');
for (const id of ['', 'A', 'a b', 'a.b', 'ä', 'a/b', 'a\n', '\na', ' a', 'a:b', 5, null, ['a'], undefined]) none(bid(id), `id ${JSON.stringify(id)}`);
none(panel({ k: 'buttons', items: [{ id: 'a', label: 'A' }, { id: 'a', label: 'B' }] }), 'the same id twice in a block');
none(panel({ k: 'buttons', items: [{ id: 'a', label: 'A' }] }, { k: 'buttons', items: [{ id: 'a', label: 'A' }] }), 'the same id in two blocks');
none(panel({ k: 'buttons', items: [{ id: 'a', label: 'A' }] }, { k: 'choice', id: 'x', label: 'X', options: [{ id: 'a', label: 'A' }, { id: 'b', label: 'B' }] }), 'a button and an option');
none(panel({ k: 'choice', id: 'a', label: 'X', options: [{ id: 'a', label: 'A' }, { id: 'b', label: 'B' }] }), 'a choice and its own option');
none(panel({ k: 'choice', id: 'x', label: 'X', options: [{ id: 'a', label: 'A' }, { id: 'a', label: 'B' }] }), 'an option twice');
// An id used by a block that is then left out as unknown does not count: unknown blocks are not read.
ok(panel({ k: 'later', id: 'a' }, { k: 'buttons', items: [{ id: 'a', label: 'A' }] }), 'unknown blocks hold no ids');

// --- hostile shape and size -------------------------------------------------------------
none(rep('a', PANEL_LIMITS.meta + 1), 'long, not json');
none(meta({ v: 1, blocks: [fields], pad: rep('a', PANEL_LIMITS.meta) }), 'beyond what is looked at');
none('{"ui":' + rep('[', 100000) + rep(']', 100000) + '}', 'nested far deeper than anything');
none(rep('[', 60000) + rep(']', 60000), 'nested array');
none('{"ui":{"v":1,"blocks":[' + rep('{"k":"x","a":', 4000) + '1' + rep('}', 4000) + ']}}', 'nested inside an unknown block');
// An unknown block may be of any depth that JSON can hold in the bytes read; it is left out, and nothing is left.
none(panel({ k: 'x', a: JSON.parse(rep('[', 200) + rep(']', 200)) }), 'unknown block, nested, nothing left');
assert.deepEqual(readPanel(panel({ k: 'x', a: JSON.parse(rep('[', 200) + rep(']', 200)) }, fields)), { blocks: [fields] }, 'unknown block, nested, the rest drawn');
none('{"ui":{"v":1,"blocks":[' + rep('{"k":"fields","rows":[["a","b"]]},', 100000) + '{"k":"x"}]}}', 'a hundred thousand blocks');
none(meta({ v: 1, blocks: [{ k: 'fields', rows: [[rep('a', 5000000), 'v']] }] }), 'a label of megabytes');
// Keys that name the prototype are keys, nothing more.
none('{"ui":{"v":1,"blocks":[{"k":"fields","rows":[["a","b"]],"__proto__":{"x":1}}]}}', '__proto__ as a key of a block');
none('{"ui":{"v":1,"blocks":[{"k":"fields","rows":[["a","b"]]}],"__proto__":{}}}', '__proto__ as a key of ui');
ok('{"__proto__":{"a":1},"ui":{"v":1,"blocks":[{"k":"status","state":"idle","text":"x"}]}}', '__proto__ at the top does not matter');
none('{"constructor":{"ui":1}}', 'ui not an own key');
assert.equal(Object.prototype.polluted, undefined);
// Duplicate keys in JSON: the last one is what JSON.parse reads; the signed bytes are what they are.
ok('{"ui":{"v":2,"blocks":[]},"ui":{"v":1,"blocks":[{"k":"status","state":"done","text":"x"}]}}', 'the last of a doubled key');
// Whatever else: garbage in, no panel, no throw.
for (const m of ['\u0000', '{"ui":{"v":1,"blocks":[{"k":"status","state":"idle","text":"\\ud800"}]}}', '{"ui":{"v":1e0,"blocks":[{"k":"status","state":"idle","text":"x"}]}}', '{"ui":{"v":1.0,"blocks":[{"k":"status","state":"idle","text":"x"}]}}']) readPanel(m);
assert.ok(readPanel('{"ui":{"v":1.0,"blocks":[{"k":"status","state":"idle","text":"x"}]}}'), 'a one written 1.0 is still the number 1');

// --- progress (section 14.1) ---------------------------------------------------------------
const prog = (p) => panel(status, { k: 'progress', ...p });
const progOf = (m) => readPanel(m)?.blocks.find((b) => b.k === 'progress');
assert.deepEqual(progOf(prog({ at: 30, of: 200 })), { k: 'progress', at: 30, of: 200 });
assert.deepEqual(progOf(prog({ at: 30, of: 200, since: 1765000000000 })), { k: 'progress', at: 30, of: 200, since: 1765000000000 });
ok(prog({ at: 0, of: 1 }), 'the shortest');
ok(prog({ at: PANEL_LIMITS.progress, of: PANEL_LIMITS.progress }), 'a day, at its end');
ok(prog({ at: 0, of: 1, since: 0 }), 'since 0');
ok(prog({ at: 0, of: 1, since: PANEL_LIMITS.time }), 'since the latest time there is');
for (const p of [
  { at: 0, of: 0 },
  { at: 2, of: 1 },
  { at: 0, of: PANEL_LIMITS.progress + 1 },
  { at: -1, of: 1 },
  { at: 0.5, of: 1 },
  { at: 0, of: 1.5 },
  { at: '1', of: 2 },
  { at: 1, of: '2' },
  { at: null, of: 2 },
  { of: 2 },
  { at: 1 },
  { at: 0, of: 2 ** 60 },
  { at: 0, of: Infinity },
  { at: 0, of: 1, since: -1 },
  { at: 0, of: 1, since: PANEL_LIMITS.time + 1 },
  { at: 0, of: 1, since: 1.5 },
  { at: 0, of: 1, since: null },
  { at: 0, of: 1, since: 'now' },
  { at: 0, of: 1, since: 2 ** 63 },
  { at: 0, of: 1, rate: 2 },
])
  none(prog(p), `progress ${JSON.stringify(p)}`);
none('{"ui":{"v":1,"blocks":[{"k":"progress","at":0,"of":1e400}]}}', 'of beyond any number');
none(panel({ k: 'progress', at: 0, of: 1 }, { k: 'progress', at: 0, of: 1 }), 'two progress blocks');
// Counting on by the clock: never back, never past the end, whatever since and now are.
const p = { k: 'progress', at: 7, of: 10, since: 1_000_000 };
assert.equal(progressAt(p, 1_000_000), 7);
assert.equal(progressAt(p, 1_002_999), 9);
assert.equal(progressAt(p, 9_000_000), 10);
assert.equal(progressAt(p, 0), 7, 'a clock behind holds it at at');
assert.equal(progressAt({ ...p, since: PANEL_LIMITS.time }, Date.now()), 7, 'a since far ahead holds it at at');
assert.equal(progressAt({ ...p, since: 0 }, Date.now()), 10, 'a since long ago shows the end');
assert.equal(progressAt(p, NaN), 7);
assert.equal(progressAt(p, Infinity), 7);
assert.equal(progressAt(p, -Infinity), 7);
assert.equal(progressAt({ k: 'progress', at: 4, of: 10 }, 9e15), 4, 'without since it stands');
assert.ok(progressMoving(p, 1_000_000));
assert.ok(!progressMoving(p, 9_000_000), 'at its end it asks for no ticks');
assert.ok(!progressMoving({ k: 'progress', at: 4, of: 10 }, 0));
assert.ok(progressMoving({ ...p, since: 1_050_000 }, 1_000_000), 'a since a little ahead is waited for');
assert.ok(!progressMoving({ ...p, since: PANEL_LIMITS.time }, Date.now()), 'a since far ahead asks for no clock');
assert.equal(clockOf(0, 200), '0:00');
assert.equal(clockOf(75, 200), '1:15');
assert.equal(clockOf(3725, 7200), '1:02:05');
assert.equal(clockOf(5, 3600), '0:00:05');
assert.equal(clockOf(-3, 60), '0:00');

console.log('panel.check: ok');
