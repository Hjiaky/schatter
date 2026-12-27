<script lang="ts">
  // Fusing ten items into one, as a picture and a sound: the crucible with a place for each,
  // the pieces running together, a moment of nothing, and what came of it. Like the opening of
  // a case it shows a result and decides none: the pieces lean in while the server is waited
  // for, and only `run`, handed the server's answer, takes them to the end; `back` lays them
  // where they were. Everything moves by transforms and opacity the browser runs by itself,
  // once, and nothing of it is left running when the picture stands.
  // Where things lie is lib/fuse.ts, when they happen and how it sounds lib/unbox.ts.
  // While it burns it is dark in every theme: only there do its colours glow.
  // docs/design/identity.md, section 9.3.
  import { onDestroy, tick, type Snippet } from 'svelte';
  import { calm } from '../lib/calm';
  import { cssColour } from '../lib/colour';
  import { EMBERS, HIGH, LOW } from '../lib/fire';
  import { DIM, HOT, LEAN, drawn, drop, rim, spark, strike } from '../lib/fuse';
  import { t } from '../lib/i18n.svelte';
  import { TIERS, TIER_COLOUR, molten, type Item, type Tier } from '../lib/skin';
  import { Speaker } from '../lib/speaker';
  import { fusing, hush, laid, melt } from '../lib/unbox';
  import type { Shelved } from './ItemGrid.svelte';
  import Prize from './Prize.svelte';
  import SkinBand from './SkinBand.svelte';

  let {
    slots,
    to,
    said,
    phase = $bindable('choose'),
    won = $bindable(null),
    onremove,
    children,
  }: {
    /** A place each: the piece in it, or none. */
    slots: (Shelved | null)[];
    /** The tier of what comes of them: its colour is what the crucible glows in. */
    to: Tier;
    /** What is said of a piece, for the button that takes it out. */
    said: (item: Shelved) => string;
    /** Where it is: being filled, the server asked, running together, struck, and what came of it, there to be read and acted on. */
    phase?: 'choose' | 'asking' | 'melting' | 'struck' | 'reveal';
    won?: Item | null;
    onremove: (place: number) => void;
    /** What is written under what came of it. */
    children?: Snippet<[Item]>;
  } = $props();

  const n = $derived(slots.length);
  const filled = $derived(slots.filter((s) => s !== null).length);
  const ready = $derived(n > 0 && filled === n);

  let width = $state(0);
  const lay = $derived(rim(width, n));
  const at = (p: { x: number; y: number }, w: number, h: number) => `left: calc(50% + ${p.x - w / 2}px); top: calc(50% + ${p.y - h / 2}px); width: ${w}px; height: ${h}px`;

  // The fire says how much is in it: embers, then low, then high. It has another picture with
  // every piece, and moves by itself only while the server is waited for.
  let flicker = $state(0);
  const flames = $derived(filled === 0 ? EMBERS : (filled * 2 > n ? HIGH : LOW)[(filled + flicker) % 3]);
  $effect(() => {
    if (phase !== 'asking' || calm()) return;
    const timer = setInterval(() => (flicker += 1), 180);
    return () => clearInterval(timer);
  });

  let bowl = $state<HTMLElement>();
  let mould = $state<HTMLElement>();
  let pool = $state<HTMLElement>();
  let places = $state<(HTMLElement | undefined)[]>([]);
  /** Places whose piece is still on its way. */
  let coming = $state<Record<number, boolean>>({});
  let flights = $state.raw<{ id: number; look: Item; to: DOMRect; from: DOMRect; lands: number | null }[]>([]);
  let serial = 0;
  let blobs = $state.raw<{ colour?: string; kind: 'drop' | 'tail' | 'core'; frames: Keyframe[] }[]>([]);
  let motion = $state(true);
  /** The light over it is out. With less motion it goes with the picture that goes. */
  const night = $derived(phase === 'struck' || phase === 'reveal' || (phase !== 'choose' && !calm()));

  const speaker = new Speaker();
  let cut: (() => void) | undefined;
  /** Goes up with everything begun, and when the component goes: what is not the last stops. */
  let turn = 0;
  let begun = 0;
  /** What the server said came of it, also before it is shown. */
  let held: Item | null = null;
  const wait = (ms: number) => new Promise((done) => setTimeout(done, ms));

  /** Called from a press, as with a case. */
  export function prime(): void {
    speaker.prime();
  }

  /** The piece in `place` came from `from` (a box on the shelf): it goes there, and is heard. */
  export async function put(place: number, look: Item, from: DOMRect): Promise<void> {
    const before = filled;
    speaker.play((ctx, volume) => laid(ctx, before, n, volume));
    if (calm()) return;
    coming[place] = true;
    await tick();
    const el = places[place];
    if (!el) return void delete coming[place];
    flights = [...flights, { id: ++serial, look, from, to: el.getBoundingClientRect(), lands: place }];
  }

  /** The piece in `place` is taken out, and goes back to `to`, where the shelf shows it. */
  export function take(place: number, look: Item, back: DOMRect | null): void {
    // Whoever took it out by the keyboard goes on from the next piece; the caller, where there is none.
    if (places[place]?.contains(document.activeElement)) {
      const order = Array.from({ length: n - 1 }, (_, i) => (place + 1 + i) % n);
      const next = order.find((i) => slots[i] !== null && places[i]);
      if (next !== undefined) places[next]?.focus({ preventScroll: true });
    }
    speaker.play((ctx, volume) => laid(ctx, Math.max(0, filled - 1), n, volume, true));
    delete coming[place];
    const from = places[place]?.getBoundingClientRect();
    if (!from || !back || calm()) return;
    flights = [...flights, { id: ++serial, look, from, to: back, lands: null }];
  }

  const fly = (el: HTMLElement, f: (typeof flights)[number]) => {
    const [dx, dy] = [f.from.left - f.to.left, f.from.top - f.to.top];
    const size = f.from.width / Math.max(1, f.to.width);
    // A short arc: lifted off the shelf, and set down.
    const moved = el.animate(
      [
        { transform: `translate(${dx}px, ${dy}px) scale(${size})`, easing: 'cubic-bezier(0.3, 0, 0.6, 1)' },
        { transform: `translate(${dx * 0.42}px, ${dy * 0.5 - 14}px) scale(${1 + (size - 1) * 0.5 + 0.08})`, offset: 0.45, easing: 'cubic-bezier(0.2, 0.7, 0.3, 1)' },
        { transform: 'none' },
      ],
      { duration: 300 },
    );
    if (f.lands === null) el.animate([{ opacity: 1 }, { opacity: 1, offset: 0.6 }, { opacity: 0 }], { duration: 300, fill: 'forwards' });
    moved.onfinish = () => {
      flights = flights.filter((g) => g.id !== f.id);
      if (f.lands === null || !coming[f.lands]) return;
      delete coming[f.lands];
      places[f.lands]?.animate([{ transform: 'scale(1.12)' }, { transform: 'none' }], { duration: 160, easing: 'ease-out' });
      mould?.animate([{ transform: 'scale(1.03)' }, { transform: 'none' }], { duration: 200, easing: 'ease-out' });
    };
  };

  // The last piece is in: the crucible says once that it is ready.
  let was = false;
  $effect(() => {
    const now = ready && Object.keys(coming).length === 0;
    if (now && !was && phase === 'choose' && !calm()) {
      mould?.animate([{ transform: 'scale(1)' }, { transform: 'scale(1.09)', offset: 0.3 }, { transform: 'scale(1)' }], { duration: 520, easing: 'ease-out' });
      for (const el of places) el?.animate([{ transform: 'none' }, { transform: 'translateY(-3px)', offset: 0.35 }, { transform: 'none' }], { duration: 420, easing: 'ease-out' });
    }
    was = now;
  });

  /** It is full, and somebody wants to put one more in: it says so. */
  export function nudge(): void {
    if (!calm()) mould?.animate([{ transform: 'none' }, { transform: 'translateX(-5px)', offset: 0.25 }, { transform: 'translateX(4px)', offset: 0.6 }, { transform: 'none' }], { duration: 260, easing: 'ease-in-out' });
  }

  /** The server has been asked: the pieces lean in, and wait there. */
  export function ask(): void {
    turn += 1;
    cut?.();
    phase = 'asking';
    if (calm()) return;
    places.forEach((el, i) => {
      const seat = lay.seats[i];
      if (!el || !seat) return;
      el.animate([{ transform: 'none' }, { transform: `translate(${-seat.x * LEAN}px, ${-seat.y * LEAN}px)` }], {
        duration: 1400,
        easing: 'cubic-bezier(0.16, 1, 0.3, 1)',
        fill: 'forwards',
      });
    });
  }

  /** Where the pieces are now, from where they lay: 1 there, 0 in the middle. */
  function leaning(): number {
    const [el, seat] = [places[0], lay.seats[0]];
    if (!el || !seat?.y) return 1;
    const m = new DOMMatrix(getComputedStyle(el).transform);
    return Math.min(1, Math.max(0.5, 1 + m.m42 / seat.y));
  }

  /** It was refused, or nobody answered: every piece goes back to its place. */
  export function back(): void {
    turn += 1;
    phase = 'choose';
    for (const el of places) {
      if (!el) continue;
      const from = getComputedStyle(el).transform;
      for (const a of el.getAnimations()) a.cancel();
      if (!calm()) el.animate([{ transform: from }, { transform: 'none' }], { duration: 240, easing: 'cubic-bezier(0.2, 0.7, 0.3, 1)' });
    }
  }

  /** The server's answer: the pieces run together, and `item` is what comes of them. Done when it is shown. */
  export async function run(item: Item): Promise<void> {
    const mine = ++turn;
    held = item;
    motion = !calm();
    const rank = TIERS.indexOf(item.tier);
    cut = speaker.play((ctx, volume) => fusing(ctx, ctx.currentTime + 0.03, item, n, volume, motion));
    begun = performance.now();
    if (!motion) {
      // Without motion one picture goes and the other comes.
      phase = 'melting';
      const gone = bowl?.animate([{ opacity: 1 }, { opacity: 0 }], { duration: 260, easing: 'ease-in', fill: 'forwards' });
      await wait(260);
      if (mine !== turn) return;
      void show(item);
      gone?.cancel();
      bowl?.animate([{ opacity: 0 }, { opacity: 1 }], { duration: 520, easing: 'ease-out' });
      return;
    }

    const long = melt(rank) * 1000;
    const from = leaning();
    const steps = Array.from({ length: 21 }, (_, k) => k / 20);
    const shift = (p: { x: number; y: number }, s: number) => `translate(${p.x.toFixed(1)}px, ${p.y.toFixed(1)}px) scale(${s.toFixed(3)})`;
    const melts: typeof blobs = [];
    lay.seats.forEach((seat, i) => {
      // One after another, by the clock; all are there at the same moment.
      const late = (i / n) * 0.2;
      const own = (u: number) => Math.max(0, (u - late) / (1 - late));
      const place = places[i];
      for (const a of place?.getAnimations() ?? []) a.cancel();
      place?.animate(
        steps.map((u) => {
          const v = own(u);
          const p = drawn(seat, lay, v, from);
          return { transform: shift({ x: p.x - seat.x, y: p.y - seat.y }, 1 - 0.55 * v), opacity: 1 - Math.min(1, Math.max(0, (v - 0.4) / 0.35)) };
        }),
        { duration: long, fill: 'forwards' },
      );
      const piece = slots[i];
      if (!piece) return;
      molten(piece.look.seed, piece.look.tier, piece.look.heat).forEach((colour, c) => {
        const way = steps.map((u) => drop(seat, lay, i, n, c, own(u), from));
        melts.push({ colour, kind: 'drop', frames: way.map((d) => ({ transform: shift(d, d.size), opacity: d.seen })) });
        if (c > 0) return;
        // The first of them draws a tail; it turns with its way, and never the long way round.
        let turned = way[0].angle;
        melts.push({
          colour,
          kind: 'tail',
          frames: way.map((d) => {
            turned += Math.atan2(Math.sin(d.angle - turned), Math.cos(d.angle - turned));
            return { transform: `translate(${d.x.toFixed(1)}px, ${d.y.toFixed(1)}px) rotate(${turned.toFixed(3)}rad) scale(${(d.size * d.tail).toFixed(3)}, ${d.size.toFixed(3)})`, opacity: d.seen * d.tail };
          }),
        });
      });
    });
    // Where all of them meet it grows white hot (no colour of a piece: the style's own).
    melts.push({
      kind: 'core',
      frames: steps.map((u) => {
        const v = Math.max(0, (u - HOT) / (1 - HOT));
        return { transform: shift({ x: 0, y: 0 }, 0.25 + 0.6 * v), opacity: v };
      }),
    });
    blobs = melts;
    phase = 'melting';
    await tick();
    mould?.animate([{ opacity: 1 }, { opacity: 1, transform: 'scale(0.94)' }], { duration: long, fill: 'forwards', easing: 'ease-in' });
    await wait(long);
    if (mine !== turn) return;
    // The held breath: one drop, that draws itself together.
    pool?.animate([{ transform: 'none' }, { transform: 'scale(0.72)' }], { duration: hush(rank) * 1000, easing: 'cubic-bezier(0.3, 0, 0.6, 1)', fill: 'forwards' });
    await wait(hush(rank) * 1000);
    if (mine !== turn) return;
    await show(item);
  }

  /** How long it stands where it was struck, before it makes room for its words, in milliseconds. */
  const stand = (item: Item) => (motion ? 560 + TIERS.indexOf(item.tier) * 90 : 260);

  /** It is struck; and only once it has been seen, everything round the crucible may speak of it (`reveal`). */
  async function show(item: Item): Promise<void> {
    const mine = turn;
    won = item;
    blobs = [];
    phase = 'struck';
    await wait(stand(item));
    if (mine === turn) phase = 'reveal';
  }

  /** Straight to what came of it. Not in the first moment: the second press of a double click means nothing. */
  export function skip(): void {
    if ((phase !== 'melting' && phase !== 'struck') || !held || performance.now() - begun < 400) return;
    turn += 1;
    // Struck already: only what is said round it is still waited for.
    if (phase === 'struck') return void (phase = 'reveal');
    cut?.();
    const item = held;
    cut = speaker.play((ctx, volume) => fusing(ctx, ctx.currentTime + 0.01, item, n, volume, false));
    begun = performance.now();
    void show(item);
  }
  /** An empty crucible, with nothing of the last time left. */
  export function reset(): void {
    turn += 1;
    cut?.();
    held = won = null;
    blobs = [];
    flights = [];
    coming = {};
    phase = 'choose';
  }

  const pour = (el: HTMLElement, b: (typeof blobs)[number]) => {
    el.animate(b.frames, { duration: melt(held ? TIERS.indexOf(held.tier) : 1) * 1000, fill: 'both' });
  };

  // What is struck out of the drop, in the colour of what came of it (`strike`): the whole
  // crucible is lit, once, and it only fades from there; a flash, rings, and sparks.
  const rank = $derived(won ? TIERS.indexOf(won.tier) : 0);
  const struck = $derived(strike(rank));
  const flash = (el: HTMLElement, rank: number) => {
    el.animate([{ transform: 'scale(0.9)', opacity: 1 }, { transform: `scale(${2.6 + rank * 1.1})`, opacity: 0 }], { duration: 520 + rank * 130, easing: 'cubic-bezier(0.1, 0.7, 0.3, 1)', fill: 'both' });
  };
  /** The drop itself, for the moment in which it is struck. */
  const flare = (el: HTMLElement) => {
    el.animate([{ transform: 'scale(0.5)', opacity: 1 }, { transform: 'scale(1.5, 1.2)', opacity: 0.9, offset: 0.3 }, { transform: 'scale(3.4, 1.5)', opacity: 0 }], { duration: 320, easing: 'ease-out', fill: 'both' });
  };
  // The first has the size of the mould: that is what bursts.
  const ring = (el: HTMLElement, i: number) => {
    el.animate([{ transform: 'scale(0.75)', opacity: i ? 0 : 1 }, { opacity: 1, offset: 0.25 }, { transform: `scale(${2.1 + i * 0.2})`, opacity: 0 }], { duration: 820 + i * 120, delay: i * 130, easing: 'cubic-bezier(0.1, 0.6, 0.3, 1)', fill: 'both' });
  };
  const flush = (el: HTMLElement, s: { light: number; long: number }) => {
    el.animate([{ opacity: 0 }, { opacity: s.light, offset: 70 / s.long, easing: 'cubic-bezier(0.2, 0.5, 0.4, 1)' }, { opacity: 0 }], { duration: s.long, fill: 'both' });
  };
  const flies = (el: HTMLElement, i: number) => {
    const s = spark(i, struck.sparks);
    const [near, far] = [s.near, s.far].map((way) => way * Math.min(1, width / 332));
    const turn = `rotate(${s.angle.toFixed(3)}rad)`;
    el.animate([{ transform: `${turn} translateX(${near.toFixed(0)}px) scaleX(${(0.6 * s.size).toFixed(2)})`, opacity: 1 }, { opacity: 1, offset: 0.5 }, { transform: `${turn} translateX(${far.toFixed(0)}px) scaleX(${(0.3 * s.size).toFixed(2)})`, opacity: 0 }], { duration: (760 + rank * 130) * s.long, easing: 'cubic-bezier(0.12, 0.6, 0.35, 1)', fill: 'both' });
  };

  // It is struck where the drop was, in the middle; then it makes room for what is said of it.
  const settle = (el: HTMLElement) => {
    if (!motion || !bowl) return;
    const [box, mine] = [bowl.getBoundingClientRect(), el.getBoundingClientRect()];
    const down = box.top + box.height / 2 - (mine.top + mine.height / 2);
    const [still, duration] = [stand(won!), 340];
    const [offset, easing] = [still / (still + duration), 'cubic-bezier(0.2, 0.7, 0.3, 1)'];
    el.animate([{ transform: `translateY(${down}px)` }, { transform: `translateY(${down}px)`, offset, easing }, { transform: 'none' }], { duration: still + duration });
    el.nextElementSibling?.animate([{ opacity: 0 }, { opacity: 0, offset }, { opacity: 1 }], { duration: still + duration });
  };

  onDestroy(() => {
    turn += 1;
    speaker.close();
  });
