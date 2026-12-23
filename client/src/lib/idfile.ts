// What tells an identity file, kept apart from identity.ts so the tests can load it.

/**
 * Whether a text holds a private key of an identity: JSON that says it is one (`type`, as both
 * clients write it) or carries a secret by the names identity files use. Told by what is in it,
 * never by a file's name, as the native client tells it: such a file is never sent anywhere.
 */
export function looksLikeIdentity(text: string): boolean {
  let data: unknown;
  try {
    data = JSON.parse(text);
  } catch {
    return false;
  }
  if (!data || typeof data !== 'object' || Array.isArray(data)) return false;
  const o = data as Record<string, unknown>;
  return o.type === 'schatter-identity' || 'secret' in o || 'secretKey' in o;
}
