// The second half of skins.mjs (`--pixels`): pictures as Chromium draws
// them with the web client's own styles, against crates/skin's.
//
// Chromium draws in two ways, and they are not the same to the pixel: on a
// graphics card, as nearly everybody's does, and without one, as a headless
// one does. GPU=1 asks for the first (SwiftShader stands in for the card;
// needs a display, `xvfb-run -a` does). Between the two, and between either
// and this program, only the edges of shapes and a step or two of light
// differ. FLOOR=1 (with GPU=1) sets Chromium's two against each other, and
// this program aside: nothing can be nearer to both than they are.
import { mkdirSync, readFileSync, readdirSync, rmSync, writeFileSync } from 'node:fs';
import { createRequire } from 'node:module';
import { join } from 'node:path';
import { inflateSync } from 'node:zlib';

/** A PNG as Chromium writes a screenshot: 8 bits a channel, with or without alpha. */
function unpng(file) {
  let at = 8;
  let w = 0;
  let h = 0;
  let of = 4;
  const parts = [];
  while (at < file.length) {
    const size = file.readUInt32BE(at);
    const type = file.toString('latin1', at + 4, at + 8);
    if (type === 'IHDR') [w, h, of] = [file.readUInt32BE(at + 8), file.readUInt32BE(at + 12), file[at + 17] === 6 ? 4 : 3];
    if (type === 'IDAT') parts.push(file.subarray(at + 8, at + 8 + size));
    at += size + 12;
  }
  const raw = inflateSync(Buffer.concat(parts));
  const line = w * of;
  const out = Buffer.alloc(line * h);
  for (let y = 0; y < h; y++) {
    const kind = raw[y * (line + 1)];
    for (let x = 0; x < line; x++) {
      const a = x >= of ? out[y * line + x - of] : 0;
      const b = y ? out[(y - 1) * line + x] : 0;
      const c = x >= of && y ? out[(y - 1) * line + x - of] : 0;
      let add = 0;
      if (kind === 1) add = a;
      else if (kind === 2) add = b;
      else if (kind === 3) add = (a + b) >> 1;
      else if (kind === 4) {
        const [pa, pb, pc] = [Math.abs(b - c), Math.abs(a - c), Math.abs(a + b - 2 * c)];
        add = pa <= pb && pa <= pc ? a : pb <= pc ? b : c;
      }
      out[y * line + x] = raw[y * (line + 1) + 1 + x] + add;
    }
  }
  return { w, h, at: (x, y, c) => out[y * line + x * of + c] };
}

/**
 * Where the program shows a picture: the box it lies in, in the web client's pixels, whether it
 * is one among many, and the screen's density (src/ui/cases.rs: `LARGE`, `TILE`, `STRIP`).
 */
export const SHOWN = [
  { name: 'card', box: [300, 96], density: 2, still: false },
  { name: 'card', box: [300, 96], density: 1, still: false },
  { name: 'shelf tile', box: [141, 45], density: 2, still: true },
  { name: 'shelf tile', box: [141, 45], density: 1, still: true },
  { name: 'strip tile', box: [150, 52], density: 2, still: true },
  { name: 'strip tile', box: [150, 52], density: 1, still: true },
];

const CARD = ['--use-gl=angle', '--use-angle=swiftshader', '--ignore-gpu-blocklist', '--enable-gpu-rasterization', '--enable-unsafe-swiftshader', '--in-process-gpu'];
/** The Chromium asked for. */
export const launch = (chromium, card = process.env.GPU === '1') =>
  chromium.launch(
    card
      ? { channel: 'chromium', headless: false, args: CARD, ignoreDefaultArgs: ['--disable-gpu', '--disable-software-rasterizer'] }
      : {},
  );

/** What SkinBand.svelte puts there for a picture at rest, but for its letters (the stars). */
export function bandOf(skin, look, { box: [w, h], still }, { bare = false, pointer } = {}) {
  const rank = skin.TIERS.indexOf(look.tier);
  const metal = skin.skinOf(look.seed, look.tier, look.heat).finish === 'liquid metal';
  const layer = (kind, image, more = '') => `<span class="layer ${kind}" style='background-image:${image};${more}'></span>`;
  let over = '';
  if (!bare && rank === 2) over += layer('firelight', skin.FIRELIGHT);
  if (!bare && rank >= 3 && !metal) over += layer('foil', skin.FOIL);
  // The gloss as it is under the pointer, which is said to be somewhere.
  if (pointer && rank >= 1 && !still) over += layer('glare', skin.GLARE, 'opacity:1;transition:none');
  const at = pointer ? `--px:${pointer[0]}%;--py:${pointer[1]}%;` : '';
  const picture = `url(${JSON.stringify(skin.skinPicture(look.seed, look.tier, look.heat, still))})`.replaceAll("'", '&#39;');
  return `<div class="box" style="width:${w}px;height:${h}px"><div class="skin" data-tier="${look.tier}" style='${at}background-image:${picture}'>${over}</div></div>`;
}

