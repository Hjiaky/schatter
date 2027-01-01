// Notifications while no Schatter is open (Web Push), for the one server this page comes from: a
// service worker belongs to an address, and so does what a push service sends it. Another server
// has its own page for that (docs/ARCHITECTURE.md, "Notifications with no client open").
import type { ClientMsg } from './protocol';

/** Where the worker is registered: no page is at this path, so it controls none. */
export const PUSH_SCOPE = '/push/';
const WORDS = '/push/words';
const CACHE = 'schatter-push';

/** What the worker needs: the server's key, and what a notification says. */
export interface PushWanted {
  key: string;
  words: string;
}

/** Whether this browser can. The desktop app keeps a connection of its own and does not. */
export const canPush = (): boolean => 'serviceWorker' in navigator && 'PushManager' in window && !window.schatterDesktop;

function activated(reg: ServiceWorkerRegistration): Promise<void> {
  const worker = reg.installing ?? reg.waiting;
  if (reg.active || !worker) return Promise.resolve();
  return new Promise((done, failed) =>
    worker.addEventListener('statechange', () => {
      if (worker.state === 'activated') done();
      else if (worker.state === 'redundant') failed(new Error('service worker'));
    }),
  );
}

const base64url = (b: ArrayBuffer | null): string =>
  btoa(String.fromCharCode(...new Uint8Array(b ?? new ArrayBuffer(0)))).replace(/\+/g, '-').replace(/\//g, '_').replace(/=+$/, '');

/**
 * Brings the browser and the server to what is wanted; `null`: no worker, no subscription, no words.
 * One tab at a time: they share all of it, and one taking it down would cross another setting it up.
 */
export async function syncPush(want: PushWanted | null, send: (msg: ClientMsg) => void): Promise<void> {
  if (canPush()) await navigator.locks.request(CACHE, () => sync(want, send));
}

async function sync(want: PushWanted | null, send: (msg: ClientMsg) => void): Promise<void> {
  if (!want) {
    const reg = await navigator.serviceWorker.getRegistration(PUSH_SCOPE);
    if (!reg) return;
    const sub = await reg.pushManager.getSubscription();
    if (sub) send({ t: 'push_unsubscribe', endpoint: sub.endpoint });
    // Out of reach of the push service this fails; without its worker the subscription ends all the same.
    await sub?.unsubscribe().catch(() => false);
    await reg.unregister();
    await caches.delete(CACHE);
    return;
  }
  await (await caches.open(CACHE)).put(WORDS, new Response(want.words));
  const reg = await navigator.serviceWorker.register('/sw.js', { scope: PUSH_SCOPE, updateViaCache: 'none' });
  await activated(reg);
  let sub = await reg.pushManager.getSubscription();
  // Made for another key (the server's data was started anew): nothing signed with this one gets through.
  if (sub && base64url(sub.options.applicationServerKey) !== want.key) {
    await sub.unsubscribe();
    sub = null;
  }
  sub ??= await reg.pushManager.subscribe({ userVisibleOnly: true, applicationServerKey: want.key });
  const { p256dh, auth } = sub.toJSON().keys ?? {};
  send({ t: 'push_subscribe', endpoint: sub.endpoint, p256dh, auth });
}
