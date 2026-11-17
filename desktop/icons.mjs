// Writes the icons: the tray icons (32x32 discs) and the app's own icon (the
// mark, 512x512). Run `node icons.mjs` after changing colours or the mark.
//
// The colours are the interface's (client/src/theme/themes.css, Moss dark) and
// do not follow the theme: the launcher, the tray and the tab always show the
// same thing. The tray keeps the hues of --live and --danger but makes them
// stronger: it is 22 pixels on a panel whose colour nobody knows.
// client/public/favicon.svg and favicon-live.svg are the same mark, by hand.
import { deflateSync, crc32 } from 'node:zlib';
import { mkdirSync, writeFileSync } from 'node:fs';

const SIZE = 32;
const WHITE = [255, 255, 255];
const rgb = (hex) => [1, 3, 5].map((i) => parseInt(hex.slice(i, i + 2), 16));
const INK = rgb('#1b1a17'); // --surface-rail
const MOSS = rgb('#a3b88f'); // the accent
const PAPER = rgb('#e7e2d7'); // --text
const QUIET = rgb('#95928a'); // --text-3, neutral
const LIVE = rgb('#8fbb5f'); // the accent's hue, stronger
const STOP = rgb('#e3674e'); // --danger's hue, stronger; also the dot in favicon-live.svg
const states = { off: QUIET, live: LIVE, muted: STOP, deaf: STOP };

const chunk = (type, data) => {
  const body = Buffer.concat([Buffer.from(type), data]);
  const out = Buffer.alloc(body.length + 8);
  out.writeUInt32BE(data.length, 0);
  body.copy(out, 4);
  out.writeUInt32BE(crc32(body), body.length + 4);
  return out;
};

function png(pixel, size = SIZE) {
  const raw = Buffer.alloc((size * 4 + 1) * size);
  for (let y = 0; y < size; y++) {
    for (let x = 0; x < size; x++) {
      const [r, g, b, a] = pixel(x + 0.5, y + 0.5);
      raw.set([r, g, b, a], y * (size * 4 + 1) + 1 + x * 4);
    }
  }
  const head = Buffer.alloc(13);
  head.writeUInt32BE(size, 0);
  head.writeUInt32BE(size, 4);
  head.set([8, 6], 8); // 8 bit RGBA
  return Buffer.concat([
    Buffer.from([0x89, 0x50, 0x4e, 0x47, 0x0d, 0x0a, 0x1a, 0x0a]),
    chunk('IHDR', head),
    chunk('IDAT', deflateSync(raw)),
    chunk('IEND', Buffer.alloc(0)),
  ]);
}

// Coverage of a disc edge, 1px soft.
const disc = (x, y, cx, cy, r) => Math.max(0, Math.min(1, r - Math.hypot(x - cx, y - cy) + 0.5));

mkdirSync(new URL('./icons/', import.meta.url), { recursive: true });
for (const [name, color] of Object.entries(states)) {
  for (const dot of [false, true]) {
    const img = png((x, y) => {
      let c = color;
      let a = disc(x, y, 16, 16, 14);
      if (name === 'deaf' && a > 0 && Math.abs(y - 16) <= 2 && Math.abs(x - 16) <= 8) c = WHITE;
      const d = dot ? disc(x, y, 25, 7, 6) : 0;
      if (d > 0) {
        c = c.map((v, i) => Math.round(v * (1 - d) + WHITE[i] * d));
        a = Math.max(a, d);
      }
      return [...c, Math.round(a * 255)];
    });
    writeFileSync(new URL(`./icons/${name}${dot ? '-dot' : ''}.png`, import.meta.url), img);
  }
}

// The mark: four people, scattered and still connected. Drawn on the 64-unit
// grid of favicon.svg, eight pixels to the unit.
{
  const U = 8;
  const people = [
    [20, 24, 6, MOSS],
    [44, 20, 4, PAPER],
    [40, 44, 7, MOSS],
    [18, 46, 3.5, PAPER],
  ];
  const clamp = (v) => Math.max(0, Math.min(1, v));
  // Distance to the square with rounded corners that the mark stands on.
  const ground = (x, y) => {
    const qx = Math.abs(x - 32 * U) - 16 * U;
    const qy = Math.abs(y - 32 * U) - 16 * U;
    return Math.hypot(Math.max(qx, 0), Math.max(qy, 0)) + Math.min(Math.max(qx, qy), 0) - 16 * U;
  };
  const toSegment = (x, y, [ax, ay], [bx, by]) => {
    const t = clamp(((x - ax) * (bx - ax) + (y - ay) * (by - ay)) / ((bx - ax) ** 2 + (by - ay) ** 2));
    return Math.hypot(x - ax - t * (bx - ax), y - ay - t * (by - ay));
  };
  const over = (under, colour, a) => under.map((v, i) => v * (1 - a) + colour[i] * a);
  const img = png((x, y) => {
    let c = INK;
    for (const [cx, cy, r, colour] of people) c = over(c, colour, disc(x, y, cx * U, cy * U, r * U));
    // The line that joins them lies over them, faint, as in the SVG.
    let d = Infinity;
    people.forEach(([ax, ay], i) => {
      const [bx, by] = people[(i + 1) % people.length];
      d = Math.min(d, toSegment(x, y, [ax * U, ay * U], [bx * U, by * U]));
    });
    c = over(c, PAPER, 0.35 * clamp(U - d + 0.5));
    return [...c.map(Math.round), Math.round(clamp(0.5 - ground(x, y)) * 255)];
  }, 64 * U);
  writeFileSync(new URL('./icons/app.png', import.meta.url), img);
}
