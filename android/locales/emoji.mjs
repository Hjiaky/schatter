// Generates app/src/main/assets/emoji/de.json: what the emoji of the web client's list
// (client/src/data/emoji.json, whose names are English) are called in German, for the search and
// for screen readers. From Unicode's CLDR:
//
//   npm pack cldr-annotations-full cldr-annotations-derived-full   # and unpack each
//   node locales/emoji.mjs path/to/annotations/de/annotations.json path/to/annotationsDerived/de/annotations.json
//
// An entry is the name, then `|` and the other words it is found by.
import { readFileSync, writeFileSync } from 'node:fs';

const read = (path) => JSON.parse(readFileSync(path, 'utf8'));
const known = {
  ...read(process.argv[3]).annotationsDerived.annotations,
  ...read(process.argv[2]).annotations.annotations,
};
const out = {};
for (const group of read(new URL('../../client/src/data/emoji.json', import.meta.url))) {
  for (const [emoji] of group.items) {
    // CLDR leaves the sign out that asks for the picture rather than the letter.
    const found = known[emoji] ?? known[emoji.replaceAll('\ufe0f', '')];
    const name = found?.tts?.[0];
    if (!name) {
      console.error(`${emoji}: no name`);
      continue;
    }
    const low = name.toLowerCase();
    const more = (found.default ?? []).filter((w) => !low.includes(w.toLowerCase()));
    out[emoji] = more.length ? `${name}|${more.join(' ')}` : name;
  }
}
writeFileSync(new URL('../app/src/main/assets/emoji/de.json', import.meta.url), JSON.stringify(out, null, 0).replaceAll('","', '",\n"') + '\n');
console.log(`${Object.keys(out).length} names`);
