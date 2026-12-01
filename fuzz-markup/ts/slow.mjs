// Times markup.ts (parseMarkup, plainText) and copy.ts (blocksText,
// formatCopy) on adversarial shapes at 1000, 4000 and 10 000 characters.
import { parseMarkup, plainText } from '../../client/src/lib/markup.ts';
import { blocksText, formatCopy } from '../../client/src/lib/copy.ts';
import { SHAPES } from './shapes.mjs';

const time = (f) => {
  const t0 = performance.now();
  let reps = 0;
  while (performance.now() - t0 < 200 || reps < 3) { f(); reps++; }
  return (performance.now() - t0) / reps;
};
const fns = {
  parseMarkup: (s) => parseMarkup(s),
  plainText: (s) => plainText(s),
  blocksText: (s) => blocksText(parseMarkup(s), (i) => i),
  formatCopy: (s) => formatCopy([{ name: 'n', time: 't', text: s, whole: true }, { name: 'n', time: 't', text: s, whole: true }]),
};
let flagged = 0;
for (const [fname, f] of Object.entries(fns)) {
  console.log(`\n${fname}`.padEnd(22) + '1000 ch'.padStart(10) + '4000 ch'.padStart(10) + '10000 ch'.padStart(10));
  for (const [name, make] of Object.entries(SHAPES)) {
    const cells = [1000, 4000, 10000].map((n) => time(() => f(make(n))));
    if (cells[2] > 50) flagged++;
    console.log(name.padEnd(21) + cells.map((ms) => `${ms.toFixed(2)}ms`.padStart(10)).join('') + (cells[2] > 50 ? '  > 50 ms' : ''));
  }
}
console.log(`\n${flagged} over 50 ms at 10 000 characters`);
