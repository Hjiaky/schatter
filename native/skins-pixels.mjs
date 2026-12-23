// The second half of skins.mjs (`--pixels`): pictures as Chromium draws
// them with the web client's own styles, against src/skin.rs's.
import { mkdirSync, readFileSync, writeFileSync } from 'node:fs';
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
 * How the program shows a picture: the box it lies in (in the web client's pixels), the pixels
 * src/skin.rs makes for it, whether it is one among many, and the screen's density.
 */
export const SHOWN = [
  { name: 'card', box: [300, 96], made: [600, 192], density: 2, still: false },
  { name: 'card', box: [300, 96], made: [600, 192], density: 1, still: false },
  { name: 'shelf tile', box: [141, 45], made: [282, 90], density: 2, still: true },
  { name: 'shelf tile', box: [141, 45], made: [282, 90], density: 1, still: true },
  { name: 'strip tile', box: [150, 52], made: [300, 104], density: 2, still: true },
  { name: 'strip tile', box: [150, 52], made: [300, 104], density: 1, still: true },
];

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
  for (const s of shown) for (const f of finishes) for (const line of picked[f]) asked.push(`paint ${s.made.join(' ')} 1 ${line}`);
  const native = readFileSync(ask(asked)('paint.bin'));

  const style = /<style>([\s\S]*)<\/style>/.exec(readFileSync(join(root, 'client/src/components/SkinBand.svelte'), 'utf8'))[1];
  // What SkinBand.svelte puts there for a picture at rest, but for its letters (the stars).
  const band = (line, s) => {
    const look = lookOfLine(line);
    const rank = skin.TIERS.indexOf(look.tier);
    const metal = skin.skinOf(look.seed, look.tier, look.heat).finish === 'liquid metal';
    const layer = (kind, image) => `<span class="layer ${kind}" style='background-image:${image}'></span>`;
    const over = bare ? '' : (rank === 2 ? layer('firelight', skin.FIRELIGHT) : '') + (rank >= 3 && !metal ? layer('foil', skin.FOIL) : '');
    const picture = `url(${JSON.stringify(skin.skinPicture(look.seed, look.tier, look.heat, s.still))})`.replaceAll("'", '&#39;');
    return `<div class="box"><div class="skin" data-tier="${look.tier}" style='background-image:${picture}'>${over}</div></div>`;
  };

  const sheets = process.env.SHEETS;
  if (sheets) mkdirSync(sheets, { recursive: true });
  const browser = await chromium.launch();
  let from = 0;
  const rows = [];
  for (const s of shown) {
    const [w, h] = s.box;
    const page = await browser.newPage({ viewport: { width: w, height: h * 10 }, deviceScaleFactor: s.density });
    for (const f of finishes) {
      const n = { sum: 0, values: 0, most: 0, over: [0, 0, 0], points: 0 };
      const one = [];
      for (let i = 0; i < each; i += 10) {
        const lines = picked[f].slice(i, i + 10);
        await page.setContent(`<style>body{margin:0;background:#808080}.box{width:${w}px;height:${h}px}${style}</style>${lines.map((l) => band(l, s)).join('')}`);
        await page.evaluate(() => Promise.all([...document.querySelectorAll('.skin')].map((e) => { const p = new Image(); p.src = /url\("(.*?)"\)/.exec(e.style.backgroundImage)[1]; return p.decode(); })));
        const theirs = unpng(await page.screenshot());
        lines.forEach((line, k) => {
          const [mw, mh] = s.made;
          const [pw, ph] = [w * s.density, h * s.density];
          const made = native.subarray(from, (from += mw * mh * 4));
          // At a density where the picture is made larger, the window's own way: between the points nearest.
          const step = mw / pw;
          const ours = (x, y, c) => {
            if (step === 1) return made[(y * mw + x) * 4 + c];
            let v = 0;
            for (let a = 0; a < step; a++) for (let b = 0; b < step; b++) v += made[((y * step + a) * mw + x * step + b) * 4 + c];
            return Math.round(v / step / step);
          };
          let sum = 0;
          const [a, b, d] = [0, 0, 0].map(() => new Uint8Array(pw * ph * 4).fill(255));
          for (let y = 0; y < ph; y++) {
            for (let x = 0; x < pw; x++) {
              let far = 0;
              for (let c = 0; c < 3; c++) {
                const [t, o] = [theirs.at(x, y + k * ph, c), ours(x, y, c)];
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
  const pct = (v) => `${(v * 100).toFixed(2)} %`.padStart(9);
  console.log('shown         finish         mean  most    > 2        > 8        > 24');
  for (const r of rows) console.log(`${r.shown.padEnd(13)} ${r.finish.padEnd(13)} ${r.mean.toFixed(3).padStart(6)} ${String(r.most).padStart(5)} ${r.over.map(pct).join('  ')}  ${r.worst ?? ''}`);
  return rows;
}
