// Shows that there is a new message while no Schatter is open, and opens it on a tap
// (docs/ARCHITECTURE.md, "Notifications with no client open"). It is registered only once somebody
// switches that on, for a path no page is at, so it controls no page. It must never get a `fetch`
// handler and keeps nothing of the app: a page always comes from the server as it is now.
self.addEventListener('install', () => self.skipWaiting());

const channelOf = (v) => (typeof v === 'string' && /^[0-9a-f]{1,64}$/.test(v) ? v : '');

async function show(data) {
  let channel = '';
  try {
    channel = channelOf(data.json().channel_id);
  } catch {
    /* a browser takes the right to notify away from who was sent something and shows nothing */
  }
  // The words the page left here: the server's name, in the reader's language (lib/push.ts).
  const words = await caches.match('/push/words').catch(() => undefined);
  const title = (words && (await words.text())) || 'Schatter';
  await self.registration.showNotification(title, { tag: channel || 'push', renotify: true, icon: '/icon.png', data: { channel } });
}

async function open(channel) {
  const [page] = await self.clients.matchAll({ type: 'window', includeUncontrolled: true });
  if (!page) return self.clients.openWindow(channel ? `/#open=${channel}` : '/');
  page.postMessage({ open: channel });
  return page.focus();
}

self.addEventListener('push', (e) => e.waitUntil(show(e.data)));
self.addEventListener('notificationclick', (e) => {
  e.notification.close();
  e.waitUntil(open(channelOf(e.notification.data?.channel)));
});
