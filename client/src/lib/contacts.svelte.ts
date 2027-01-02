// The people someone saved as a contact, for themselves alone: kept on this device by the key a
// person is known by, with the name they had then, and told to no server. Under a key of its own
// beside the settings, so that another window that stores its settings does not undo it.

import { readName } from './frames';
import { MAX_NAME_LEN } from './protocol';
import { loadJson, saveJson } from './util';

const KEY = 'schatter.contacts';
export const MAX_CONTACTS = 500;

/** A name as it is kept and compared: as a server would take it, or none; of a longer one its beginning. */
export const contactName = (name: unknown): string =>
  typeof name === 'string' ? readName([...name.slice(0, 2 * MAX_NAME_LEN)].slice(0, MAX_NAME_LEN).join(''), MAX_NAME_LEN, '') : '';

/** What is kept, whatever lies there: a person whose name does not read stays a contact without one. */
function read(): Record<string, string> {
  const kept = loadJson<unknown>(KEY, {});
  return Object.fromEntries(
    Object.entries(typeof kept === 'object' && kept ? kept : {})
      .filter(([id]) => /^[0-9a-f]{64}$/.test(id))
      .slice(0, MAX_CONTACTS)
      .map(([id, name]) => [id, contactName(name)]),
  );
}

export class Contacts {
  private all = $state.raw(read());

  has(id: string): boolean {
    return Object.hasOwn(this.all, id);
  }

  /** The name they were saved with, where they are called something else now. */
  savedAs(id: string, now: string): string | undefined {
    const name = this.has(id) ? this.all[id] : '';
    return name && name !== contactName(now) ? name : undefined;
  }

  /** False where it could not be kept: there are as many as are kept, or no room for it. */
  save(id: string, name: string): boolean {
    // Read anew: another window may have saved someone since.
    // Where the server has no name for them, the start of their key stands in for it: that is none.
    const all = { ...read(), [id]: name === `${id.slice(0, 8)}…` ? '' : contactName(name) };
    if (Object.keys(all).length > MAX_CONTACTS || !saveJson(KEY, all)) return false;
    this.all = all;
    return true;
  }

  /** False where that could not be kept: then they are still one. */
  remove(id: string): boolean {
    const { [id]: _, ...all } = read();
    if (!saveJson(KEY, all)) return false;
    this.all = all;
    return true;
  }
}

export const contacts = new Contacts();
