// A colour a server or a stored setting gives, before it goes into a style. Svelte joins `style:`
// values into one `cssText`, so a value with `;` would add declarations of its own (a hostile
// server's group colour drew a full-window overlay, review R17-1). Only `#rrggbb` passes, which
// is all an honest server accepts (`check_color` in server/src/ws.rs).

const HEX_COLOUR = /^#[0-9a-f]{6}$/i;

/** `value` if it is a `#rrggbb` colour, else undefined (no style is set). */
export function cssColour(value: unknown): string | undefined {
  return typeof value === 'string' && HEX_COLOUR.test(value) ? value : undefined;
}

/**
 * What writing on a ground of `#rrggbb` is drawn in to be read: white, or a near black where
 * white would not stand out from it (a pale ground), as the native client's `ink_on`. Undefined
 * for anything but `#rrggbb`.
 */
export function inkOn(ground: unknown): '#ffffff' | '#1a1a1a' | undefined {
  const hex = cssColour(ground);
  if (!hex) return undefined;
  const linear = (at: number) => {
    const c = parseInt(hex.slice(at, at + 2), 16) / 255;
    return c <= 0.04045 ? c / 12.92 : ((c + 0.055) / 1.055) ** 2.4;
  };
  const lum = (r: number, g: number, b: number) => 0.2126 * r + 0.7152 * g + 0.0722 * b;
  const ground_ = lum(linear(1), linear(3), linear(5));
  const d = 0x1a / 255;
  const darkC = d <= 0.04045 ? d / 12.92 : ((d + 0.055) / 1.055) ** 2.4;
  const dark = lum(darkC, darkC, darkC);
  return (ground_ + 0.05) / (dark + 0.05) > 1.05 / (ground_ + 0.05) ? '#1a1a1a' : '#ffffff';
}
