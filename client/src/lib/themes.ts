// The themes a person can choose, and what follows the theme outside the
// stylesheet. The colours themselves are in theme/themes.css, one block per
// id; scripts/theme.check.mjs holds the two lists to each other.
// docs/design/identity.md, section 7.

export interface Theme {
  id: string;
  name: string;
}

export const THEMES: Theme[] = [
  { id: 'moss-dark', name: 'Moss' },
  { id: 'moss-light', name: 'Moss, light' },
  { id: 'contrast-dark', name: 'High contrast' },
  { id: 'slate', name: 'Slate' },
  { id: 'paper', name: 'Paper' },
  { id: 'plum', name: 'Plum' },
  { id: 'tide', name: 'Tide' },
  { id: 'dawn', name: 'Dawn' },
  { id: 'oxblood', name: 'Oxblood' },
];

/** An accent of one's own: its hue in degrees and how strong it is (OKLCH chroma). How light it is, theme.js works out. */
export interface Accent {
  hue: number;
  chroma: number;
}

/** The strongest accent one may pick; the same as MAX_CHROMA in public/theme.js (scripts/theme.check.mjs). */
export const ACCENT_MAX_CHROMA = 0.3;

/** Quick picks for an accent of one's own. */
export const ACCENT_PICKS = [
  { key: 'red', hue: 27, chroma: 0.2 },
  { key: 'orange', hue: 55, chroma: 0.17 },
  { key: 'yellow', hue: 95, chroma: 0.17 },
  { key: 'green', hue: 140, chroma: 0.16 },
  { key: 'teal', hue: 190, chroma: 0.12 },
  { key: 'blue', hue: 255, chroma: 0.16 },
  { key: 'violet', hue: 300, chroma: 0.17 },
  { key: 'pink', hue: 350, chroma: 0.17 },
] as const;

/** A stored accent as it may be worn: any hue on the circle, any strength from 0 to the most; anything else is none. */
export function cleanAccent(value: unknown): Accent | null {
  if (!value || typeof value !== 'object') return null;
  const { hue, chroma } = value as Record<string, unknown>;
  if (typeof hue !== 'number' || typeof chroma !== 'number' || !Number.isFinite(hue) || !Number.isFinite(chroma)) return null;
  const turn = Math.round((((hue % 360) + 360) % 360) * 10) / 10;
  return {
    hue: turn >= 360 ? 0 : turn,
    chroma: Math.round(Math.min(ACCENT_MAX_CHROMA, Math.max(0, chroma)) * 10000) / 10000,
  };
}

/** Set by public/theme.js, which runs before the page is painted. */
export interface ThemeBridge {
  apply(data: { theme?: string; accent?: Accent | null }): void;
  /** The id a setting stands for: 'system' becomes one of the two Moss themes. */
  resolve(theme: string): string;
  /** How an accent of one's own is worn in a theme (an id, not 'system'): OKLCH lightness, chroma, hue. */
  accent(theme: string, hue: number, chroma: number): { l: number; c: number; h: number } | null;
  maxChroma: number;
}

declare global {
  interface Window {
    schatterTheme?: ThemeBridge;
  }
}

/** Where a choice of one's own starts: the hue and strength the page wears now. */
export function accentNow(): Accent {
  const style = getComputedStyle(document.documentElement);
  const hue = Number(style.getPropertyValue('--accent-h'));
  const chroma = Number(style.getPropertyValue('--accent-c'));
  return cleanAccent({ hue: Number.isFinite(hue) ? Math.round(hue) : 130, chroma: Number.isFinite(chroma) ? chroma : 0.06 })!;
}

/** The colour an accent of one's own is in a theme (an id or 'system'), as the page would wear it. */
export function accentColour(theme: string, accent: Accent): string {
  const bridge = window.schatterTheme;
  const worn = bridge?.accent(bridge.resolve(theme), accent.hue, accent.chroma);
  return worn ? `oklch(${worn.l} ${worn.c} ${worn.h})` : `oklch(var(--accent-l) ${accent.chroma} ${accent.hue})`;
}

export function applyTheme(theme: string, accent: Accent | null): void {
  window.schatterTheme?.apply({ theme, accent });
}

/**
 * What lies outside the page follows it: the browser's bar on a phone, and
 * the desktop window's own background, which shows before the page has loaded.
 */
export function followTheme(): void {
  const tell = () => {
    const style = getComputedStyle(document.documentElement);
    const bar = style.getPropertyValue('--surface-side').trim();
    if (bar) document.querySelector('meta[name="theme-color"]')?.setAttribute('content', bar);
    const ground = style.getPropertyValue('--surface').trim();
    if (ground) window.schatterDesktop?.setBackground?.(ground);
  };
  window.addEventListener('schatter-theme', tell);
  tell();
}
