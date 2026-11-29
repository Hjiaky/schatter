// Self-check for src/lib/zoom.ts: `node scripts/zoom.check.mjs`.
import assert from 'node:assert/strict';
import { MAX_SCALE, clampView, fitScale, fitView, panBy, toggleAt, wheelFactor, zoomBy, zoomTo, zoomedIn } from '../src/lib/zoom.ts';

const near = (a, b, what) => assert.ok(Math.abs(a - b) < 1e-9, `${what}: ${a} is not ${b}`);
const same = (v, w) => (near(v.scale, w.scale, 'scale'), near(v.x, w.x, 'x'), near(v.y, w.y, 'y'));

// A picture of 2000 by 1000 in a stage of 1000 by 800 fits at a half, centred upright.
const big = { w: 2000, h: 1000, sw: 1000, sh: 800 };
assert.equal(fitScale(big), 0.5);
same(fitView(big), { scale: 0.5, x: 0, y: 150 });
assert.ok(!zoomedIn(fitView(big), big));

// A small picture is not blown up to fit.
const small = { w: 40, h: 30, sw: 1000, sh: 800 };
assert.equal(fitScale(small), 1);
same(fitView(small), { scale: 1, x: 480, y: 385 });

// Nothing about a broken box or broken numbers ends in NaN.
for (const b of [{ w: 0, h: 0, sw: 1000, sh: 800 }, { w: 10, h: 10, sw: 0, sh: 0 }]) {
  const v = fitView(b);
  assert.ok([v.scale, v.x, v.y].every(Number.isFinite));
}
const odd = clampView({ scale: NaN, x: Infinity, y: NaN }, big);
assert.ok([odd.scale, odd.x, odd.y].every(Number.isFinite));
same(zoomBy(fitView(big), NaN, 10, 10, big), fitView(big));

// Zoom stays within the fit and the most.
same(zoomBy(fitView(big), 0.1, 500, 400, big), fitView(big));
assert.equal(zoomBy(fitView(big), 1000, 500, 400, big).scale, MAX_SCALE);

// The point under the cursor stays where it is: picture point (px - x) / scale before and after.
const at = { px: 300, py: 420 };
const before = fitView(big);
const after = zoomTo(before, 2, at.px, at.py, big);
assert.equal(after.scale, 2);
near((at.px - before.x) / before.scale, (at.px - after.x) / after.scale, 'x under the cursor');
near((at.py - before.y) / before.scale, (at.py - after.y) / after.scale, 'y under the cursor');
// ... unless that would pull the picture off its edge: zooming at a corner keeps the corner.
const corner = zoomTo(before, 1, 0, 0, big);
assert.equal(corner.x, 0);
assert.ok(corner.y <= 0 && corner.y >= 800 - 1000);

// Panning is clamped: a zoomed picture always covers the stage, a fitted one does not move.
const zoomed = zoomTo(before, 1, 500, 400, big); // 2000 by 1000 in 1000 by 800
same(panBy(zoomed, 1e6, 1e6, big), { scale: 1, x: 0, y: 0 });
same(panBy(zoomed, -1e6, -1e6, big), { scale: 1, x: -1000, y: -200 });
same(panBy(zoomed, -10, 5, big), { scale: 1, x: zoomed.x - 10, y: zoomed.y + 5 });
same(panBy(fitView(big), 300, 300, big), fitView(big));
// A side that fits stays centred while the other is moved.
const wide = { w: 4000, h: 400, sw: 1000, sh: 800 };
const w1 = zoomTo(fitView(wide), 1, 500, 400, wide);
same(panBy(w1, -100, 99, wide), { scale: 1, x: w1.x - 100, y: 200 });

// A double click goes to the picture's own pixels, or twice the fit, and back to the fit.
const one = toggleAt(fitView(big), 500, 400, big);
assert.equal(one.scale, 1);
assert.ok(zoomedIn(one, big));
same(toggleAt(one, 10, 10, big), fitView(big));
assert.equal(toggleAt(fitView(small), 500, 400, small).scale, 2);

// The wheel: down shrinks, up enlarges, a pinch in finer steps, lines and pages count as pixels.
assert.ok(wheelFactor(100, 0, false) < 1 && wheelFactor(-100, 0, false) > 1);
near(wheelFactor(3, 1, false), wheelFactor(48, 0, false), 'lines');
assert.ok(wheelFactor(-10, 0, true) > wheelFactor(-10, 0, false));
assert.equal(wheelFactor(NaN, 0, false), 1);
assert.ok(wheelFactor(1e9, 0, false) > 0);

console.log('zoom check: ok');