/** A point of the program's picture over the page's grey: between two facets of a crystal what is under it shines through. */
const over = (made, at, c) => Math.round((made[at + c] * made[at + 3] + 128 * (255 - made[at + 3])) / 255);

/** A page of bands, one under another, as pixels. */
export async function drawn(page, root, bands) {
  const style = /<style>([\s\S]*)<\/style>/.exec(readFileSync(join(root, 'client/src/components/SkinBand.svelte'), 'utf8'))[1];
  await page.setContent(`<style>body{margin:0;background:#808080}${style}</style>${bands.join('')}`);
  await page.evaluate(() =>
    Promise.all(
      [...document.querySelectorAll('.skin')].map((e) => {
        const p = new Image();
        p.src = /url\("(.*?)"\)/.exec(e.style.backgroundImage)[1];
        return p.decode();
      }),
    ),
  );
  return unpng(await page.screenshot());
}

export default async function pixels({ ask, lookOfLine, png, rolls, skin, root }) {
  const { chromium } = createRequire(join(root, 'e2e/package.json'))('playwright');
  const each = Number(process.env.EACH ?? 40);
  const only = process.env.ONLY?.split(',');
  const bare = process.env.BARE === '1';
  const finishes = Object.values(skin.FINISHES).flat().filter((f) => !only || only.includes(f));
  // `each` items of every finish.
  const next = rolls(77);
  const picked = Object.fromEntries(finishes.map((f) => [f, []]));
  while (finishes.some((f) => picked[f].length < each)) {
    const line = `item ${Math.floor(next() * 5)} ${Math.floor(next() * 2 ** 32)} ${Math.floor(next() * 1001)}`;
    const look = lookOfLine(line);
    const of = picked[skin.skinOf(look.seed, look.tier, look.heat).finish];
    if (of && of.length < each) of.push(line);
  }
  const shown = SHOWN.filter((s) => !process.env.SHOWN || process.env.SHOWN === `${s.name}@${s.density}`);
  const asked = [];
  // Under a pointer (POINTER=x,y, in per cent), the band is a card's, its foil and gloss there.
  const pointer = process.env.POINTER?.split(',').map(Number);
  for (const s of shown) {
    const made = s.box.map((v) => Math.round(v * s.density)).join(' ');
    for (const f of finishes) for (const line of picked[f]) asked.push(pointer ? `sheen ${made} ${pointer.map((v) => v / 100).join(' ')} ${line}` : `paint ${made} 1 ${Number(s.still)} ${line}`);
  }
  const floor = process.env.FLOOR === '1';
  const native = floor ? null : readFileSync(ask(asked)('paint.bin'));

  const sheets = process.env.SHEETS;
  if (sheets) mkdirSync(sheets, { recursive: true });
  const browser = await launch(chromium);
  const other = floor ? await launch(chromium, false) : null;
  let from = 0;
  const rows = [];
  for (const s of shown) {
    const [w, h] = s.box;
    const page = await browser.newPage({ viewport: { width: w, height: h * 10 }, deviceScaleFactor: s.density });
    const second = await other?.newPage({ viewport: { width: w, height: h * 10 }, deviceScaleFactor: s.density });
    for (const f of finishes) {
      const n = { sum: 0, values: 0, most: 0, over: [0, 0, 0], points: 0 };
      const one = [];
      for (let i = 0; i < each; i += 10) {
        const lines = picked[f].slice(i, i + 10);
        const bands = lines.map((l) => bandOf(skin, lookOfLine(l), s, { bare, pointer }));
        const theirs = await drawn(page, root, bands);
        const instead = second && (await drawn(second, root, bands));
        lines.forEach((line, k) => {
          const [pw, ph] = [w * s.density, h * s.density];
          const made = native?.subarray(from, (from += pw * ph * 4));
          let sum = 0;
          const [a, b, d] = [0, 0, 0].map(() => new Uint8Array(pw * ph * 4).fill(255));
          for (let y = 0; y < ph; y++) {
            for (let x = 0; x < pw; x++) {
              let far = 0;
              for (let c = 0; c < 3; c++) {
                const [t, o] = [theirs.at(x, y + k * ph, c), made ? over(made, (y * pw + x) * 4, c) : instead.at(x, y + k * ph, c)];
                const off = Math.abs(t - o);
                sum += off;
                if (off > far) far = off;
                const p = (y * pw + x) * 4 + c;
                [a[p], b[p], d[p]] = [t, o, Math.min(255, off * 8)];
              }
              if (far > n.most) n.most = far;
              [2, 8, 24].forEach((limit, j) => (n.over[j] += far > limit));
            }
          }
          n.sum += sum;
          n.values += pw * ph * 3;
          n.points += pw * ph;
          one.push({ line, mean: sum / (pw * ph * 3), a, b, d });
        });
      }
      rows.push({ shown: `${s.name}@${s.density}`, finish: f, mean: n.sum / n.values, most: n.most, over: n.over.map((v) => v / n.points) });
      if (sheets) {
        // The six farthest apart, then two at the middle.
        one.sort((p, q) => q.mean - p.mean);
        const put = [...one.slice(0, 6), one[Math.floor(one.length / 2)], one[one.length - 1]];
        const [pw, ph] = [w * s.density, h * s.density];
        const gap = 6;
        const sheet = new Uint8Array((pw * 3 + gap * 2) * (ph + gap) * put.length * 4).fill(255);
        const wide = pw * 3 + gap * 2;
        put.forEach((o, r) => [o.a, o.b, o.d].forEach((data, col) => {
          for (let y = 0; y < ph; y++) sheet.set(data.subarray(y * pw * 4, (y + 1) * pw * 4), ((r * (ph + gap) + y) * wide + col * (pw + gap)) * 4);
        }));
        writeFileSync(join(sheets, `${f.replace(' ', '-')}-${s.name.replace(' ', '-')}@${s.density}.png`), png(wide, (ph + gap) * put.length, sheet));
        rows.at(-1).worst = `${one[0].line} ${one[0].mean.toFixed(2)}`;
      }
    }
    await page.close();
  }
  await browser.close();
  await other?.close();
  const pct = (v) => `${(v * 100).toFixed(2)} %`.padStart(9);
  console.log('shown         finish         mean  most    > 2        > 8        > 24');
  for (const r of rows) console.log(`${r.shown.padEnd(13)} ${r.finish.padEnd(13)} ${r.mean.toFixed(3).padStart(6)} ${String(r.most).padStart(5)} ${r.over.map(pct).join('  ')}  ${r.worst ?? ''}`);
  return rows;
}

