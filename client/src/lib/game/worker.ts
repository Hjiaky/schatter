// The worker a game runs in: a file of the client build (the page's CSP lets
// workers come only from the page's own origin). It runs the game's thread,
// frames it while it wants them, and says it is there every 250 ms: a call
// that never comes back stops that, and the page ends the worker.

import { ALIVE_MS, GameThread, type ToThread } from './thread.ts';

const thread = new GameThread((m) => postMessage(m));

self.onmessage = (e: MessageEvent<ToThread>) => {
  void thread.handle(e.data);
};

setInterval(() => {
  if (thread.busy) void thread.tick();
}, 16);

setInterval(() => postMessage({ t: 'alive' }), ALIVE_MS);
