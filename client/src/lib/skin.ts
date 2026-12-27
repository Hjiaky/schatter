// The picture behind a person's card: a finish, a pattern and its colours, all
// worked out from a seed. For whoever owns none, the seed is their identity key: the same
// picture on every device and to everyone, and nothing stored or sent for it. A picture out of
// a case has a seed of its own, a tier and a heat.

/** How rare a picture is, the commonest first, each known by its colour. What a key works out to is always the first. */
export const TIERS = ['grey', 'green', 'blue', 'purple', 'gold'] as const;
export type Tier = (typeof TIERS)[number];
/** Of a hundred pictures out of a case, how many are of each tier. Said in the app wherever a case is opened. */
export const ODDS: Record<Tier, number> = { grey: 60, green: 25, blue: 10, purple: 4, gold: 1 };
/** A tier's own colour. Data, as a group's colour is, and shown as a fill or a glow, never as writing on a surface. */
export const TIER_COLOUR: Record<Tier, string> = {
  grey: '#8d887b',
  green: '#6dbb74',
  blue: '#5b9be6',
  purple: '#a878e8',
  gold: '#f0c24a',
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
  const rolled = tier ?? TIERS.find((t) => (at -= ODDS[t]) < 0) ?? 'grey';
  return { tier: rolled, seed: Math.floor(next() * 0xffffffff).toString(16), heat: Math.round(next() * 1000) / 1000 };
}

/** What lies over a picture of a tier, as backgrounds a stylesheet can show. */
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
  finish: Finish;
  /** The heat it was made with, 0 to 1: some finishes show it in more than colour. */
  heat: number;
  /** The pattern: which piece of the noise, or which throw of the dice. */
  seed: number;
  /** Degrees the pattern is turned by. */
  angle: number;
  /** Four colours, dark to bright, as `[r, g, b]` from 0 to 1. */
  colours: [number, number, number][];
}

/** The finishes of each tier. None is to be had in two tiers: a rarer picture is another picture, not the same one with more on it. */
export const FINISHES = {
  grey: ['ash', 'blocks', 'smoke'],
  green: ['camo', 'marble', 'scales'],
  blue: ['flames', 'ember', 'haze', 'tempered'],
  purple: ['ribbons', 'nebula', 'crystal'],
  gold: ['eclipse', 'meteors', 'sunrise', 'liquid metal'],
} as const satisfies Record<Tier, readonly string[]>;
export type Finish = (typeof FINISHES)[Tier][number];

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

