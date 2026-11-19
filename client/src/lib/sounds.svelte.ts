import { t } from './i18n.svelte';
import { ulid } from './util';

/** A soundboard button of one's own. It lives in this browser only. */
export interface LocalSound {
  id: string;
  name: string;
  color: string;
  file: Blob;
}

/** Largest file taken for an own sound. A guard for the browser's storage, not a server limit. */
export const MAX_LOCAL_SOUND = 5 * 1024 * 1024;

const STORE = 'sounds';

function open(): Promise<IDBDatabase> {
  return new Promise((done, fail) => {
    const request = indexedDB.open('schatter', 1);
    request.onupgradeneeded = () => request.result.createObjectStore(STORE, { keyPath: 'id' });
    request.onsuccess = () => done(request.result);
    request.onerror = () => fail(request.error);
  });
}

async function store<T>(mode: IDBTransactionMode, run: (s: IDBObjectStore) => IDBRequest<T>): Promise<T> {
  const db = await open();
  try {
    return await new Promise<T>((done, fail) => {
      const request = run(db.transaction(STORE, mode).objectStore(STORE));
      request.onsuccess = () => done(request.result);
      request.onerror = () => fail(request.error);
    });
  } finally {
    db.close();
  }
}

/** The own sounds, kept in IndexedDB. Ids sort by when a sound was added. */
export class LocalSounds {
  list = $state.raw<LocalSound[]>([]);
  /** Why the sounds could not be read or written (private windows may refuse storage). */
  error = $state<string | null>(null);

  constructor() {
    void this.run(async () => {
      this.list = await store('readonly', (s) => s.getAll() as IDBRequest<LocalSound[]>);
    });
  }

  add(file: File, color: string): Promise<void> {
    if (!file.type.startsWith('audio/') && !file.type.startsWith('video/')) {
      this.error = t('people.sound.notAudio');
      return Promise.resolve();
    }
    if (file.size > MAX_LOCAL_SOUND) {
      this.error = t('people.sound.localTooLarge', { mb: MAX_LOCAL_SOUND / 1024 / 1024 });
      return Promise.resolve();
    }
    const name = file.name.replace(/\.[^.]*$/, '').slice(0, 32) || t('people.sound.defaultName');
    return this.put({ id: ulid(), name, color, file });
  }

  put(sound: LocalSound): Promise<void> {
    return this.run(async () => {
      await store('readwrite', (s) => s.put(sound));
      this.list = [...this.list.filter((x) => x.id !== sound.id), sound].sort((a, b) => a.id.localeCompare(b.id));
    });
  }

  remove(id: string): Promise<void> {
    return this.run(async () => {
      await store('readwrite', (s) => s.delete(id));
      this.list = this.list.filter((x) => x.id !== id);
    });
  }

  private async run(work: () => Promise<void>): Promise<void> {
    try {
      this.error = null;
      await work();
    } catch {
      this.error = t('people.sound.noStorage');
    }
  }
}
