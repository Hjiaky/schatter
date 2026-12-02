// A colour a server or a stored setting gives, before it goes into a style. Svelte joins `style:`
// values into one `cssText`, so a value with `;` would add declarations of its own (a hostile
// server's group colour drew a full-window overlay, review R17-1). Only `#rrggbb` passes, which
// is all an honest server accepts (`check_color` in server/src/ws.rs).

const HEX_COLOUR = /^#[0-9a-f]{6}$/i;

/** `value` if it is a `#rrggbb` colour, else undefined (no style is set). */
export function cssColour(value: unknown): string | undefined {
  return typeof value === 'string' && HEX_COLOUR.test(value) ? value : undefined;
}