export function skinOf(id: string, tier: Tier = 'grey', heat = 0.5): Skin {
  const next = dice(id);
  // The commonest are a little dull; from there the colours follow the heat.
  const s = (tier === 'grey' ? 0.42 : 0.85) + heat * 0.3;
  const l = (tier === 'grey' ? 0.8 : 0.92) + heat * 0.16;
  // Which finish: each of the tier's draws a number from the seed and its own name, and the
  // highest has it. So the order of the list means nothing, and a finish added later takes
  // only the items its own number wins; none changes hands between the finishes there were.
  // A finish is therefore never renamed and never taken out (lib/skin.ts is what an item is).
  next();
  let finish: Finish = FINISHES[tier][0];
  let best = -1;
  for (const candidate of FINISHES[tier]) {
    const drawn = dice(`${id}:finish:${candidate}`)();
    if (drawn > best) [best, finish] = [drawn, candidate];
  }
  const seed = Math.floor(next() * 1000);
  const angle = Math.floor(next() * 360);
  // A ground, a neighbour of it, and a colour from across the circle for what stands out.
  const hue = next() * 360;
  const near = hue + 25 + next() * 35;
  const far = hue + 150 + next() * 60;
  return {
    finish,
    heat,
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

const css = (h: number, sat: number, light: number) => hex(hsl(((h % 360) + 360) % 360, sat, light));

/** What bends a picture a little, so that nothing drawn with a ruler looks it. */
const bend = (seed: number, frequency: string, scale: number) =>
  `<filter id="b" x="-10%" y="-10%" width="120%" height="120%"><feTurbulence type="fractalNoise" baseFrequency="${frequency}" numOctaves="2" seed="${seed}"/>` +
  `<feDisplacementMap in="SourceGraphic" scale="${scale}" xChannelSelector="R" yChannelSelector="G"/></filter>`;

/** Small lights on a dark ground: `count` of them, a few larger. */
function lights(next: () => number, count: number): string {
  let out = '';
  for (let i = 0; i < count; i++) {
    const big = next() > 0.9;
    out += `<circle cx="${(next() * W).toFixed(1)}" cy="${(next() * H).toFixed(1)}" r="${big ? 1.3 : 0.4 + next() * 0.5}" fill="#fff" opacity="${(0.35 + next() * 0.65).toFixed(2)}"/>`;
  }
  return out;
}

/** The pictures of metal already worked out: each costs a hundred thousand points, and a face is shown many times. */
const cast = new Map<string, string>();

/**
 * Liquid metal is one sheet, the same for everyone, as tempered steel is: 24 heights of a band
 * wide and 8 high. A pattern number says which piece of it a picture is. Two with the same
 * number have the same piece, and what is rare on the sheet is rare to own.
 */
export const METAL_SHEET = { wide: 24, high: 8 };

/** Where on the sheet the piece of a pattern number lies: its left and its top, in heights of a band. */
export function metalPiece(pattern: number): { x: number; y: number } {
  return { x: ((pattern % 40) / 39) * (METAL_SHEET.wide - W / H), y: (Math.floor(pattern / 40) / 24) * (METAL_SHEET.high - 1) };
}

// The sheet's surface: long swells and short ones, each with its own way, and a slow rise and
// fall of how rough it is, so that the sheet has calm reaches and broken ones.
const swells = (() => {
  const next = dice('liquid metal');
  return Array.from({ length: 8 }, (_, i) => {
    const turn = next() * 6.283;
    const length = (i < 3 ? 1.1 : 0.4) + next() * (i < 3 ? 1.2 : 0.5);
    return { kx: (Math.cos(turn) * 6.283) / (length * 1.8), ky: (Math.sin(turn) * 6.283) / length, shift: next() * 6.283, tall: (i < 3 ? 1 : 0.3) * (0.6 + next() * 0.6) };
  });
})();

function metalHeight(x: number, y: number): number {
  const u = x + 0.3 * Math.sin(y * 3.1 + 0.4) + 0.5 * Math.sin(y * 0.7 + x * 0.23);
  const v = y + 0.26 * Math.sin(x * 2.3 + 1.9) + 0.4 * Math.sin(x * 0.45 + 2.2);
  const rough = 0.75 + 0.45 * Math.sin(x * 0.37 + 1.1) * Math.sin(y * 0.8 + 0.3);
  let z = 0;
  for (const wave of swells) z += wave.tall * Math.sin(u * wave.kx + v * wave.ky + wave.shift);
  return z * rough;
}

const edge = (at: number, x: number, soft = 0.012) => Math.min(1, Math.max(0, (x - at) / soft + 0.5));

/** What the surface mirrors where it leans by `t`, 0 looking down and 1 looking up: a bright room. */
function metalRoom(t: number): number {
  // The ceiling is grey, growing lighter upwards, with one long white lamp in it.
  const ceiling = Math.max(0.34 + 0.4 * Math.min(1, Math.max(0, (t - 0.585) / 0.4)), edge(0.7, t, 0.03) * (1 - edge(0.84, t, 0.05)));
  const floor = 0.03 + 0.2 * Math.min(1, Math.max(0, (0.44 - t) / 0.44));
  const lamp = 0.5 * edge(0.13, t, 0.03) * (1 - edge(0.2, t, 0.03));
  const dark = 0.008;
  return dark + (Math.max(floor, lamp) - dark) * (1 - edge(0.44, t)) + (ceiling - dark) * edge(0.585, t);
}

// One metal, one colour: from its dark to its light there is nothing but that metal. Silver
// runs from near black to white; gold from a dark brown through amber to a pale yellow.
const SILVER = [[0.03, 0.03, 0.035], [0.3, 0.3, 0.31], [0.62, 0.62, 0.63], [0.88, 0.88, 0.89], [1, 1, 1]];
const GOLD = [[0.09, 0.05, 0.01], [0.4, 0.25, 0.05], [0.78, 0.56, 0.15], [0.97, 0.82, 0.42], [1, 0.97, 0.84]];

/**
 * A part of the sheet as a picture: `w` by `h` points, starting at `x0`, `y0` on the sheet,
 * `per` heights of a band to a point. It is silver. Only near the top of the heat does it turn
 * to gold, and steeply: at 0.9 a touch of it, at 0.99 nearly all.
 */
function metalPaint(w: number, h: number, x0: number, y0: number, per: number, heat: number): string {
  if (typeof document === 'undefined') return '';
  const canvas = document.createElement('canvas');
  canvas.width = w;
  canvas.height = h;
  const ctx = canvas.getContext('2d');
  if (!ctx) return '';
  const gold = Math.pow(heat, 16);
  const ramp = (light: number, c: number) => {
    const at = Math.min(3.999, Math.max(0, light) * 4);
    const i = Math.floor(at);
    const of = (set: number[][]) => set[i][c] + (set[i + 1][c] - set[i][c]) * (at - i);
    return of(SILVER) + (of(GOLD) - of(SILVER)) * gold;
  };
  const image = ctx.createImageData(w, h);
  const e = 0.004;
  for (let py = 0; py < h; py++) {
    for (let px = 0; px < w; px++) {
      const [x, y] = [x0 + px * per, y0 + py * per];
      const z = metalHeight(x, y);
      const lean = (metalHeight(x, y + e) - z) / e;
      const side = (metalHeight(x + e, y) - z) / e;
      const light = metalRoom(0.5 - Math.atan(lean * 0.3 + side * 0.12) / 3.1416);
      const at = (py * w + px) * 4;
      for (let c = 0; c < 3; c++) image.data[at + c] = Math.round(255 * ramp(light, c));
      image.data[at + 3] = 255;
    }
  }
  ctx.putImageData(image, 0, 0);
  return canvas.toDataURL('image/png');
}

function metal(skin: Skin, small: boolean): string {
  // A small picture among many is worked out at half the band's size, a sixteenth of the
  // points of the large one.
  const points = small ? H / 2 : H * 2;
  const key = `${skin.seed}:${skin.heat}:${points}`;
  const have = cast.get(key);
  if (have) {
    // Used again: it goes to the back of the line of those to be forgotten.
    cast.delete(key);
    cast.set(key, have);
    return have;
  }
  const piece = metalPiece(skin.seed);
  const out = metalPaint(Math.round((W / H) * points), points, piece.x, piece.y, 1 / points, skin.heat);
  if (!out) return out;
  // The one longest unused makes room, one at a time.
  if (cast.size >= 256) cast.delete(cast.keys().next().value as string);
  cast.set(key, out);
  return out;
}

/** The whole sheet at a heat, `points` to the height of a band: to look at, not to wear. */
export const metalSheet = (heat: number, points = 48) => metalPaint(METAL_SHEET.wide * points, METAL_SHEET.high * points, 0, 0, 1 / points, heat);

/** The colours a fire burns in, dark to bright: those of fire, but one seed in eight blue or green, as salts make it. */
const fireOf = (seed: number) =>
  seed % 8 === 0 ? ['#071a52', '#1d56c9', '#58b6ff', '#e2f7ff'] : seed % 8 === 1 ? ['#06371c', '#17994a', '#7fe38a', '#efffd9'] : ['#6f1206', '#d43d16', '#f79a1f', '#ffe682'];

/** Three colours one sees in a picture, as bright as they are when they glow: what it melts to (lib/fuse.ts). The native client has the same (`native/crates/skin`). */
export const molten = (id: string, tier: Tier, heat: number): string[] => melting(id, tier, heat).map(glowing);

/** `#rrggbb` with its brightest part near the top, its hue kept: what is dark in a picture is not dark as a light. */
export function glowing(colour: string): string {
  const c = [1, 3, 5].map((at) => parseInt(colour.slice(at, at + 2), 16));
  const most = Math.max(...c);
  const k = most > 0 && most < 230 ? Math.min(4, 230 / most) : 1;
  return '#' + c.map((v) => Math.round(v * k).toString(16).padStart(2, '0')).join('');
}

function melting(id: string, tier: Tier, heat: number): string[] {
  const skin = skinOf(id, tier, heat);
  switch (skin.finish) {
    // These have colours of their own and not those of the seed.
    case 'flames':
      return fireOf(skin.seed).slice(1);
    case 'ember':
      return ['#c7310f', '#f2701c', '#ffb347'];
    case 'tempered':
      return ['#804299', '#c99e33', '#5cb3ff'];
    case 'crystal': {
      const hue = dice(`${id}:${skin.seed}`)() * 360;
      return [css(hue + 10, 0.6, 0.35), css(hue + 25, 0.6, 0.5), css(hue + 40, 0.6, 0.62)];
    }
    default:
      return skin.colours.slice(1).map(hex);
  }
}

function body(skin: Skin, id: string, small = false): string {
  const c = skin.colours.map(hex);
  const next = dice(`${id}:${skin.seed}`);
  const sky = `<linearGradient id="n" x2="0" y2="1"><stop offset="0" stop-color="#05060d"/><stop offset="1" stop-color="${c[0]}"/></linearGradient><rect width="${W}" height="${H}" fill="url(#n)"/>`;
  switch (skin.finish) {
    case 'smoke':
      // Wisps, close in tone: something that has nearly gone out.
      return noise(skin, '0.007 0.022', false, [0, 1, 0, 2, 1, 0, 1]);
    case 'scales': {
      const size = 16 + (skin.seed % 3) * 4;
      return (
        `<pattern id="p" width="${size}" height="${size}" patternUnits="userSpaceOnUse" patternTransform="rotate(${(skin.angle % 4) * 90})"><rect width="${size}" height="${size}" fill="${c[0]}"/>` +
        `<circle cx="${size / 2}" cy="0" r="${size / 2}" fill="${c[1]}" stroke="${c[3]}" stroke-width="1.2"/><circle cx="0" cy="${size / 2}" r="${size / 2}" fill="${c[2]}" stroke="${c[3]}" stroke-width="1.2"/>` +
        `<circle cx="${size}" cy="${size / 2}" r="${size / 2}" fill="${c[2]}" stroke="${c[3]}" stroke-width="1.2"/><circle cx="${size / 2}" cy="${size}" r="${size / 2}" fill="${c[1]}" stroke="${c[3]}" stroke-width="1.2"/></pattern>` +
        `<linearGradient id="g" x2="0" y2="1"><stop offset="0" stop-color="#000" stop-opacity="0"/><stop offset="1" stop-color="#000" stop-opacity="0.45"/></linearGradient>` +
        `<rect width="${W}" height="${H}" fill="url(#p)"/><rect width="${W}" height="${H}" fill="url(#g)"/>`
      );
    }
    case 'flames': {
      // A fire seen close: tongues in four rows, the darkest behind and the brightest in front,
      // each a drop that leans. The hotter, the higher they reach.
      const fire = fireOf(skin.seed);
      let out =
        `<linearGradient id="n" x2="0" y2="1"><stop offset="0" stop-color="#090404"/><stop offset="1" stop-color="${fire[0]}"/></linearGradient><rect width="${W}" height="${H}" fill="url(#n)"/>` +
        bend(skin.seed, '0.022 0.04', 13) +
        `<filter id="s"><feGaussianBlur stdDeviation="0.7"/></filter><g filter="url(#b)"><g filter="url(#s)">`;
      fire.forEach((fill, layer) => {
        const reach = (1.05 - layer * 0.23) * (0.5 + skin.heat * 0.5) * H;
        const width = 46 - layer * 8;
        let d = '';
        for (let x = -30 + next() * 10; x < W + 30; x += width * (0.5 + next() * 0.3)) {
          const h = reach * (0.5 + next() * 0.5);
          const lean = (next() - 0.5) * width * 0.9;
          const w = width * (0.7 + next() * 0.6);
          const foot = H + 12;
          d +=
            `M${(x - w / 2).toFixed(1)} ${foot}C${(x - w * 0.75).toFixed(1)} ${(H - h * 0.35).toFixed(1)} ${(x + lean * 0.3 - w * 0.12).toFixed(1)} ${(H - h * 0.6).toFixed(1)} ${(x + lean).toFixed(1)} ${(H - h).toFixed(1)}` +
            `C${(x + lean * 0.5 + w * 0.3).toFixed(1)} ${(H - h * 0.55).toFixed(1)} ${(x + w * 0.75).toFixed(1)} ${(H - h * 0.3).toFixed(1)} ${(x + w / 2).toFixed(1)} ${foot}Z`;
        }
        out += `<path d="${d}" fill="${fill}"/>`;
      });
      out += '</g></g>';
      // Sparks, gone up.
      for (let i = 0; i < 6 + Math.round(skin.heat * 10); i++) {
        out += `<circle cx="${(next() * W).toFixed(1)}" cy="${(next() * H * 0.55).toFixed(1)}" r="${(0.5 + next() * 0.8).toFixed(1)}" fill="${fire[3]}" opacity="${(0.4 + next() * 0.6).toFixed(2)}"/>`;
      }
      return out;
    }
    case 'ember': {
      // A bed of coals: dark, and glowing wherever one looks into it.
      let out =
        `<linearGradient id="n" x2="0" y2="1"><stop offset="0" stop-color="#0c0605"/><stop offset="1" stop-color="#3a0d05"/></linearGradient><rect width="${W}" height="${H}" fill="url(#n)"/>` +
        `<filter id="s" x="-20%" y="-20%" width="140%" height="140%"><feGaussianBlur stdDeviation="2.4"/></filter>`;
      const coals = Array.from({ length: 26 + Math.round(skin.heat * 22) }, () => [next() * W, 12 + next() * (H - 12), 2.5 + next() * 6, next()]);
      out += `<g filter="url(#s)">${coals.map(([x, y, r, glow]) => `<circle cx="${x.toFixed(1)}" cy="${y.toFixed(1)}" r="${(r * 1.5).toFixed(1)}" fill="${glow > 0.5 ? '#f2701c' : '#c7310f'}" opacity="${(0.45 + glow * 0.5).toFixed(2)}"/>`).join('')}</g>`;
      out += coals.map(([x, y, r, glow]) => `<circle cx="${x.toFixed(1)}" cy="${y.toFixed(1)}" r="${(r * 0.45).toFixed(1)}" fill="${glow > 0.7 ? '#fff1b8' : '#ffb347'}" opacity="${(0.5 + glow * 0.5).toFixed(2)}"/>`).join('');
      return out;
    }
    case 'nebula': {
      // Clouds that light themselves, far off, with the stars through them.
      let out = sky + `<filter id="s" x="-30%" y="-30%" width="160%" height="160%"><feGaussianBlur stdDeviation="10"/></filter><g filter="url(#s)">`;
      for (let i = 0; i < 5; i++) {
        out += `<ellipse cx="${(next() * W).toFixed(0)}" cy="${(20 + next() * 56).toFixed(0)}" rx="${(40 + next() * 50).toFixed(0)}" ry="${(14 + next() * 20).toFixed(0)}" fill="${c[1 + (i % 3)]}" opacity="${(0.45 + skin.heat * 0.4).toFixed(2)}" transform="rotate(${(next() * 50 - 25).toFixed(0)} 150 48)"/>`;
      }
      return out + '</g>' + lights(next, 70);
    }
    case 'eclipse': {
      // The moon before the sun, and the sun's crown around it.
      const [x, y] = [90 + next() * 120, 46 + next() * 6];
      let rays = '';
      for (let i = 0; i < 14; i++) {
        const turn = (i / 14) * 6.283 + next() * 0.3;
        const long = 30 + next() * (24 + skin.heat * 40);
        const wide = 0.06 + next() * 0.07;
        rays += `<path d="M${(x + Math.cos(turn - wide) * 19).toFixed(1)} ${(y + Math.sin(turn - wide) * 19).toFixed(1)}L${(x + Math.cos(turn) * long).toFixed(1)} ${(y + Math.sin(turn) * long).toFixed(1)}L${(x + Math.cos(turn + wide) * 19).toFixed(1)} ${(y + Math.sin(turn + wide) * 19).toFixed(1)}Z" fill="#ffe9a8" opacity="0.55"/>`;
      }
      return (
        sky +
        lights(next, 36) +
        `<radialGradient id="m" gradientUnits="userSpaceOnUse" cx="${x}" cy="${y}" r="62"><stop offset="0.28" stop-color="#fff6d2" stop-opacity="0.95"/><stop offset="0.5" stop-color="#f0c24a" stop-opacity="0.5"/><stop offset="1" stop-color="${c[2]}" stop-opacity="0"/></radialGradient>` +
        `<filter id="s"><feGaussianBlur stdDeviation="1.6"/></filter><circle cx="${x}" cy="${y}" r="62" fill="url(#m)"/><g filter="url(#s)">${rays}</g>` +
        `<circle cx="${x}" cy="${y}" r="20" fill="#05050a" stroke="#fff8dc" stroke-width="1.1"/>`
      );
    }
    case 'meteors': {
      // A night when they fall: all from one corner of the sky, as they do.
      const lean = 0.3 + next() * 0.35;
      let out = sky + lights(next, 46) + `<linearGradient id="t"><stop offset="0" stop-color="#fff" stop-opacity="0"/><stop offset="0.8" stop-color="#f0c24a" stop-opacity="0.8"/><stop offset="1" stop-color="#fff"/></linearGradient>`;
      for (let i = 0; i < 5 + Math.round(skin.heat * 9); i++) {
        const [x, y, long] = [next() * (W + 60), next() * H, 24 + next() * 60];
        out += `<g transform="translate(${x.toFixed(0)} ${y.toFixed(0)}) rotate(${(Math.atan(lean) * 57.3 + 180 - 2 * Math.atan(lean) * 57.3).toFixed(1)})"><rect x="${-long.toFixed(0)}" y="-0.7" width="${long.toFixed(0)}" height="1.4" rx="0.7" fill="url(#t)"/><circle r="1.4" fill="#fff"/></g>`;
      }
      return out;
    }
    case 'sunrise': {
      // The morning after a night by the fire.
      const x = 80 + next() * 140;
      let rays = '';
      for (let i = 0; i < 11; i++) {
        const turn = 3.1416 + ((i + 0.5) / 11) * 3.1416;
        rays += `<path d="M${x} 78L${(x + Math.cos(turn - 0.06) * 260).toFixed(0)} ${(78 + Math.sin(turn - 0.06) * 260).toFixed(0)}L${(x + Math.cos(turn + 0.06) * 260).toFixed(0)} ${(78 + Math.sin(turn + 0.06) * 260).toFixed(0)}Z" fill="#fff3c4" opacity="${(0.08 + skin.heat * 0.14).toFixed(2)}"/>`;
      }
      let hills = `M0 ${H}L0 80`;
      for (let hx = 0; hx <= W; hx += 30) hills += `Q${hx + 15} ${(70 + next() * 12).toFixed(0)} ${hx + 30} ${(78 + next() * 6).toFixed(0)}`;
      return (
        `<linearGradient id="n" x2="0" y2="1"><stop offset="0" stop-color="${c[0]}"/><stop offset="0.55" stop-color="${c[2]}"/><stop offset="0.82" stop-color="#f0a53a"/><stop offset="1" stop-color="#ffe9a0"/></linearGradient>` +
        `<rect width="${W}" height="${H}" fill="url(#n)"/>${rays}` +
        `<radialGradient id="m" gradientUnits="userSpaceOnUse" cx="${x}" cy="78" r="70"><stop offset="0" stop-color="#fff8dc"/><stop offset="0.3" stop-color="#ffd76a" stop-opacity="0.8"/><stop offset="1" stop-color="#ffd76a" stop-opacity="0"/></radialGradient>` +
        `<circle cx="${x}" cy="78" r="70" fill="url(#m)"/><circle cx="${x}" cy="78" r="17" fill="#fffbe8"/><path d="${hills}L${W} ${H}Z" fill="#1a0f0a"/>`
      );
    }
    case 'tempered': {
      // Steel that has been in the fire: straw, purple and blue where the heat ran. There is one
      // sheet of it, the same for everyone, and the pattern number says which piece of it this
      // is and how it is turned. Nothing else is thrown: a piece that is nearly all blue is rare
      // because the sheet has little of it, and everyone with that number has the same piece.
      const [ox, oy] = [(skin.seed % 40) * 90, Math.floor(skin.seed / 40) * 70];
      const steel: [number, number, number][] = [
        [0.15, 0.15, 0.19],
        [0.3, 0.28, 0.3],
        [0.79, 0.62, 0.2],
        [0.5, 0.26, 0.6],
        [0.2, 0.36, 0.82],
        [0.36, 0.7, 1],
      ];
      const table = (channel: number) => [0, 1, 2, 2, 3, 4, 5, 4, 3, 1, 0].map((i) => steel[i][channel].toFixed(3)).join(' ');
      return (
        `<filter id="f" x="0" y="0" width="100%" height="100%" color-interpolation-filters="sRGB"><feTurbulence type="fractalNoise" baseFrequency="0.011 0.014" numOctaves="3" seed="7"/>` +
        `<feColorMatrix values="2.4 0 0 0 -0.7  2.4 0 0 0 -0.7  2.4 0 0 0 -0.7  0 0 0 0 1"/>` +
        `<feComponentTransfer><feFuncR type="table" tableValues="${table(0)}"/><feFuncG type="table" tableValues="${table(1)}"/><feFuncB type="table" tableValues="${table(2)}"/></feComponentTransfer></filter>` +
        `<g transform="translate(${150 - ox} ${48 - oy}) rotate(${(skin.seed * 37) % 360} ${ox} ${oy})"><rect x="${ox - 180}" y="${oy - 180}" width="360" height="360" filter="url(#f)"/></g>` +
        `<rect width="${W}" height="${H}" fill="#000" opacity="${((1 - skin.heat) * 0.3).toFixed(2)}"/>`
      );
    }
    case 'liquid metal':
      return `<image width="${W}" height="${H}" preserveAspectRatio="none" href="${metal(skin, small)}"/>`;
    case 'haze': {
      const stops = [c[0], c[1], c[0], c[2], c[1], c[3], c[2], c[0]];
      return (
        `<linearGradient id="g" x2="0" y2="1">${stops.map((stop, i) => `<stop offset="${(i / (stops.length - 1)).toFixed(2)}" stop-color="${stop}"/>`).join('')}</linearGradient>` +
        bend(skin.seed, '0.012 0.03', 34 + skin.heat * 30) +
        `<rect x="-40" y="-40" width="${W + 80}" height="${H + 80}" fill="url(#g)" filter="url(#b)"/>`
      );
    }
    case 'ribbons': {
      // Curtains of light: each a wave, bright along its lower edge and fading upwards.
      let out = sky + lights(next, 18) + `<filter id="s"><feGaussianBlur stdDeviation="2.2"/></filter>`;
      for (let i = 0; i < 4; i++) {
        const base = 50 + next() * 34;
        const swing = 8 + next() * 14;
        const turns = 1 + next() * 2;
        const shift = next() * 6.3;
        let d = `M0 0`;
        for (let x = 0; x <= W; x += 10) d += `L${x} ${(base + Math.sin((x / W) * turns * 6.3 + shift) * swing).toFixed(1)}`;
        out +=
          `<linearGradient id="r${i}" x2="0" y2="1"><stop offset="0" stop-color="${c[2 + (i % 2)]}" stop-opacity="0"/><stop offset="0.85" stop-color="${c[2 + (i % 2)]}" stop-opacity="0.75"/>` +
          `<stop offset="1" stop-color="#fff" stop-opacity="0.9"/></linearGradient><path d="${d}L${W} 0Z" fill="url(#r${i})" filter="url(#s)" opacity="${(0.5 + skin.heat * 0.4).toFixed(2)}"/>`;
      }
      return out;
    }
    case 'crystal': {
      // Cut faces: a net of points, a little out of line, and each triangle its own shade.
      const hue = next() * 360;
      const at = (col: number, row: number) => {
        const rnd = dice(`${id}:${col}:${row}`);
        return [col * 30 - 15 + (rnd() - 0.5) * 16, row * 32 - 16 + (rnd() - 0.5) * 16];
      };
      let out = '';
      for (let row = 0; row < 4; row++) {
        for (let col = 0; col < 11; col++) {
          const [p, q, r, t] = [at(col, row), at(col + 1, row), at(col, row + 1), at(col + 1, row + 1)];
          for (const tri of [[p, q, r], [q, t, r]]) {
            out += `<path d="M${tri.map((v) => v.map((n) => n.toFixed(1)).join(' ')).join('L')}Z" fill="${css(hue + next() * 50, 0.6, 0.18 + next() * 0.5)}"/>`;
          }
        }
      }
      return out;
    }
    case 'marble':
      return noise(skin, '0.011 0.018', false, [0, 1, 2, 3, 1, 0]);
    case 'camo':
      return noise(skin, '0.022 0.03', true, [0, 1, 2, 1, 3]);
    case 'ash':
      return (
        `<linearGradient id="g" gradientTransform="rotate(${skin.angle % 60} 0.5 0.5)">` +
        [c[0], c[1], c[2], c[3]].map((stop, i) => `<stop offset="${(i / 3).toFixed(2)}" stop-color="${stop}"/>`).join('') +
        `</linearGradient><rect width="${W}" height="${H}" fill="url(#g)"/>`
      );
    case 'blocks': {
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
export function skinPicture(id: string, tier: Tier = 'grey', heat = 0.5, small = false): string {
  const svg = `<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 ${W} ${H}" preserveAspectRatio="xMidYMid slice">${body(skinOf(id, tier, heat), id, small)}</svg>`;
  return `data:image/svg+xml,${encodeURIComponent(svg)}`;
}
