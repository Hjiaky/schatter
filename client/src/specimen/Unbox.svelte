<script lang="ts">
  // PROTOTYPE, on the specimen page only. Opening a case: the latch, the strip running past the
  // mark, the held breath, and what was in it. Here the browser throws the dice; in the app the
  // server will have thrown them before anything moves, and this only shows it.
  import { app } from '../lib/app.svelte';
  import SkinBand from '../components/SkinBand.svelte';
  import { ODDS, TIERS, TIER_COLOUR, roll, skinOf, type Item, type Tier } from '../lib/skin';
  import { HOLD, JOLT, ROLL, ease, plan, sound, type Plan } from '../lib/unbox';

  const CLOSED = ['  ___________ ', ' /__________/|', ' |          ||', ' |    ??    ||', ' |__________|/'].join('\n');
  const OPEN = [' \\__________\\ ', '  ___________ ', ' /  .    .  /|', ' |    ..    ||', ' |__________|/'].join('\n');
  const LEAD = 4;
  const PITCH = 158;

  let cases = $state(4);
  let phase = $state<'idle' | 'opening' | 'rolling' | 'reveal'>('idle');
  let forced = $state<Tier | ''>('');
  let now = $state<Plan | null>(null);
  let lead = $state<Item[]>([]);
  let worn = $state<Item | null>(null);
  let crate = $state<HTMLElement>();
  let strip = $state<HTMLElement>();
  let view = $state<HTMLElement>();
  let mark = $state<HTMLElement>();
  let prize = $state<HTMLElement>();
  let sparks = $state<{ x: number; sign: string; rise: number; wait: number }[]>([]);

  const won = $derived(now ? now.tiles[now.won] : null);
  const about = (item: Item) => {
    const skin = skinOf(item.seed, item.tier, item.heat);
    return `${skin.finish}, pattern ${skin.seed}, heat ${item.heat.toFixed(3)}`;
  };

  let ctx: AudioContext | undefined;
  const wait = (seconds: number) => new Promise((done) => setTimeout(done, seconds * 1000));

  async function open() {
    if (phase === 'opening' || phase === 'rolling' || cases < 1) return;
    cases -= 1;
    const motion = !app.settings.data.lessMotion && !window.matchMedia('(prefers-reduced-motion: reduce)').matches;
    const p = plan(roll(Math.random, forced || undefined), () => roll(Math.random), Math.random);
    lead = Array.from({ length: LEAD }, () => roll(Math.random));
    now = p;
    sparks = [];
    (window as unknown as { __unboxPlan?: Plan }).__unboxPlan = p;

    const volume = app.settings.data.sounds ? app.settings.data.cueVolume : 0;
    if (volume > 0) {
      ctx ??= new AudioContext();
      void ctx.resume();
      sound(ctx, ctx.currentTime + 0.03, p, volume, motion);
    }
    await wait(0.03);

    if (motion) {
      phase = 'opening';
      await tick();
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

      phase = 'rolling';
      await tick();
      const started = performance.now();
      let last = 0;
      await new Promise<void>((done) => {
        const frame = () => {
          const u = (performance.now() - started) / (ROLL * 1000);
          const at = p.travel * ease(u);
          const centre = (view?.clientWidth ?? 0) / 2;
          if (strip) strip.style.transform = `translateX(${centre - (at + LEAD) * PITCH}px)`;
          if (Math.floor(at) > last) {
            last = Math.floor(at);
            mark?.animate([{ transform: 'scaleY(1.25)' }, { transform: 'scaleY(1)' }], { duration: 90, easing: 'ease-out' });
          }
          if (u < 1) requestAnimationFrame(frame);
          else done();
        };
        requestAnimationFrame(frame);
      });
      await wait(HOLD);
    }

    phase = 'reveal';
    await tick();
    const rank = TIERS.indexOf(p.tiles[p.won].tier);
    if (motion) {
      prize?.animate(
        [
          { transform: 'scale(0.55)', opacity: 0 },
          { transform: `scale(${1.06 + rank * 0.02})`, opacity: 1, offset: 0.55 },
          { transform: 'scale(1)', opacity: 1 },
        ],
        { duration: 420 + rank * 60, easing: 'cubic-bezier(0.2, 0.9, 0.3, 1)' },
      );
      // Sparks, in letters as the fire is: none for the commonest, a shower for the rarest.
      sparks = Array.from({ length: [0, 6, 12, 22, 36][rank] }, () => ({
        x: Math.random() * 100,
        sign: "'.*+"[Math.floor(Math.random() * 4)],
        rise: 50 + Math.random() * 110,
        wait: Math.random() * (300 + rank * 250),
      }));
    }
  }

  const tick = () => new Promise<void>((done) => requestAnimationFrame(() => done()));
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
</script>

