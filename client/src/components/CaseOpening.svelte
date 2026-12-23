<script lang="ts">
  // Opening a case, as a picture and a sound: the latch, the strip running past the mark, the
  // held breath, and what was in it. It shows a result and decides none: `run` is handed the
  // item that was in the case, which in the app is the server's answer (Collection.svelte), and
  // nothing moves before it is. The other tiles of the strip are thrown here by the published
  // odds and mean nothing. When what happens, and how it sounds, is lib/unbox.ts.
  // docs/design/identity.md, section 9.3.
  import { onDestroy, type Snippet } from 'svelte';
  import { app } from '../lib/app.svelte';
  import { playOn } from '../lib/devices';
  import { TIERS, TIER_COLOUR, roll, type Item } from '../lib/skin';
  import { HOLD, JOLT, ROLL, ease, plan, sound, type Plan } from '../lib/unbox';
  import SkinBand from './SkinBand.svelte';

  let {
    phase = $bindable('idle'),
    won = $bindable(null),
    children,
  }: {
    /** Where the opening is: at rest, the latch, the strip, what was in it. */
    phase?: 'idle' | 'opening' | 'rolling' | 'reveal';
    /** What was in the case opened last, from the reveal on. */
    won?: Item | null;
    /** What is written under what was in the case. */
    children?: Snippet<[Item]>;
  } = $props();

  const CLOSED = ['  ___________ ', ' /__________/|', ' |          ||', ' |    ??    ||', ' |__________|/'].join('\n');
  const OPEN = [' \\__________\\ ', '  ___________ ', ' /  .    .  /|', ' |    ..    ||', ' |__________|/'].join('\n');
  /** Tiles to the left of where the strip starts, so that it starts full. */
  const LEAD = 4;
  /** A tile and the gap after it, in pixels: `.tile` and `.strip` below. */
  const PITCH = 158;

  let now = $state.raw<Plan | null>(null);
  let lead = $state.raw<Item[]>([]);
  let crate = $state<HTMLElement>();
  let strip = $state<HTMLElement>();
  let view = $state<HTMLElement>();
  let mark = $state<HTMLElement>();
  let prize = $state<HTMLElement>();
  let sparks = $state.raw<{ x: number; sign: string; rise: number; wait: number }[]>([]);

  let ctx: AudioContext | undefined;
  /** Goes up with every opening and when the component goes: an opening that is not the last stops. */
  let turn = 0;
  const wait = (seconds: number) => new Promise((done) => setTimeout(done, seconds * 1000));
  const frame = () => new Promise<void>((done) => requestAnimationFrame(() => done()));
  const calm = () => !!app.settings.data.lessMotion || window.matchMedia('(prefers-reduced-motion: reduce)').matches;

  /**
   * Called from the press of the button, before the answer is there: a browser lets a page make
   * a sound only from a press, and by the time the answer comes the press is over.
   */
  export function prime(): void {
    if (!app.settings.data.sounds || app.settings.data.cueVolume <= 0) return;
    try {
      ctx ??= new AudioContext();
      // On the speakers chosen now, which may not be those of the last opening.
      void playOn(ctx, app.settings.data.outputDevice);
      void ctx.resume();
    } catch {
      // No sound here; the picture is the whole of it.
    }
  }

  /** Back to the closed case, with nothing of the last opening left. */
  export function reset(): void {
    turn += 1;
    now = null;
    won = null;
    sparks = [];
    phase = 'idle';
  }

  /** Shows the opening of a case that held `item`. Done when what was in it is shown. */
  export async function run(item: Item): Promise<void> {
    const mine = ++turn;
    const motion = !calm();
    const p = plan(item, () => roll(Math.random), Math.random);
    lead = Array.from({ length: LEAD }, () => roll(Math.random));
    now = p;
    won = null;
    sparks = [];

    const volume = app.settings.data.sounds ? app.settings.data.cueVolume : 0;
    if (volume > 0 && ctx) {
      try {
        sound(ctx, ctx.currentTime + 0.03, p, volume, motion);
      } catch {
        // A sound that cannot be made is left out.
      }
    }
    await wait(0.03);
    if (mine !== turn) return;

    if (motion) {
      phase = 'opening';
      await frame();
      crate?.animate(
        [
          { transform: 'translate(0, 0) rotate(0)' },
          { transform: 'translate(-3px, 0) rotate(-2deg)', offset: 0.1 },
          { transform: 'translate(3px, 0) rotate(2deg)', offset: 0.22 },
          { transform: 'translate(-2px, 0) rotate(-1deg)', offset: 0.36 },
          { transform: 'translate(0, 0) rotate(0)', offset: 0.5 },
          { transform: 'translate(0, 4px) scale(1.04, 0.94)', offset: 0.72 },
          { transform: 'translate(0, -8px) scale(0.98, 1.05)', offset: 0.86 },
          { transform: 'translate(0, 0) scale(1)' },
        ],
        { duration: JOLT * 1000, easing: 'ease-out' },
      );
      await wait(JOLT);
      if (mine !== turn) return;

      phase = 'rolling';
      await frame();
      const started = performance.now();
      let last = 0;
      await new Promise<void>((done) => {
        const step = () => {
          if (mine !== turn) return done();
          const u = (performance.now() - started) / (ROLL * 1000);
          const at = p.travel * ease(u);
          const centre = (view?.clientWidth ?? 0) / 2;
          if (strip) strip.style.transform = `translateX(${centre - (at + LEAD) * PITCH}px)`;
          if (Math.floor(at) > last) {
            last = Math.floor(at);
            mark?.animate([{ transform: 'scaleY(1.25)' }, { transform: 'scaleY(1)' }], { duration: 90, easing: 'ease-out' });
          }
          if (u < 1) requestAnimationFrame(step);
          else done();
        };
        requestAnimationFrame(step);
      });
      await wait(HOLD);
      if (mine !== turn) return;
    }

    won = item;
    phase = 'reveal';
    await frame();
    if (mine !== turn || !motion) return;
    const rank = TIERS.indexOf(item.tier);
    prize?.animate(
      [
        { transform: 'scale(0.55)', opacity: 0 },
        { transform: `scale(${1.06 + rank * 0.02})`, opacity: 1, offset: 0.55 },
        { transform: 'scale(1)', opacity: 1 },
      ],
      { duration: 420 + rank * 60, easing: 'cubic-bezier(0.2, 0.9, 0.3, 1)' },
    );
    // Sparks, in letters as the fire is: none for the commonest, a shower for the rarest.
    sparks = Array.from({ length: [0, 6, 12, 22, 36][rank] ?? 0 }, () => ({
      x: Math.random() * 100,
      sign: "'.*+"[Math.floor(Math.random() * 4)],
      rise: 50 + Math.random() * 110,
      wait: Math.random() * (300 + rank * 250),
    }));
  }

  // A tier's colour is data, shown as a ring and a glow around the picture: the rarer, the wider.
  const glow = (item: Item) => `0 0 0 2px ${TIER_COLOUR[item.tier]}, 0 0 ${24 + TIERS.indexOf(item.tier) * 14}px ${TIER_COLOUR[item.tier]}`;
  const halo = (item: Item) => `0 0 6px ${TIER_COLOUR[item.tier]}`;

  const rise = (el: HTMLElement, s: { rise: number; wait: number }) => {
    el.animate(
      [
        { transform: 'translateY(0)', opacity: 0 },
        { opacity: 1, offset: 0.2 },
        { transform: `translateY(-${s.rise}px)`, opacity: 0 },
      ],
      { duration: 1400, delay: s.wait, easing: 'ease-out', fill: 'both' },
    );
  };

  // Put away halfway through: nothing goes on moving or sounding behind what comes next.
  onDestroy(() => {
    turn += 1;
    void ctx?.close().catch(() => {});
  });
