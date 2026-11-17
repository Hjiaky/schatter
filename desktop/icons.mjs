// Writes the tray icons: 32x32 RGBA discs. Run `node icons.mjs` after changing colors.
import { deflateSync, crc32 } from 'node:zlib';
import { mkdirSync, writeFileSync } from 'node:fs';

const SIZE = 32;
const WHITE = [255, 255, 255];
const states = { off: [0x8a, 0x8a, 0x8a], live: [0x5f, 0xb7, 0x60], muted: [0xd9, 0x53, 0x4f], deaf: [0xd9, 0x53, 0x4f] };

const chunk = (type, data) => {
  const body = Buffer.concat([Buffer.from(type), data]);
  const out = Buffer.alloc(body.length + 8);
  out.writeUInt32BE(data.length, 0);
  body.copy(out, 4);
  out.writeUInt32BE(crc32(body), body.length + 4);
  return out;
};

function png(pixel) {
  const raw = Buffer.alloc((SIZE * 4 + 1) * SIZE);
  for (let y = 0; y < SIZE; y++) {
    for (let x = 0; x < SIZE; x++) {
      const [r, g, b, a] = pixel(x + 0.5, y + 0.5);
      raw.set([r, g, b, a], y * (SIZE * 4 + 1) + 1 + x * 4);
    }
  }
  const head = Buffer.alloc(13);
  head.writeUInt32BE(SIZE, 0);
  head.writeUInt32BE(SIZE, 4);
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
