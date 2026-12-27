<script lang="ts">
  // What came out of a case, or of the crucible, as it is shown: the picture with a ring and a
  // glow in its tier's colour, and sparks in letters, more the rarer it is. With `motion` it
  // comes in with a jump and the sparks rise once; then nothing here moves but the picture.
  // docs/design/identity.md, section 9.3.
  import { onMount } from 'svelte';
  import { TIERS, TIER_COLOUR, type Item } from '../lib/skin';
  import SkinBand from './SkinBand.svelte';

  let { item, motion }: { item: Item; motion: boolean } = $props();

  const rank = $derived(TIERS.indexOf(item.tier));
  let el = $state<HTMLElement>();
  let sparks = $state.raw<{ x: number; sign: string; rise: number; wait: number }[]>([]);

  onMount(() => {
    if (!motion) return;
    el?.animate(
      [
        { transform: 'scale(0.55)', opacity: 0 },
        { transform: `scale(${1.08 + rank * 0.03})`, opacity: 1, offset: 0.55 },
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
  });

  // A tier's colour is data, shown as a ring and a glow around the picture: the rarer, the wider.
  const glow = $derived(`0 0 0 2px ${TIER_COLOUR[item.tier]}, 0 0 ${24 + rank * 14}px ${TIER_COLOUR[item.tier]}`);
  const halo = $derived(`0 0 6px ${TIER_COLOUR[item.tier]}`);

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

<div class="glow" style:box-shadow={glow} bind:this={el}>
  <SkinBand seed={item.seed} tier={item.tier} heat={item.heat} />
  {#each sparks as s, i (i)}
    <span class="spark" aria-hidden="true" style:left="{s.x}%" style:text-shadow={halo} use:rise={s}>{s.sign}</span>
  {/each}
</div>

<style>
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
