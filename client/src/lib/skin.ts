// PROTOTYPE. The picture behind a person's card, for whoever has not chosen one: a finish, a
// pattern and its colours, all worked out from their identity key. The same key gives the same
// picture on every device and to everyone, and nothing is stored or sent for it.

/** What a key works out to. Shown nowhere yet; a card could say it as a skin says its pattern number. */
export interface Skin {
  finish: (typeof FINISHES)[number];
  /** The pattern: which piece of the noise, or which throw of the dice. */
  seed: number;
  /** Degrees the pattern is turned by. */
  angle: number;
  /** Four colours, dark to bright, as `[r, g, b]` from 0 to 1. */
  colours: [number, number, number][];
}

export const FINISHES = ['marble', 'camo', 'stripes', 'fade', 'blocks'] as const;

/** A row of numbers from 0 to 1 that follows from the key alone (FNV-1a, then mulberry32). */
function dice(id: string): () => number {
  let h = 2166136261;
  for (let i = 0; i < id.length; i++) {
    h ^= id.charCodeAt(i);
    h = Math.imul(h, 16777619);
  }
  let a = h >>> 0;
  return () => {
    a = (a + 0x6d2b79f5) >>> 0;
    let t = a;
    t = Math.imul(t ^ (t >>> 15), t | 1);
    t ^= t + Math.imul(t ^ (t >>> 7), t | 61);
    return ((t ^ (t >>> 14)) >>> 0) / 4294967296;
  };
}

function hsl(h: number, s: number, l: number): [number, number, number] {
  const a = s * Math.min(l, 1 - l);
  const f = (n: number) => {
    const k = (n + h / 30) % 12;
    return l - a * Math.max(-1, Math.min(k - 3, 9 - k, 1));
  };
  return [f(0), f(8), f(4)];
}

export function skinOf(id: string): Skin {
  const next = dice(id);
  const finish = FINISHES[Math.floor(next() * FINISHES.length)];
  const seed = Math.floor(next() * 1000);
  const angle = Math.floor(next() * 360);
  // A ground, a neighbour of it, and a colour from across the circle for what stands out.
  const hue = next() * 360;
  const near = hue + 25 + next() * 35;
  const far = hue + 150 + next() * 60;
  return {
    finish,
    seed,
    angle,
    colours: [hsl(hue, 0.5, 0.13), hsl(near % 360, 0.5, 0.3), hsl(hue, 0.55, 0.46), hsl(far % 360, 0.7, 0.64)],
  };
}

const W = 300;
const H = 96;
const hex = (c: [number, number, number]) => '#' + c.map((v) => Math.round(v * 255).toString(16).padStart(2, '0')).join('');

/** Noise, made grey and pulled apart, then given the colours: smoothly, or in steps. */
function noise(skin: Skin, frequency: string, steps: boolean, order: number[]): string {
  const table = (channel: number) => order.map((i) => skin.colours[i][channel].toFixed(3)).join(' ');
  const kind = steps ? 'discrete' : 'table';
  // Wider than the band, so that turning it leaves no corner bare.
  return (
    `<filter id="f" x="0" y="0" width="100%" height="100%" color-interpolation-filters="sRGB">` +
    `<feTurbulence type="fractalNoise" baseFrequency="${frequency}" numOctaves="2" seed="${skin.seed}"/>` +
    `<feColorMatrix values="2.6 0 0 0 -0.8  2.6 0 0 0 -0.8  2.6 0 0 0 -0.8  0 0 0 0 1"/>` +
    `<feComponentTransfer><feFuncR type="${kind}" tableValues="${table(0)}"/><feFuncG type="${kind}" tableValues="${table(1)}"/>` +
    `<feFuncB type="${kind}" tableValues="${table(2)}"/></feComponentTransfer></filter>` +
    `<rect x="-150" y="-150" width="600" height="400" filter="url(#f)" transform="rotate(${skin.angle} 150 48)"/>`
  );
}

function body(skin: Skin, id: string): string {
  const c = skin.colours.map(hex);
  switch (skin.finish) {
    case 'marble':
      return noise(skin, '0.011 0.018', false, [0, 1, 2, 3, 1, 0]);
    case 'camo':
      return noise(skin, '0.022 0.03', true, [0, 1, 2, 1, 3]);
    case 'stripes':
      return noise(skin, '0.004 0.06', true, [0, 2, 0, 3, 0, 1]);
    case 'fade':
      return (
        `<linearGradient id="g" gradientTransform="rotate(${skin.angle % 60} 0.5 0.5)">` +
        [c[0], c[1], c[2], c[3]].map((stop, i) => `<stop offset="${(i / 3).toFixed(2)}" stop-color="${stop}"/>`).join('') +
        `</linearGradient><rect width="${W}" height="${H}" fill="url(#g)"/>`
      );
    case 'blocks': {
      // Its own dice, so that the squares do not follow the colours' throws.
      const next = dice(`${id}:${skin.seed}`);
      let out = `<rect width="${W}" height="${H}" fill="${c[0]}"/>`;
      for (let y = 0; y < H; y += 12) {
        for (let x = 0; x < W; x += 12) {
          const throwOf = next();
          if (throwOf > 0.45) out += `<rect x="${x}" y="${y}" width="12" height="12" fill="${c[throwOf > 0.93 ? 3 : throwOf > 0.7 ? 2 : 1]}"/>`;
        }
      }
      return out;
    }
  }
}

/** The picture as an address a stylesheet can show: an SVG, drawn by the browser. */
export function skinPicture(id: string): string {
  const svg = `<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 ${W} ${H}" preserveAspectRatio="xMidYMid slice">${body(skinOf(id), id)}</svg>`;
  return `data:image/svg+xml,${encodeURIComponent(svg)}`;
}
