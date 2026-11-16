// Generates src/data/emoji.json for the reaction picker from Unicode's
// emoji-test.txt (https://unicode.org/Public/emoji/<version>/emoji-test.txt):
//
//   node scripts/emoji.mjs path/to/emoji-test.txt
//
// Kept: fully-qualified emoji without skin tone variants, by group.
import { readFileSync, writeFileSync } from 'node:fs';

const groups = [];
for (const line of readFileSync(process.argv[2], 'utf8').split('\n')) {
  const group = line.match(/^# group: (.+)$/);
  if (group) groups.push({ name: group[1], items: [] });
  const m = line.match(/^[0-9A-F ]+; fully-qualified\s+# (\S+) E[\d.]+ (.+)$/);
  if (!m || /skin tone/.test(m[2])) continue;
  groups.at(-1).items.push([m[1], m[2]]);
}
const out = groups.filter((g) => g.name !== 'Component' && g.items.length > 0);
writeFileSync(new URL('../src/data/emoji.json', import.meta.url), JSON.stringify(out) + '\n');
console.log(out.map((g) => `${g.name}: ${g.items.length}`).join('\n'));