</script>

<div class="scene" data-testid="unbox" data-phase={phase}>
  {#if phase === 'rolling' && now}
    <div class="view" bind:this={view} aria-hidden="true">
      <div class="strip" bind:this={strip}>
        {#each [...lead, ...now.tiles] as item, i (i)}
          <span class="tile">
            <SkinBand seed={item.seed} tier={item.tier} heat={item.heat} still />
            <span class="rank" style:background={TIER_COLOUR[item.tier]}></span>
          </span>
        {/each}
      </div>
      <span class="mark" bind:this={mark}></span>
    </div>
  {:else if phase === 'reveal' && won}
    <div class="won" data-testid="unbox-won" data-tier={won.tier} data-seed={won.seed} data-heat={won.heat}>
      <div class="glow" style:box-shadow={glow(won)} bind:this={prize}>
        <SkinBand seed={won.seed} tier={won.tier} heat={won.heat} />
        {#each sparks as s, i (i)}
          <span class="spark" aria-hidden="true" style:left="{s.x}%" style:text-shadow={halo(won)} use:rise={s}>{s.sign}</span>
        {/each}
      </div>
      {#if children}{@render children(won)}{/if}
    </div>
  {:else}
    <pre class="crate" bind:this={crate} aria-hidden="true">{phase === 'opening' ? OPEN : CLOSED}</pre>
  {/if}
</div>

<style>
  .scene {
    min-height: 200px;
    display: grid;
    grid-template-columns: minmax(0, 1fr);
    place-items: center;
    overflow: hidden;
    padding: var(--s3) 0;
    border-radius: var(--radius-s);
    background: var(--surface-rail);
  }

  .crate {
    margin: 0;
    font-family: var(--mono);
    font-size: var(--fs-m);
    line-height: 1.15;
    color: var(--text-2);
  }

  .view {
    position: relative;
    width: 100%;
    min-width: 0;
    height: 64px;
    overflow: hidden;
    /* style-check: a mask, not a colour */
    mask-image: linear-gradient(90deg, transparent, #000 14%, #000 86%, transparent);
  }

  .strip {
    display: flex;
    gap: var(--s2);
    will-change: transform;
  }

  /* A tile is 150 wide and the gap 8: PITCH in the script. Under each picture, its tier's colour. */
  .tile {
    flex: none;
    width: 150px;
    height: 56px;
    display: grid;
    grid-template-rows: minmax(0, 1fr) var(--s1);
    overflow: hidden;
    border-radius: var(--radius-xs);
  }

  .mark {
    position: absolute;
    inset: 0 auto 0 50%;
    width: 2px;
    margin-left: -1px;
    background: var(--text);
    border-radius: var(--radius-full);
  }

  .won {
    display: grid;
    justify-items: center;
    gap: var(--s2);
    min-width: 0;
    padding: var(--s3) var(--s4) 0;
    text-align: center;
  }

  .glow {
    position: relative;
    width: 300px;
    max-width: 100%;
    aspect-ratio: 300 / 96;
    margin-bottom: var(--s2);
    border-radius: var(--radius-s);
  }

  .glow :global(.skin) {
    border-radius: var(--radius-s);
  }

  /* A letter that rises and goes; its glow is its tier's colour, the letter is the theme's. */
  .spark {
    position: absolute;
    top: 0;
    font-family: var(--mono);
    color: var(--text);
    pointer-events: none;
  }
</style>
