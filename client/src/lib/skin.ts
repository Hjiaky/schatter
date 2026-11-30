// PROTOTYPE. The picture behind a person's card: a finish, a pattern and its colours, all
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
  grey: ['ash', 'blocks', 'weave'],
  green: ['camo', 'stripes', 'marble'],
  blue: ['flames', 'ember', 'haze'],
  purple: ['ribbons', 'slick', 'crystal'],
  gold: ['sky', 'comet', 'hearth'],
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
  const finish: Finish = FINISHES[tier][Math.floor(next() * FINISHES[tier].length)];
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

function body(skin: Skin, id: string): string {
  const c = skin.colours.map(hex);
  const next = dice(`${id}:${skin.seed}`);
  const sky = `<linearGradient id="n" x2="0" y2="1"><stop offset="0" stop-color="#05060d"/><stop offset="1" stop-color="${c[0]}"/></linearGradient><rect width="${W}" height="${H}" fill="url(#n)"/>`;
  switch (skin.finish) {
    case 'weave':
      return (
        `<pattern id="p" width="12" height="12" patternUnits="userSpaceOnUse" patternTransform="rotate(${skin.angle})"><rect width="12" height="12" fill="${c[0]}"/>` +
        `<path d="M0 3h12M0 9h12" stroke="${c[1]}" stroke-width="2.5"/><path d="M3 0v12M9 0v12" stroke="${c[2]}" stroke-width="2" opacity="0.75"/></pattern>` +
        `<rect width="${W}" height="${H}" fill="url(#p)"/>`
      );
    case 'flames': {
      // Three rows of tongues, the darkest behind. The hotter, the higher they reach.
      let out = `<linearGradient id="n" x2="0" y2="1"><stop offset="0" stop-color="#0b0606"/><stop offset="1" stop-color="${c[0]}"/></linearGradient><rect width="${W}" height="${H}" fill="url(#n)"/>${bend(skin.seed, '0.03 0.02', 9)}<g filter="url(#b)">`;
      [c[1], c[2], c[3]].forEach((fill, layer) => {
        const reach = (0.95 - layer * 0.24) * (0.55 + skin.heat * 0.45) * H;
        const width = 34 - layer * 6;
        let d = `M-20 ${H + 10}`;
        for (let x = -20; x < W + 20; x += width) {
          const top = H - reach * (0.45 + next() * 0.55);
          const peak = x + width / 2 + (next() - 0.5) * width * 0.8;
          d += `L${x} ${H - reach * 0.15}Q${x + width * 0.15} ${(top + H) / 2} ${peak.toFixed(1)} ${top.toFixed(1)}Q${x + width * 0.85} ${(top + H) / 2} ${x + width} ${H - reach * 0.15}`;
        }
        out += `<path d="${d}L${W + 20} ${H + 10}Z" fill="${fill}"/>`;
      });
      return out + '</g>';
    }
    case 'ember':
      // Where the noise passes through its middle it glows: lines, as in a crust over something molten.
      return noise(skin, '0.016 0.024', false, [0, 0, 0, 1, 3, 1, 0, 0, 0]) + `<rect width="${W}" height="${H}" fill="${c[2]}" opacity="${(0.05 + skin.heat * 0.12).toFixed(2)}"/>`;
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
    case 'slick': {
      // Oil on water: the whole circle of colours, in the order they lie on it.
      const start = next() * 360;
      const round = Array.from({ length: 7 }, (_, i) => hsl((start + i * 55) % 360, 0.75, 0.32 + 0.22 * (i % 2)));
      return noise({ ...skin, colours: round }, '0.009 0.014', false, [0, 1, 2, 3, 4, 5, 6]);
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
    case 'sky': {
      // A night with a figure in it: some of the stars joined by a line, as people have always joined them.
      const figure = Array.from({ length: 5 + Math.floor(next() * 3) }, (_, i) => [30 + i * 38 + next() * 24, 18 + next() * 60]);
      return (
        sky +
        `<radialGradient id="m" cx="${(0.2 + next() * 0.6).toFixed(2)}" cy="0.6" r="0.6"><stop offset="0" stop-color="${c[2]}" stop-opacity="0.55"/><stop offset="1" stop-color="${c[2]}" stop-opacity="0"/></radialGradient>` +
        `<rect width="${W}" height="${H}" fill="url(#m)"/>` +
        lights(next, 40 + Math.round(skin.heat * 60)) +
        `<path d="M${figure.map((v) => v.map((n) => n.toFixed(1)).join(' ')).join('L')}" fill="none" stroke="#fff" stroke-opacity="0.45" stroke-width="0.6"/>` +
        figure.map((v) => `<circle cx="${v[0].toFixed(1)}" cy="${v[1].toFixed(1)}" r="1.8" fill="${c[3]}"/>`).join('')
      );
    }
    case 'comet': {
      const [x, y] = [150 + next() * 110, 22 + next() * 30];
      const lean = 0.25 + next() * 0.3;
      const long = 110 + skin.heat * 90;
      const end = [x - long, y + long * lean];
      return (
        sky +
        lights(next, 34) +
        `<linearGradient id="t" gradientUnits="userSpaceOnUse" x1="${x}" y1="${y}" x2="${end[0]}" y2="${end[1]}"><stop offset="0" stop-color="#fff"/><stop offset="0.12" stop-color="${c[3]}" stop-opacity="0.9"/>` +
        `<stop offset="1" stop-color="${c[2]}" stop-opacity="0"/></linearGradient><filter id="s"><feGaussianBlur stdDeviation="1.2"/></filter>` +
        `<path d="M${x} ${y - 4}L${end[0]} ${end[1] - 16}L${end[0]} ${end[1] + 16}L${x} ${y + 4}Z" fill="url(#t)" filter="url(#s)"/>` +
        `<circle cx="${x}" cy="${y}" r="7" fill="${c[3]}" opacity="0.5" filter="url(#s)"/><circle cx="${x}" cy="${y}" r="3.2" fill="#fff"/>`
      );
    }
    case 'hearth': {
      // The fire of a voice channel, in its letters, under the stars.
      const fire = ['    )    ', '   ( )   ', '  ) ( (  ', ' ( \\|/ ) ', ' ==###== '];
      return (
        sky +
        `<radialGradient id="m" cx="0.5" cy="1.05" r="0.75"><stop offset="0" stop-color="${c[3]}" stop-opacity="0.75"/><stop offset="0.5" stop-color="${c[2]}" stop-opacity="0.3"/><stop offset="1" stop-color="${c[2]}" stop-opacity="0"/></radialGradient>` +
        `<rect width="${W}" height="${H}" fill="url(#m)"/>` +
        lights(next, 26) +
        fire.map((line, i) => `<text x="150" y="${30 + i * 14}" text-anchor="middle" xml:space="preserve" font-family="ui-monospace, Menlo, Consolas, monospace" font-size="14" font-weight="700" fill="${i === 4 ? c[1] : i < 2 ? '#fff' : c[3]}">${line}</text>`).join('')
      );
    }
    case 'marble':
      return noise(skin, '0.011 0.018', false, [0, 1, 2, 3, 1, 0]);
    case 'camo':
      return noise(skin, '0.022 0.03', true, [0, 1, 2, 1, 3]);
    case 'stripes':
      return noise(skin, '0.004 0.06', true, [0, 2, 0, 3, 0, 1]);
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
export function skinPicture(id: string, tier: Tier = 'grey', heat = 0.5): string {
  const svg = `<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 ${W} ${H}" preserveAspectRatio="xMidYMid slice">${body(skinOf(id, tier, heat), id)}</svg>`;
  return `data:image/svg+xml,${encodeURIComponent(svg)}`;
}
