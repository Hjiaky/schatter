// Self-check for how the size of a watched picture is asked for in a call (src/lib/sizes.svelte.ts),
// against a server of this script's: `node scripts/sizes.check.mjs`. What core/src/layers.rs checks
// of `Sizes` as well, by the same numbers.
import assert from 'node:assert/strict';

const { createServer } = await import('vite');
const vite = await createServer({
  configFile: false,
  logLevel: 'silent',
  server: { middlewareMode: true, hmr: false, ws: false },
  appType: 'custom',
  plugins: [(await import('@sveltejs/vite-plugin-svelte')).svelte()],
});

// The clock is this script's, and what is done once a second is done when it says so.
let now = 1_000_000;
const real = { date: Date.now, performance: performance.now, setInterval, clearInterval };
let everySecond = null;
const clock = () => {
  Date.now = () => now;
  performance.now = () => now;
  globalThis.setInterval = (f) => ((everySecond = f), 1);
  globalThis.clearInterval = () => (everySecond = null);
};

try {
  const { Sizes } = await vite.ssrLoadModule('/src/lib/sizes.svelte.ts');
  clock();
  const settle = async () => {
    for (let i = 0; i < 5; i++) await Promise.resolve();
  };
  /** Someone's camera is watched, in the size `choice` first. */
  const watch = (choice = 'auto') => {
    const asked = [];
    const sizes = new Sizes({
      conn: { has: () => true, send: (frame) => (asked.push(frame.layer), true) },
      watches: () => true,
      watched: [{ kind: 'camera', user: 'a' }],
      stats: async () => new Map(),
    });
    sizes.choose('camera', 'a', choice);
    asked.length = 0;
    const first = sizes.first('camera', 'a');
    /** `s` seconds pass, in each of which `line` is told of what was lost. */
    const pass = async (s, line = () => undefined) => {
      for (let i = 0; i < s; i++) {
        now += 1000;
        line(i);
        everySecond?.();
        await settle();
      }
    };
    return { sizes, asked, first, pass, why: () => sizes.why['camera:a'] ?? null };
  };

  // Another size is refused before the first word on what is sent, or after it: it is asked for again
  // all the same. (It stayed small for good, and its sender was blamed for that.)
  for (const shownFirst of [true, false]) {
    const { sizes, asked, first, pass, why } = watch('small');
    assert.equal(first, 'l');
    if (shownFirst) sizes.onShown('camera', 'a', 'l', ['l', 'h']);
    sizes.choose('camera', 'a', 'auto');
    assert.deepEqual(asked, ['h']);
    sizes.refused('camera', 'a');
    sizes.onShown('camera', 'a', 'l', ['l', 'h']);
    await pass(1);
    assert.deepEqual(asked, ['h'], 'not at once');
    assert.equal(why(), null, 'and it is nobody’s fault');
    await pass(1);
    assert.deepEqual(asked, ['h', 'h']);
    // The next wait is twice as long, however many are refused at once.
    sizes.refused('camera', 'a');
    sizes.refused('camera', 'a');
    await pass(3);
    assert.deepEqual(asked, ['h', 'h']);
    await pass(1);
    assert.deepEqual(asked, ['h', 'h', 'h']);
    // Taken, and it does not come: now that is said.
    await pass(4);
    assert.equal(why(), null);
    await pass(1);
    assert.equal(why(), 'sender');
    sizes.onShown('camera', 'a', 'h', ['l', 'h']);
    assert.equal(why(), null);
    await pass(30);
    assert.equal(asked.length, 3);
    sizes.release();
  }

  // Refused without end, it is asked for every half a minute.
  {
    const { sizes, asked, pass } = watch('small');
    sizes.onShown('camera', 'a', 'l', ['l', 'h']);
    sizes.choose('camera', 'a', 'auto');
    for (let s = 0, before = 0; s < 600; s++) {
      if (asked.length > before) sizes.refused('camera', 'a');
      before = asked.length;
      await pass(1);
    }
    assert.ok(asked.length >= 20 && asked.length < 30, `${asked.length}`);
    sizes.release();
  }

  // The server says what was lost when that changes. Bad every other second is neither short nor
  // fine, and leaves what is asked for as it is.
  {
    const { sizes, asked, pass } = watch();
    sizes.onShown('camera', 'a', 'h', ['l', 'm', 'h']);
    await pass(10, (i) => i || sizes.onLine(20));
    assert.deepEqual(asked, ['m', 'l']);
    await pass(90, (i) => sizes.onLine(i % 2 ? 20 : 0));
    assert.deepEqual(asked, ['m', 'l'], 'not up on a line that loses packets every other second');
    sizes.onLine(0);
    await pass(30);
    assert.deepEqual(asked, ['m', 'l', 'm', 'h']);
    // One bad second is no line that is short.
    await pass(30, (i) => sizes.onLine(i % 2 ? 20 : 0));
    assert.equal(asked.length, 4);
    sizes.release();
  }
} finally {
  Date.now = real.date;
  performance.now = real.performance;
  Object.assign(globalThis, { setInterval: real.setInterval, clearInterval: real.clearInterval });
  await vite.close();
}
console.log('sizes: ok');