/** One picture of each finish as Chromium draws it on a card, 300 by 96, for `cargo test`: `<tier>-<seed>-<heat>.png`. */
export async function pictures({ lookOfLine, png, skin, root }, dir) {
  const { chromium } = createRequire(join(root, 'e2e/package.json'))('playwright');
  const browser = await launch(chromium);
  const page = await browser.newPage({ viewport: { width: 300, height: 96 } });
  const wanted = new Set(Object.values(skin.FINISHES).flat());
  for (const old of readdirSync(dir)) if (old.endsWith('.png')) rmSync(join(dir, old));
  for (let seed = 0; wanted.size; seed = (seed + 0x9e3779b9) % 2 ** 32) {
    for (let tier = 0; tier < 5; tier++) {
      const look = lookOfLine(`item ${tier} ${seed} 700`);
      if (!wanted.delete(skin.skinOf(look.seed, look.tier, look.heat).finish)) continue;
      const theirs = await drawn(page, root, [bandOf(skin, look, { box: [300, 96], still: false })]);
      const rgba = new Uint8Array(300 * 96 * 4).fill(255);
      for (let y = 0; y < 96; y++) for (let x = 0; x < 300; x++) for (let c = 0; c < 3; c++) rgba[(y * 300 + x) * 4 + c] = theirs.at(x, y, c);
      writeFileSync(join(dir, `${tier}-${look.seed}-700.png`), png(300, 96, rgba));
    }
  }
  await browser.close();
}
