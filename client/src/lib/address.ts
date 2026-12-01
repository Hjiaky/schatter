// Addresses of servers: how one that was typed is read, and which are connected to without
// HTTPS. Nothing here needs the page, so that `scripts/desktop.check.mjs` can hold it to its word.

export interface ParsedAddress {
  base: string;
  invite?: string;
  claim?: string;
}

/**
 * Whether `hostname`, as `URL` gives it, is this computer or a network of one's own: localhost,
 * 127.0.0.0/8 and ::1, the private ranges 10/8, 172.16/12, 192.168/16 and fc00::/7, and a name
 * under `.local`. Read from the whole name, which `URL` has brought into one form: `10.example.org`
 * and `127.0.0.1.example.org` are names like any other.
 */
export function privateHost(hostname: string): boolean {
  const host = hostname.toLowerCase().replace(/\.$/, '');
  if (host === 'localhost' || host.endsWith('.localhost') || host.endsWith('.local')) return true;
  if (host === '[::1]' || /^\[f[cd][0-9a-f]{2}:[0-9a-f:]*\]$/.test(host)) return true;
  const quad = /^(\d{1,3})\.(\d{1,3})\.(\d{1,3})\.(\d{1,3})$/.exec(host);
  if (!quad) return false;
  const [a, b] = [Number(quad[1]), Number(quad[2])];
  return a === 127 || a === 10 || (a === 172 && b >= 16 && b <= 31) || (a === 192 && b === 168);
}

/**
 * Why a server at `base` is not connected to from here, or null: `page` where the page itself
 * came over HTTPS and the browser lets it reach nothing without, `app` in the desktop app, whose
 * own origin is not HTTPS, so that nothing but this rule stands between it and a server anyone
 * on the way can read and change. The app reaches one without HTTPS only on this computer or a
 * network of one's own, where there is often no certificate to be had.
 */
export function plainHttpRefused(base: string, where: { https: boolean; desktop: boolean }): 'page' | 'app' | null {
  let url: URL;
  try {
    url = new URL(base);
  } catch {
    return null;
  }
  if (url.protocol !== 'http:') return null;
  if (where.https) return 'page';
  return where.desktop && !privateHost(url.hostname) ? 'app' : null;
}

/** The same for the page this runs in. */
export function refusedHere(base: string): 'page' | 'app' | null {
  return plainHttpRefused(base, {
    https: typeof location !== 'undefined' && location.protocol === 'https:',
    desktop: typeof window !== 'undefined' && !!window.schatterDesktop,
  });
}

/** Parse a server URL, bare host, or invite link (`https://host/#invite=CODE`). */
export function parseServerAddress(input: string): ParsedAddress | null {
  let raw = input.trim();
  if (!raw) return null;
  if (!/^[a-z][a-z0-9+.-]*:\/\//i.test(raw)) {
    // Without a scheme: HTTPS, except where there is often no certificate to be had.
    let local = false;
    try {
      local = privateHost(new URL(`http://${raw}`).hostname);
    } catch {
      // No address: said below.
    }
    raw = `${local ? 'http' : 'https'}://${raw}`;
  }
  let url: URL;
  try {
    url = new URL(raw);
  } catch {
    return null;
  }
  if (url.protocol !== 'http:' && url.protocol !== 'https:') return null;
  const out: ParsedAddress = { base: url.origin };
  const params = parseHashParams(url.hash);
  if (params.invite) out.invite = params.invite;
  if (params.claim) out.claim = params.claim;
  return out;
}

export function parseHashParams(hash: string): { invite?: string; claim?: string } {
  const out: { invite?: string; claim?: string } = {};
  const h = hash.replace(/^#\/?/, '');
  for (const part of h.split('&')) {
    const eq = part.indexOf('=');
    if (eq < 0) continue;
    const k = part.slice(0, eq);
    let v = part.slice(eq + 1);
    try {
      v = decodeURIComponent(v);
    } catch {
      /* keep raw */
    }
    if (!v) continue;
    if (k === 'invite') out.invite = v;
    if (k === 'claim') out.claim = v;
  }
  return out;
}
