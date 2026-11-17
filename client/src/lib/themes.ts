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
];

/** An accent of one's own: its hue in degrees and how strong it is. The theme keeps how light it is. */
export interface Accent {
  hue: number;
  chroma: number;
}

/** Set by public/theme.js, which runs before the page is painted. */
export interface ThemeBridge {
  apply(data: { theme?: string; accent?: Accent | null }): void;
  /** The id a setting stands for: 'system' becomes one of the two Moss themes. */
  resolve(theme: string): string;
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
  return { hue: Number.isFinite(hue) ? Math.round(hue) : 130, chroma: Number.isFinite(chroma) ? chroma : 0.06 };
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
