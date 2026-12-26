// What client/public/theme.js makes of accents of one's own, for AccentTest.kt, which holds the
// port in Theme.kt to it. After a change to theme.js or to a theme: node android/app/src/test/accent.mjs
import { createHash } from 'node:crypto';
import { readFileSync, writeFileSync } from 'node:fs';
import { fileURLToPath } from 'node:url';
import vm from 'node:vm';

const at = (path) => fileURLToPath(new URL(path, import.meta.url));
const source = readFileSync(at('../../../../client/public/theme.js'), 'utf8');
const nothing = () => {};
const window = {
  matchMedia: () => ({ matches: true, addEventListener: nothing }),
  localStorage: { getItem: () => null },
  dispatchEvent: nothing,
};
const document = { documentElement: { setAttribute: nothing, style: { setProperty: nothing, removeProperty: nothing } } };
vm.runInNewContext(source, { window, document, Event: class {} });
const { accent, themes } = window.schatterTheme;

// Every theme, around the circle and over the whole range of strength; and what is no colour at all.
const rows = [];
for (const theme of Object.keys(themes)) {
  for (let hue = 0; hue < 360; hue += 15) for (const chroma of [0, 0.05, 0.12, 0.2, 0.3]) rows.push([theme, hue, chroma]);
  for (const [hue, chroma] of [[27, 0.2], [55, 0.17], [95, 0.17], [140, 0.16], [190, 0.12], [255, 0.16], [300, 0.17], [350, 0.17], [-30, 0.1], [725.5, 0.1], [90, -1], [90, 9]]) {
    rows.push([theme, hue, chroma]);
  }
}
const lines = rows.map(([theme, hue, chroma]) => {
  const { l, c, h } = accent(theme, hue, chroma);
  return [theme, hue, chroma, l, c, h].join(' ');
});
const hash = createHash('sha256').update(source.replace(/\r\n/g, '\n')).digest('hex');
writeFileSync(at('resources/accent.txt'), `${hash}\n${lines.join('\n')}\n`);
