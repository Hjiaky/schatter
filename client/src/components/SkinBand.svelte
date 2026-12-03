<script lang="ts">
  // A picture from lib/skin.ts with what its tier lays over it: a gloss that follows
  // the pointer, firelight, foil, and for the rarest, stars in letters. Colour here is data, as a
  // group's colour is; the gradients come from lib/skin.ts.
  import { app } from '../lib/app.svelte';
  import { FIRELIGHT, FOIL, GLARE, TIERS, skinOf, skinPicture, stars, type Tier } from '../lib/skin';

  let {
    seed,
    tier = 'grey',
    heat = 0.5,
    still = false,
  }: {
    seed: string;
    tier?: Tier;
    heat?: number;
    /** A small picture among many: the picture and its sheen, nothing that moves. */
    still?: boolean;
  } = $props();

  const rank = $derived(TIERS.indexOf(tier));
  // Metal is one colour, and nothing is laid over it but the gloss.
  const metal = $derived(skinOf(seed, tier).finish === 'liquid metal');
  const picture = $derived(`url(${JSON.stringify(skinPicture(seed, tier, heat, still))})`);
  const moving = $derived(!still && !app.settings.data.lessMotion);

  let el = $state<HTMLElement>();
  function follow(e: PointerEvent) {
    if (!el || still) return;
    const box = el.getBoundingClientRect();
    el.style.setProperty('--px', `${(((e.clientX - box.left) / box.width) * 100).toFixed(1)}%`);
    el.style.setProperty('--py', `${(((e.clientY - box.top) / box.height) * 100).toFixed(1)}%`);
  }
</script>

<div class="skin" role="presentation" class:moving data-tier={tier} bind:this={el} onpointermove={follow} style:background-image={picture}>
  {#if rank === 2}<span class="layer firelight" style:background-image={FIRELIGHT}></span>{/if}
  {#if rank >= 3 && !metal}<span class="layer foil" style:background-image={FOIL}></span>{/if}
  {#if rank >= 1 && !still}<span class="layer glare" style:background-image={GLARE}></span>{/if}
  {#if rank >= 4 && !still && !metal}
    {#each stars(seed) as star, i (i)}
      <span class="star" style:left="{star.x}%" style:top="{star.y}%" style:animation-delay="{star.delay}ms">{star.sign}</span>
    {/each}
  {/if}
</div>

<style>
  .skin {
    --px: 30%;
    --py: 50%;
    position: relative;
    width: 100%;
    height: 100%;
    overflow: hidden;
    background-color: var(--surface-rail);
    background-size: cover;
    background-position: center;
  }

  .layer {
    position: absolute;
    inset: 0;
    pointer-events: none;
  }

  .firelight {
    mix-blend-mode: screen;
  }

  /* Foil: the colours of the rainbow, far wider than the picture, burnt into what is under
     them. Where the pointer is decides which part of them shows. */
  .foil {
    background-size: 300% 300%;
    background-position: var(--px, 30%) var(--py, 50%);
    mix-blend-mode: color-dodge;
    opacity: 0.2;
  }

  /* The night sky keeps its dark: there the foil is only a breath. */
  [data-tier='gold'] .foil {
    opacity: 0.1;
  }

  .moving .foil {
    /* style-check: foil drifts slowly while nothing points at it */
    animation: drift 9s ease-in-out infinite alternate;
  }

  .moving:hover .foil {
    animation: none;
  }

  .glare {
    mix-blend-mode: overlay;
    opacity: 0;
    transition: opacity var(--dur) var(--ease);
  }

  .skin:hover .glare {
    opacity: 1;
  }

  .star {
    position: absolute;
    font-family: var(--mono);
    font-size: var(--fs-s);
    line-height: 1;
    color: var(--on-media);
    pointer-events: none;
  }

  .moving .star {
    /* style-check: stars twinkle, each in its own time */
    animation: twinkle 2.6s ease-in-out infinite;
  }

  @keyframes drift {
    from {
      background-position: 0% 40%;
    }
    to {
      background-position: 100% 60%;
    }
  }

  @keyframes twinkle {
    0%,
    100% {
      opacity: 0.15;
    }
    50% {
      opacity: 1;
    }
  }
</style>
