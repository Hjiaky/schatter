// Sandboxed preload: CommonJS, and the only thing the page gets from Electron.
const { contextBridge, ipcRenderer, webFrame } = require('electron');

// Main says when the window has been out of sight for a while (`trimLater` in main.js). The page
// then lets go of what it only holds to be quick: what its JavaScript no longer reaches, decoded
// pictures, glyphs, and the pages its allocators kept for the next use. Nothing the page shows or
// knows is lost; what is needed again is made again. Not offered to the page: it has no say in it.
ipcRenderer.on('trim', () => webFrame.clearCache());

contextBridge.exposeInMainWorld('schatterDesktop', {
  version: ipcRenderer.sendSync('version'),
  setVoiceState: (s) => ipcRenderer.send('voice-state', s),
  setUnread: (n) => ipcRenderer.send('unread', n),
  setBackground: (colour) => ipcRenderer.send('background', colour),
  setWords: (words) => ipcRenderer.send('words', words),
  setKeys: (keys) => ipcRenderer.invoke('keys', keys),
  // The key to talk while another program is in front: how it can be heard here, which one, and what it does.
  talkWay: () => ipcRenderer.invoke('talk-way').catch(() => 'none'),
  setTalkKey: (key) => ipcRenderer.send('talk-key', key),
  onTalk: (fn) => {
    ipcRenderer.on('talk', (_e, t) => fn(t));
  },
  // What a server's own key says of its certificate, which a page cannot see (vouch.js).
  lookAt: (base, id, byKey, look) => ipcRenderer.invoke('server-look', base, id, byKey, look),
  tookKey: (base) => ipcRenderer.invoke('server-took-key', base),
  // The identity's key, sealed with the system's keyring.
  seal: (secret, ask) => ipcRenderer.invoke('keyring-seal', secret, ask === true).catch(() => ({ why: 'none' })),
  unseal: (sealed, how) => ipcRenderer.invoke('keyring-unseal', sealed, how).catch(() => ({ why: 'none' })),
  keyringSince: ipcRenderer.sendSync('keyring-since'),
  // The page's storage made anew, so that a key written over does not stay in its file.
  renewStorage: (all) => ipcRenderer.invoke('storage-renew', all).catch(() => false),
  storageLeft: ipcRenderer.sendSync('storage-left'),
  storageKept: () => ipcRenderer.invoke('storage-kept').catch(() => {}),
  notify: (n) => ipcRenderer.send('notify', n),
  flash: (on) => ipcRenderer.send('flash', on === true),
  shareAudio: (on, pick) => ipcRenderer.invoke('share-audio', on, pick),
  shareSources: () => ipcRenderer.invoke('share-sources').catch(() => null),
  sharePick: (pick) => ipcRenderer.invoke('share-pick', pick),
  // Absent where the system names no window: the page offers no setting for it then.
  ...(ipcRenderer.sendSync('share-title-can') ? { shareTitle: () => ipcRenderer.invoke('share-title').catch(() => null) } : {}),
  // Main opens a camera only after this, and this only does something while the page's user presses
  // something: that is asked here, in a world the page's own code does not reach.
  allowCamera: () => (navigator.userActivation?.isActive ? ipcRenderer.invoke('allow-camera').catch(() => false) : Promise.resolve(false)),
  gpuEncoding: () => ipcRenderer.sendSync('gpu-encoding'),
  setGpuEncoding: (on) => ipcRenderer.invoke('gpu-encoding-set', on),
  canUpdate: ipcRenderer.sendSync('update-can'),
  offerSigned: (offer) => ipcRenderer.sendSync('update-signed', offer),
  update: (offer) => ipcRenderer.invoke('update', offer),
  restartToUpdate: () => ipcRenderer.invoke('update-restart'),
  onUpdateProgress: (fn) => {
    ipcRenderer.on('update-progress', (_e, part) => fn(part));
  },
  onKey: (fn) => {
    ipcRenderer.on('key', (_e, k) => fn(k));
  },
  onOpen: (fn) => {
    ipcRenderer.on('open', (_e, o) => fn(o));
  },
});
