// The backgrounds of cards and of items out of cases, here and in the web
// client: the same from the seed on. Both programs are asked for the same
// looks, and what they answer is set side by side.
//
//   node skins.mjs            before the pixels: 24,000 looks (keys, and
//                             items of every tier at every kind of seed and
//                             heat). The finish, the pattern, the angle,
//                             the colours and the stars to the last bit,
//                             the SVG to the letter, liquid metal point by
//                             point. Fails on any difference.
//   node skins.mjs --write    the same, then writes the web client's
//                             answers for tests/skins/web.txt and
//                             metal.txt, which `cargo test` holds
//                             crates/skin to. After a change to skin.ts or
//                             look.ts.
//   node skins.mjs --pixels   the pictures: Chromium's, of the web client's
//                             own SkinBand styles, against this program's,
//                             40 of every finish at every size and density
//                             it draws. Prints how far apart they are, of
//                             255: on average, at most, and how many points
//                             by more than 2, 8 and 24. SHEETS=dir also
//                             writes a sheet per finish (the six farthest
//                             apart, a middling one and the nearest: web,
//                             native, eight times the difference);
//                             EACH, ONLY=ash,camo, SHOWN=card@2 and
//                             POINTER=30,50 (the foil and the gloss under a
//                             pointer there) narrow it. GPU=1 (under
//                             `xvfb-run -a`): Chromium as it draws on a
//                             graphics card. See skins-pixels.mjs.
//   node skins.mjs --pictures writes tests/skins/*.png, one of every finish
//                             as Chromium draws it, which `cargo test` holds
//                             crates/skin to (GPU=1, as above).
//
// Needs `cargo`, and for pictures the Playwright of e2e/. SKINS_CRATE is the
// crate whose `cargo test` answers (crates/skin unless said).
import { execFileSync } from 'node:child_process';
import { createReadStream, mkdtempSync, readFileSync, rmSync, writeFileSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { dirname, join, resolve } from 'node:path';
import { createInterface } from 'node:readline';
import { fileURLToPath } from 'node:url';
import { deflateSync } from 'node:zlib';

const here = dirname(fileURLToPath(import.meta.url));
const root = resolve(here, '..');
const crate = resolve(process.env.SKINS_CRATE ?? join(here, 'crates/skin'));
const args = process.argv.slice(2);

// Where skin.ts would draw liquid metal on a canvas, its points are kept.
let points = null;
globalThis.document = {
  createElement: () => {
    const canvas = {
      getContext: () => ({
        createImageData: (w, h) => ({ width: w, height: h, data: new Uint8ClampedArray(w * h * 4) }),
        putImageData: (image) => (points = image),
      }),
      toDataURL: () => `data:image/png;base64,${png(points.width, points.height, points.data).toString('base64')}`,
    };
    return canvas;
  },
};
const skin = await import(join(root, 'client/src/lib/skin.ts'));
const { cardLook, lookOf } = await import(join(root, 'client/src/lib/look.ts'));

// ------------------------------------------------------------- helpers

const crcs = Array.from({ length: 256 }, (_, n) => {
  for (let k = 0; k < 8; k++) n = n & 1 ? 0xedb88320 ^ (n >>> 1) : n >>> 1;
  return n >>> 0;
});
function png(w, h, rgba) {
  const chunk = (type, data) => {
    const body = Buffer.concat([Buffer.from(type), data]);
    let c = ~0;
    for (const b of body) c = crcs[(c ^ b) & 255] ^ (c >>> 8);
    const out = Buffer.alloc(body.length + 8);
    out.writeUInt32BE(data.length, 0);
    body.copy(out, 4);
    out.writeUInt32BE(~c >>> 0, body.length + 4);
    return out;
  };
  const head = Buffer.from([0, 0, 0, 0, 0, 0, 0, 0, 8, 6, 0, 0, 0]);
  head.writeUInt32BE(w, 0);
  head.writeUInt32BE(h, 4);
  const rows = Buffer.alloc((w * 4 + 1) * h);
  for (let y = 0; y < h; y++) rows.set(rgba.subarray(y * w * 4, (y + 1) * w * 4), y * (w * 4 + 1) + 1);
  return Buffer.concat([Buffer.from('\x89PNG\r\n\x1a\n', 'latin1'), chunk('IHDR', head), chunk('IDAT', deflateSync(rows, { level: 1 })), chunk('IEND', Buffer.alloc(0))]);
}

/** Numbers that are the same at every run (splitmix32), and none of skin.ts's own dice. */
function rolls(a) {
  return () => {
    a = (a + 0x9e3779b9) | 0;
    let t = a ^ (a >>> 16);
    t = Math.imul(t, 0x21f0aaad);
    t ^= t >>> 15;
    t = Math.imul(t, 0x735a2d97);
    return ((t ^ (t >>> 15)) >>> 0) / 4294967296;
  };
}

const SEEDS = [0, 1, 2 ** 31 - 1, 2 ** 31, 2 ** 32 - 1];
const HEATS = [0, 1, 499, 500, 501, 999, 1000];
/** `n` looks, as lines both sides read: the edges first, then a key in six and items of each tier in turn. */
function looks(n) {
  const next = rolls(20240607);
  const out = [];
  for (let tier = 0; tier < 5; tier++) for (const seed of SEEDS) for (const heat of HEATS) out.push(`item ${tier} ${seed} ${heat}`);
  while (out.length < n) {
    const turn = out.length % 6;
    if (turn === 5) out.push(`key ${Array.from({ length: 64 }, () => Math.floor(next() * 16).toString(16)).join('')}`);
    else {
      const seed = Math.floor(next() * 2 ** 32);
      out.push(`item ${turn} ${seed} ${next() < 0.1 ? HEATS[Math.floor(next() * HEATS.length)] : Math.floor(next() * 1001)}`);
    }
  }
  return out;
}

/** What the web client shows for a line, by the same way there: what a server says, through look.ts. */
function lookOfLine(line) {
  const [kind, a, seed, heat] = line.split(' ');
  if (kind === 'key') return cardLook(a, undefined);
  return cardLook('nobody', { tier: Number(a), seed: Number(seed), heat: Number(heat) });
}

const eight = new DataView(new ArrayBuffer(8));
function bits(v) {
  eight.setFloat64(0, v);
  return eight.getBigUint64(0).toString(16).padStart(16, '0');
}
const svgOf = (look, still) => decodeURIComponent(skin.skinPicture(look.seed, look.tier, look.heat, still).slice('data:image/svg+xml,'.length));

/** Everything of a picture before its first pixel, as `all_of` in crates/skin writes it. */
function allOf(look) {
  const s = skin.skinOf(look.seed, look.tier, look.heat);
  let out = `${skin.TIERS.indexOf(look.tier)} ${look.seed} ${bits(s.heat)} ${s.finish} ${s.seed} ${s.angle}`;
  for (const v of s.colours.flat()) out += ` ${bits(v)}`;
  for (const star of skin.stars(look.seed)) out += ` ${star.x},${star.y},${star.sign},${star.delay}`;
  return `${out} ${s.finish === 'liquid metal' ? '' : svgOf(look, false)}`;
}

/** The points of liquid metal, 600 by 192 or 150 by 48. */
function metalOf(look, small) {
  points = null;
  svgOf(look, small);
  if (!points) {
    // skin.ts keeps what it cast.
    throw new Error('a picture of metal was asked for twice');
  }
  return points;
}

function sum(units) {
  let h = 2166136261;
  for (let i = 0; i < units.length; i++) h = Math.imul(h ^ (typeof units === 'string' ? units.charCodeAt(i) : units[i]), 16777619);
  return (h >>> 0).toString(16).padStart(8, '0');
}

const scratch = mkdtempSync(join(tmpdir(), 'skins-'));
process.on('exit', () => rmSync(scratch, { recursive: true, force: true }));
/** Asks crates/skin: the lines in, the files it wrote out. */
function ask(lines) {
  const asked = join(scratch, 'asked.txt');
  writeFileSync(asked, lines.join('\n'));
  execFileSync('cargo', ['test', '--quiet', '--', '--ignored', '--exact', 'tests::answers_for_skins_mjs'], {
    cwd: crate,
    env: { ...process.env, SKINS_IN: asked, SKINS_OUT: scratch },
    stdio: ['ignore', 'ignore', 'inherit'],
  });
  return (name) => join(scratch, name);
}

// ----------------------------------------------------- before the pixels

async function before(write) {
  const all = looks(24000);
  // Of each finish the web client gives, how many; and metal apart, which is points.
  const finishes = {};
  const metal = [];
  const seen = new Set();
  for (const line of all) {
    const look = lookOfLine(line);
    const s = skin.skinOf(look.seed, look.tier, look.heat);
    finishes[s.finish] = (finishes[s.finish] ?? 0) + 1;
    const key = `${s.seed}:${s.heat}`;
    if (s.finish === 'liquid metal' && metal.length < 60 && !seen.has(key)) {
      seen.add(key);
      metal.push(line);
    }
  }
  const at = ask([...all, ...metal.flatMap((l) => [`metal 0 ${l}`, `metal 1 ${l}`])]);

  let i = 0;
  let apart = 0;
  for await (const theirs of createInterface({ input: createReadStream(at('all.txt')), crlfDelay: Infinity })) {
    const ours = allOf(lookOfLine(all[i]));
    if (ours !== theirs && (apart += 1) <= 5) {
      let k = 0;
      while (ours[k] === theirs[k]) k++;
      console.log(`${all[i]} from letter ${k}:\n  web    …${ours.slice(Math.max(0, k - 40), k + 40)}\n  native …${theirs.slice(Math.max(0, k - 40), k + 40)}`);
    }
    i += 1;
  }
  if (i !== all.length) throw new Error(`${i} answers to ${all.length} looks`);
  console.log(`${all.length} looks, ${apart} differ`);
  console.log(Object.entries(finishes).map(([f, n]) => `${f} ${n}`).join(', '));

  const native = readFileSync(at('metal.bin'));
  let from = 0;
  let most = 0;
  let off = 0;
  const metalSums = [];
  for (const line of metal) {
    const sums = [];
    for (const small of [false, true]) {
      const { data } = metalOf(lookOfLine(line), small);
      for (let k = 0; k < data.length; k++) {
        const d = Math.abs(data[k] - native[from + k]);
        if (d) off += 1;
        if (d > most) most = d;
      }
      from += data.length;
      sums.push(sum(data));
    }
    metalSums.push(`${line} ${sums.join(' ')}`);
  }
  if (from !== native.length) throw new Error('metal of another size');
  console.log(`liquid metal: ${metal.length} looks, large and small, ${from / 4} points: ${off} values differ, by ${most} at most`);
  if (apart || off) {
    process.exitCode = 1;
    if (!write) return;
  }
  if (write) {
    const note = '# What the web client works out (client/src/lib/skin.ts, look.ts), written by `node native/skins.mjs --write`:\n';
    const some = all.slice(0, 3600);
    writeFileSync(join(here, 'tests/skins/web.txt'), `${note}# a look, and the sum (FNV-1a) of everything before its first pixel. src/skin.rs is held to it.\n${some.map((l) => `${l} ${sum(allOf(lookOfLine(l)))}`).join('\n')}\n`);
    writeFileSync(join(here, 'tests/skins/metal.txt'), `${note}# a look of liquid metal, and the sums (FNV-1a) of its points, 600 by 192 and 150 by 48.\n${metalSums.slice(0, 16).join('\n')}\n`);
    console.log('wrote tests/skins/web.txt and tests/skins/metal.txt');
  }
}

// ------------------------------------------------------------- the pixels

const all = { ask, lookOfLine, png, rolls, skin, root };
if (args.includes('--pixels')) await (await import('./skins-pixels.mjs')).default(all);
else if (args.includes('--pictures')) await (await import('./skins-pixels.mjs')).pictures(all, join(here, 'tests/skins'));
else await before(args.includes('--write'));
