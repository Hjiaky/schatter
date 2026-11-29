// Self-check for src/lib/changelog.ts: `node scripts/changelog.check.mjs`.
import assert from 'node:assert/strict';
import { readFileSync } from 'node:fs';
import { parseChangelog, releaseIndex } from '../src/lib/changelog.ts';

const notes = [
  '# Patch notes',
  '',
  'A preface that is left out.',
  '',
  '## Unreleased',
  '',
  '- Something new.',
  '',
  '## 0.2.0 (2026-12-01)',
  '',
  'A paragraph',
  'over two lines.',
  '',
  '**Voice**',
  '- One item that goes',
  '  on below.',
  '- `code` and **bold** stay as written.',
  '',
  '### Server',
  '* Another kind of bullet.',
  'A plain line after an item is a paragraph.',
  '**Empty**',
  '',
  '## v0.1.0',
  '- First.',
].join('\r\n');

assert.deepEqual(parseChangelog(notes), [
  { version: 'Unreleased', date: null, unreleased: true, groups: [{ title: null, notes: [], items: ['Something new.'] }] },
  {
    version: '0.2.0',
    date: '2026-12-01',
    unreleased: false,
    groups: [
      { title: null, notes: ['A paragraph over two lines.'], items: [] },
      { title: 'Voice', notes: [], items: ['One item that goes on below.', '`code` and **bold** stay as written.'] },
      { title: 'Server', notes: ['A plain line after an item is a paragraph.'], items: ['Another kind of bullet.'] },
    ],
  },
  { version: '0.1.0', date: null, unreleased: false, groups: [{ title: null, notes: [], items: ['First.'] }] },
]);

// Nothing before a version, nothing at all, and text that is not the form: no versions, no throw.
assert.deepEqual(parseChangelog(''), []);
assert.deepEqual(parseChangelog('- an item\n**a group**\ntext'), []);
assert.deepEqual(parseChangelog('##\n### 1.0\n#### x'), []);
// A version with nothing under it is still a version.
assert.deepEqual(parseChangelog('## 1.0'), [{ version: '1.0', date: null, unreleased: false, groups: [] }]);
// Markup is text: nothing is taken out or turned into anything.
assert.deepEqual(parseChangelog('## 1.0\n- <img src=x onerror=alert(1)>')[0].groups[0].items, ['<img src=x onerror=alert(1)>']);
// There is an end to it.
assert.equal(parseChangelog('## 1\n'.repeat(1000)).length, 200);

const releases = parseChangelog(notes);
assert.equal(releaseIndex(releases, '0.2.0'), 1);
assert.equal(releaseIndex(releases, 'v0.1.0'), 2);
assert.equal(releaseIndex(releases, 'Unreleased'), -1);
assert.equal(releaseIndex(releases, '9.9.9'), -1);
assert.equal(releaseIndex(releases, undefined), -1);
assert.equal(releaseIndex(releases, ''), -1);

// The real file reads into versions, newest first, each with something in it.
const real = parseChangelog(readFileSync(new URL('../../CHANGELOG.md', import.meta.url), 'utf8'));
assert.ok(real.length > 0);
for (const r of real) {
  assert.ok(r.unreleased || /^\d+\.\d+\.\d+/.test(r.version), r.version);
  assert.ok(r.unreleased || r.groups.length > 0, `${r.version} is empty`);
}
const numbered = real.filter((r) => !r.unreleased).map((r) => r.version.split(/[.-]/).slice(0, 3).map(Number));
for (let i = 1; i < numbered.length; i++) {
  const [a, b] = [numbered[i - 1], numbered[i]];
  assert.ok((a[0] - b[0] || a[1] - b[1] || a[2] - b[2]) > 0, `${a} before ${b}`);
}