<div class="unbox float ground" data-testid="unbox" data-phase={phase}>
  <div class="scene">
    {#if phase === 'idle' || phase === 'opening'}
      <pre class="crate" bind:this={crate} aria-hidden="true">{phase === 'opening' ? OPEN : CLOSED}</pre>
    {:else if phase === 'rolling' && now}
      <div class="view" bind:this={view}>
        <div class="strip" bind:this={strip}>
          {#each [...lead, ...now.tiles] as item, i (i)}
            <span class="tile" style:border-bottom-color={TIER_COLOUR[item.tier]}>
              <SkinBand seed={item.seed} tier={item.tier} heat={item.heat} still />
            </span>
          {/each}
        </div>
        <span class="mark" bind:this={mark}></span>
      </div>
    {:else if won}
      <div class="won">
        <div class="glow" style:box-shadow="0 0 0 2px {TIER_COLOUR[won.tier]}, 0 0 {24 + TIERS.indexOf(won.tier) * 14}px {TIER_COLOUR[won.tier]}" bind:this={prize}>
          <SkinBand seed={won.seed} tier={won.tier} heat={won.heat} />
          {#each sparks as s, i (i)}
            <span class="spark" style:left="{s.x}%" style:color={TIER_COLOUR[won.tier]} use:rise={s}>{s.sign}</span>
          {/each}
        </div>
        <p class="tier" data-testid="unbox-tier">
          <span class="swatch small" style:background={TIER_COLOUR[won.tier]}></span>
          {won.tier[0].toUpperCase() + won.tier.slice(1)}
        </p>
        <p class="hint selectable">{about(won)}. {ODDS[won.tier]} in 100 cases hold one of this tier.</p>
      </div>
    {/if}
  </div>
  <div class="foot">
    <button class="btn primary" data-testid="unbox-open" disabled={phase === 'opening' || phase === 'rolling' || cases < 1} onclick={open}>
      {phase === 'reveal' ? 'Open another case' : 'Open a case'}
    </button>
    {#if phase === 'reveal' && won}
      <button class="btn" onclick={() => (worn = won)}>{worn === won ? 'On your card' : 'Put it on your card'}</button>
    {/if}
    <span class="hint">{cases === 1 ? '1 case left' : `${cases} cases left`}</span>
    <label class="hint force">
      Prototype: next is
      <select class="select" data-testid="unbox-force" bind:value={forced}>
        <option value="">by the odds</option>
        {#each TIERS as t (t)}<option value={t}>{t}</option>{/each}
      </select>
    </label>
    <button class="btn quiet" onclick={() => (cases += 4)}>More cases</button>
  </div>
</div>

<style>
  .unbox {
    width: 100%;
    display: grid;
    gap: var(--s4);
    padding: var(--s4);
  }

  .scene {
    height: 220px;
    display: grid;
    grid-template-columns: minmax(0, 1fr);
    place-items: center;
    overflow: hidden;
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

  /* A tile is 150 wide and the gap 8: PITCH in the script. Under each, its tier's colour. */
  .tile {
    flex: none;
    width: 150px;
    height: 56px;
    overflow: hidden;
    border-radius: var(--radius-xs);
    border-bottom: 4px solid transparent;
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
  }

  .glow {
    position: relative;
    width: 300px;
    max-width: 80vw;
    aspect-ratio: 300 / 96;
    border-radius: var(--radius-s);
  }

  .glow :global(.skin) {
    border-radius: var(--radius-s);
  }

  .spark {
    position: absolute;
    top: 0;
    font-family: var(--mono);
    pointer-events: none;
  }

  .tier {
    display: flex;
    align-items: center;
    gap: var(--s2);
    margin-top: var(--s2);
    font-size: var(--fs-l);
  }

  .foot {
    display: flex;
    flex-wrap: wrap;
    align-items: center;
    gap: var(--s3);
  }

  .force {
    display: flex;
    align-items: center;
    gap: var(--s2);
    margin-left: auto;
  }

  .force .select {
    width: auto;
  }
</style>