</script>

<!-- A press on the picture goes past it, as the button under it does (Collection.svelte), which is the way for the keyboard. -->
<!-- svelte-ignore a11y_click_events_have_key_events -->
<div
  class="bowl"
  class:night
  class:glows={phase === 'struck' || phase === 'reveal'}
  role="presentation"
  data-testid="crucible"
  data-phase={phase}
  data-filled={filled}
  bind:this={bowl}
  bind:clientWidth={width}
  style:min-height="{lay.height}px"
  style:--to={TIER_COLOUR[won?.tier ?? to]}
  style:--dim="{DIM}ms"
  onclick={skip}
>
  <span class="dark" aria-hidden="true"></span>
  <span class="ember" class:lit={phase === 'struck' || phase === 'reveal'} aria-hidden="true"></span>
  {#if (phase === 'struck' || phase === 'reveal') && won}
    {#if motion}<span class="flush" aria-hidden="true" use:flush={struck}></span>{/if}
    <div class="won" data-testid="fuse-won" data-tier={won.tier} data-seed={won.seed} data-heat={won.heat}>
      <div class="struck" use:settle>
        {#if motion}
          <span class="flash" aria-hidden="true" use:flash={rank}></span>
          {#each { length: struck.rings } as _, i (i)}<span class="ring" aria-hidden="true" use:ring={i}></span>{/each}
          {#each { length: struck.sparks } as _, i (i)}<span class="fly" aria-hidden="true" use:flies={i}></span>{/each}
        {/if}
        <Prize item={won} {motion} />
        {#if motion}<span class="flare" aria-hidden="true" use:flare></span>{/if}
      </div>
      <div class="about">{#if children}{@render children(won)}{/if}</div>
    </div>
  {:else if width > 0}
    <!-- The mould: the shape of what will come of it, and its colour, the clearer the more is in. -->
    <div class="mould" bind:this={mould} style={at({ x: 0, y: 0 }, lay.mould.w, lay.mould.h)} class:lit={ready} class:melting={phase === 'melting'}>
      <span class="heat" style:opacity={n ? 0.12 + 0.88 * Math.pow(filled / n, 1.4) : 0}></span>
      <span class="edge" style:opacity={n ? 0.1 + 0.9 * Math.pow(filled / n, 1.4) : 0}></span>
      <span class="inside">
        <pre class="fire" class:lit={filled > 0} aria-hidden="true">{flames}</pre>
        <span class="tally" data-testid="fuse-count">{t('cases.fuse.count', { count: filled, n })}</span>
      </span>
    </div>
    {#each slots as piece, i (i)}
      <div class="seat" style={at(lay.seats[i], lay.tile.w, lay.tile.h)}>
        {#if phase === 'choose'}<span class="well"></span>{/if}
        {#if piece}
          <button
            class="piece"
            class:coming={coming[i]}
            data-testid="fuse-piece"
            data-item={piece.id}
            aria-label={t('cases.fuse.takeOut', { item: said(piece) })}
            disabled={phase !== 'choose'}
            bind:this={places[i]}
            onclick={() => onremove(i)}
          >
            {@render tile(piece.look)}
          </button>
        {/if}
      </div>
    {/each}
    <div class="pool" bind:this={pool} aria-hidden="true">
      {#each blobs as b, i (i)}
        <i class={b.kind} style:--melt={cssColour(b.colour)} use:pour={b}></i>
      {/each}
    </div>
  {/if}
</div>

{#each flights as f (f.id)}
  <span class="flight" aria-hidden="true" style="left: {f.to.left}px; top: {f.to.top}px; width: {f.to.width}px; height: {f.to.height}px" use:fly={f}>{@render tile(f.look)}</span>
{/each}

{#snippet tile(look: Item)}
  <span class="tile">
    <SkinBand seed={look.seed} tier={look.tier} heat={look.heat} still />
    <span style:background={TIER_COLOUR[look.tier]}></span>
  </span>
{/snippet}

<style>
  .bowl {
    position: relative;
    display: grid;
    grid-template-columns: minmax(0, 1fr);
    place-items: center;
    overflow: hidden;
    border-radius: var(--radius-s);
    color: var(--text);
    background: var(--surface-rail);
  }

  /* It burns in the dark, whatever the theme: the colours of the pieces are light there, where
     on a pale ground they would only soil each other. Tinted a little by what will come. */
  .dark {
    position: absolute;
    inset: 0;
    opacity: 0;
    background: radial-gradient(farthest-side, color-mix(in srgb, var(--to) 20%, var(--night)), color-mix(in srgb, var(--to) 7%, var(--night)));
    pointer-events: none;
    /* style-check: the light goes out and comes back, it is not switched (DIM in lib/fuse.ts) */
    transition: opacity var(--dim) var(--ease);
  }

  .night > .dark {
    opacity: 1;
  }

  /* What came of it is what lights the crucible from then on, and it stands still: round the
     piece, on the ground under it, on the walls, and a little on the page round it, so that the
     dark is the inside of something and not a box on a pale page. */
  .ember {
    position: absolute;
    inset: 0;
    border-radius: inherit;
    opacity: 0;
    background:
      radial-gradient(58% 20% at 50% 100%, color-mix(in srgb, var(--to) 46%, transparent), transparent),
      radial-gradient(64% 66% at 50% 30%, color-mix(in srgb, var(--to) 32%, transparent), transparent);
    box-shadow:
      inset 0 0 0 2px color-mix(in srgb, var(--to) 34%, transparent),
      inset 0 0 38px color-mix(in srgb, var(--to) 26%, transparent);
    pointer-events: none;
    /* style-check: it is left over when the strike has faded, not switched on */
    transition: opacity 0.7s var(--ease);
  }

  .ember.lit {
    opacity: 1;
  }

  .bowl {
    /* style-check: as the ember in it */
    transition: box-shadow 0.7s var(--ease);
  }

  .bowl.glows {
    /* Downwards: over it there is no room in the dialog, and it would be cut off. */
    box-shadow: 0 10px 24px -4px color-mix(in srgb, var(--to) 50%, transparent);
  }

  /* What is written on it is light then, in every theme. */
  .night {
    --text: var(--on-media);
    --text-2: color-mix(in srgb, var(--on-media) 86%, transparent);
    --text-3: var(--text-2);
  }

  .seat,
  .mould,
  .pool,
  .flash,
  .flare,
  .ring,
  .fly,
  .flush {
    position: absolute;
  }

  .mould,
  .pool,
  .flash,
  .flare,
  .ring,
  .fly,
  .flush {
    pointer-events: none;
  }

  /* An empty place is a hollow, a step in tone. */
  .well {
    position: absolute;
    inset: 0;
    border-radius: var(--radius-xs);
    background: var(--fill-hover);
    opacity: 0.8;
  }

  .piece {
    position: absolute;
    inset: 0;
    padding: 0;
    border-radius: var(--radius-xs);
    cursor: pointer;
  }

  /* While they melt they cannot be pressed, and are none the less there for it. */
  .piece:disabled {
    opacity: 1;
    cursor: inherit;
  }

  .piece.coming {
    opacity: 0;
  }

  .piece:hover:not(:disabled) .tile {
    opacity: 0.75;
  }

  .tile {
    display: grid;
    grid-template-rows: minmax(0, 1fr) var(--s1);
    width: 100%;
    height: 100%;
    overflow: hidden;
    border-radius: var(--radius-xs);
  }

  .flight {
    position: fixed;
    z-index: 1;
    transform-origin: 0 0;
    pointer-events: none;
    will-change: transform;
  }

  .mould {
    display: grid;
    place-items: center;
  }

  .heat,
  .edge {
    position: absolute;
    border-radius: var(--radius-s);
    /* style-check: what is laid in heats it slowly, not at once */
    transition: opacity 0.4s var(--ease);
  }

  .heat {
    inset: -46% -28%;
    background: radial-gradient(closest-side, color-mix(in srgb, var(--to) 62%, transparent), transparent);
  }

  .edge {
    inset: 0;
    box-shadow:
      0 0 0 2px var(--to),
      0 0 26px color-mix(in srgb, var(--to) 55%, transparent);
  }

  .inside {
    position: relative;
    display: grid;
    justify-items: center;
    transition: opacity var(--dur) var(--ease);
  }

  .melting .inside {
    opacity: 0;
  }

  .fire {
    margin: 0;
    font-family: var(--mono);
    font-size: var(--fs-s);
    line-height: 1;
    color: var(--text-3);
    transition: color var(--dur) var(--ease);
  }

  .fire.lit {
    color: var(--text);
  }

  .tally {
    font-size: var(--fs-s);
    color: var(--text-2);
    font-variant-numeric: tabular-nums;
  }

  .mould.lit .tally {
    color: var(--text);
  }

  .pool {
    left: 50%;
    top: 50%;
    width: 0;
    height: 0;
  }

  /* They lie over one another and do not add up: added, ten times three colours are white long
     before they meet, and it is the colours of one's own pieces that are to be seen. */
  .drop,
  .core,
  .tail {
    position: absolute;
    opacity: 0;
  }

  /* A small hot core, its colour, and its light round it. */
  .drop {
    left: -54px;
    top: -54px;
    width: 108px;
    height: 108px;
    background: radial-gradient(
      closest-side,
      color-mix(in srgb, var(--melt) 45%, var(--on-media)) 6%,
      var(--melt) 16%,
      color-mix(in srgb, var(--melt) 52%, transparent) 33%,
      color-mix(in srgb, var(--melt) 15%, transparent) 62%,
      transparent
    );
  }

  .core {
    left: -70px;
    top: -70px;
    width: 140px;
    height: 140px;
    background: radial-gradient(closest-side, var(--on-media) 20%, color-mix(in srgb, var(--on-media) 34%, transparent) 40%, transparent);
  }

  /* Behind the drop, where it came from. */
  .tail {
    left: -96px;
    top: -18px;
    width: 96px;
    height: calc(var(--s1) * 9);
    transform-origin: 100% 50%;
    background: radial-gradient(farthest-side at 100% 50%, var(--melt), color-mix(in srgb, var(--melt) 30%, transparent) 45%, transparent);
  }

  .won {
    position: relative;
    display: grid;
    grid-template-columns: minmax(0, 1fr);
    justify-items: center;
    gap: var(--s1);
    width: 100%;
    min-width: 0;
    padding: var(--s4) var(--s4) var(--s2);
    text-align: center;
  }

  .struck {
    position: relative;
    width: 300px;
    max-width: 100%;
  }

  /* What the piece shines on is dimmed where something is written, or gold would leave it hard to read. */
  .about {
    display: grid;
    justify-items: center;
    padding: 0 var(--s4);
    background: radial-gradient(closest-side, color-mix(in srgb, var(--night) 62%, transparent) 55%, transparent);
  }

  /* Over the picture and its ring; under it the space to what is said of it. */
  .flash,
  .ring {
    inset: 0 0 var(--s2);
    border-radius: var(--radius-s);
  }

  .flash {
    background: radial-gradient(closest-side, var(--on-media), var(--to) 32%, color-mix(in srgb, var(--to) 40%, transparent) 60%, transparent);
  }

  .fly {
    left: 50%;
    top: 48px;
    width: 44px;
    height: var(--s1);
    margin-top: -2px;
    border-radius: var(--radius-xs);
    background: linear-gradient(to left, var(--on-media), var(--to) 40%, transparent);
    transform-origin: 0 50%;
  }

  .flare {
    left: calc(50% - 54px);
    top: -10px;
    width: 108px;
    height: 108px;
    background: radial-gradient(closest-side, var(--on-media) 22%, transparent);
  }

  .ring {
    box-shadow:
      0 0 0 4px var(--to),
      0 0 30px var(--to);
  }

  .flush {
    inset: 0;
    background: radial-gradient(farthest-side, color-mix(in srgb, var(--to) 70%, var(--on-media)), var(--to) 45%, color-mix(in srgb, var(--to) 78%, transparent));
  }
</style>
