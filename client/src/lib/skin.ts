// PROTOTYPE. The picture behind a person's card: a finish, a pattern and its colours, all
// worked out from a seed. For whoever owns none, the seed is their identity key: the same
// picture on every device and to everyone, and nothing stored or sent for it. A picture out of
// a case has a seed of its own, a tier and a heat.

/** How rare a picture is, the commonest first. What a key works out to is always the first. */
export const TIERS = ['ash', 'ember', 'flame', 'aurora', 'starlight'] as const;
export type Tier = (typeof TIERS)[number];
/** Of a hundred pictures out of a case, how many are of each tier. Said in the app wherever a case is opened. */
export const ODDS: Record<Tier, number> = { ash: 60, ember: 25, flame: 10, aurora: 4, starlight: 1 };
/** A tier's own colour. Data, as a group's colour is, and shown as a fill or a glow, never as writing on a surface. */
export const TIER_COLOUR: Record<Tier, string> = {
  ash: '#8d887b',
  ember: '#d9904f',
  flame: '#e4573d',
  aurora: '#6fd3c0',
  starlight: '#f3e2a2',
};

/** A picture someone owns: which tier, which pattern, and how hot it burns. Two of a finish are never quite alike. */
export interface Item {
  tier: Tier;
  /** What the finish, the pattern and the colours follow from. */
  seed: string;
  /** From 0, dull, to 1, glowing: how strong the colours are. */
  heat: number;
}

/** A picture out of a case, by the odds. `next` gives numbers from 0 to 1; the server's dice, once there is one. */
export function roll(next: () => number, tier?: Tier): Item {
  let at = next() * 100;
  const rolled = tier ?? TIERS.find((t) => (at -= ODDS[t]) < 0) ?? 'ash';
  return { tier: rolled, seed: Math.floor(next() * 0xffffffff).toString(16), heat: Math.round(next() * 1000) / 1000 };
}

/** What lies over a picture of a tier, as backgrounds a stylesheet can show. */
export const SHEEN = 'linear-gradient(115deg, transparent 30%, rgb(255 255 255 / 0.34) 46%, rgb(255 255 255 / 0.06) 54%, transparent 64%)';
/** Lit from below, as by a fire. */
export const FIRELIGHT = 'radial-gradient(120% 110% at 50% 125%, rgb(255 170 70 / 0.85), rgb(255 90 40 / 0.35) 38%, transparent 66%)';
export const FOIL =
  'repeating-linear-gradient(115deg, #ff5f6d 0%, #ffc371 10%, #f9f871 20%, #6ff7b4 30%, #5ecbff 40%, #9d7bff 50%, #ff7bd5 60%, #ff5f6d 70%)';
export const GLARE = 'radial-gradient(circle at var(--px, 50%) var(--py, 50%), rgb(255 255 255 / 0.55), transparent 55%)';

/** Where the stars of the rarest tier stand, and which letter each is: from the seed, as everything is. */
export function stars(seed: string, count = 16): { x: number; y: number; sign: string; delay: number }[] {
  const next = dice(`${seed}:stars`);
  return Array.from({ length: count }, () => ({
    x: Math.round(next() * 96 + 2),
    y: Math.round(next() * 80 + 6),
    sign: '*+.\''[Math.floor(next() * 4)],
    delay: Math.round(next() * 2400),
  }));
}

/** What a seed works out to. */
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

export function skinOf(id: string, tier: Tier = 'ash', heat = 0.5): Skin {
  const next = dice(id);
  // The commonest are a little dull; from there the colours follow the heat.
  const s = (tier === 'ash' ? 0.42 : 0.85) + heat * 0.3;
  const l = (tier === 'ash' ? 0.8 : 0.92) + heat * 0.16;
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
    colours: [hsl(hue, 0.5 * s, 0.13), hsl(near % 360, 0.5 * s, 0.3 * l), hsl(hue, Math.min(1, 0.55 * s), 0.46 * l), hsl(far % 360, Math.min(1, 0.7 * s), Math.min(0.8, 0.64 * l))],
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
export function skinPicture(id: string, tier: Tier = 'ash', heat = 0.5): string {
  const svg = `<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 ${W} ${H}" preserveAspectRatio="xMidYMid slice">${body(skinOf(id, tier, heat), id)}</svg>`;
  return `data:image/svg+xml,${encodeURIComponent(svg)}`;
}
