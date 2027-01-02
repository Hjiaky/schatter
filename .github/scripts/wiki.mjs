// Writes docs/wiki as GitHub's wiki wants it: links between the pages in full and without ".md":
// the wiki's front page has no slash at its end, so a browser would look for a short one beside the wiki.
//   node .github/scripts/wiki.mjs DIR    DIR is a checkout of the wiki; what is in it is replaced
// Fails where a page or a picture that is linked to is not there.
import { cpSync, existsSync, readdirSync, readFileSync, rmSync, writeFileSync } from 'node:fs';
import { join } from 'node:path';

const from = join(import.meta.dirname, '../../docs/wiki');
const wiki = 'https://github.com/Hjiaky/schatter/wiki';
const to = process.argv[2];
if (!to) throw new Error('Where to? node .github/scripts/wiki.mjs DIR');

const pages = readdirSync(from).filter((f) => f.endsWith('.md'));
const anchors = (page) =>
  [...readFileSync(join(from, page), 'utf8').matchAll(/^#+ (.+)$/gm)].map((m) => m[1].toLowerCase().replace(/[^\p{L}\p{N} -]/gu, '').replaceAll(' ', '-'));
const made = pages.map((page) => {
  const text = readFileSync(join(from, page), 'utf8').replace(/\]\((?!https?:)([^)#]*)(?:#([^)]*))?\)/g, (_, file, anchor) => {
    if (!existsSync(join(from, file || page))) throw new Error(`${page}: no ${file}`);
    if (anchor && !anchors(file || page).includes(anchor)) throw new Error(`${page}: no #${anchor} in ${file || page}`);
    const link = file.endsWith('.md') ? `${wiki}/${file.slice(0, -3)}` : file;
    return `](${link}${anchor ? `#${anchor}` : ''})`;
  });
  return [page, text];
});

for (const old of readdirSync(to)) if (old !== '.git') rmSync(join(to, old), { recursive: true });
for (const [page, text] of made) writeFileSync(join(to, page), text);
cpSync(join(from, 'images'), join(to, 'images'), { recursive: true });
