<script lang="ts">
  // A person's card: who they are, what they are doing, and what one does most with them.
  // What it says and does is its caller's (PersonCard.svelte, the one card of the app). Behind the top is a picture of their choosing, or
  // the one their key works out to (lib/skin.ts). The picture carries no writing, so no picture
  // can make the card unreadable.
  import type { Snippet } from 'svelte';
  import type { Tier } from '../lib/skin';
  import SkinBand from './SkinBand.svelte';
  import Avatar from './Avatar.svelte';
  import { cssColour } from '../lib/colour';

  let {
    id,
    name,
    key,
    fullKey,
    src,
    background,
    tier,
    heat,
    seed,
    role,
    groups = [],
    status,
    live = false,
    speaking = false,
    away = false,
    bot = false,
    actions,
    extra,
  }: {
    id: string;
    name: string;
    /** Their identity key, shortened. */
    key: string;
    /** The whole key, for whoever rests on the short one. */
    fullKey?: string;
    /** Their picture. */
    src?: string;
    /** The picture they chose for their card; without one, the one their key works out to. */
    background?: string;
    /** The picture out of a case that they wear: its seed, tier and heat. Without one, their key's. */
    seed?: string;
    tier?: Tier;
    heat?: number;
    role?: string;
    groups?: { name: string; color: string | null }[];
    /** What they are doing, in a line. */
    status: string;
    /** That line is about now: in a call, speaking, sharing. */
    live?: boolean;
    speaking?: boolean;
    away?: boolean;
    /** A program: a square where a person's disc is, and no colour on the card. */
    bot?: boolean;
    actions?: Snippet;
    extra?: Snippet;
  } = $props();

  const picture = $derived(background ? `url(${JSON.stringify(background)})` : undefined);
</script>

<article class="float ground card" aria-label={name}>
  <div class="band" class:grey={bot} style:background-image={picture}>
    {#if !background}<SkinBand seed={seed ?? id} {tier} {heat} />{/if}
  </div>
  <header>
    <span class="disc rides" class:square={bot}>
      <Avatar {id} {name} size={64} {src} {speaking} dim={away} {bot} />
    </span>
    <div class="who">
      <h3 class="truncate selectable">{name}</h3>
      <p class="hint key">
        <span class="mono" title={fullKey}>{key}</span>
        {#if role}<span>{role}</span>{/if}
        {#each groups as g (g.name)}
          <span class="swatch small" title={g.name} style:background={cssColour(g.color)}></span>
        {/each}
      </p>
    </div>
  </header>
  <p class="status" class:live data-testid="card-status">{status}</p>
  {#if actions}
    <div class="actions">{@render actions()}</div>
  {/if}
  {#if extra}{@render extra()}{/if}
</article>

<style>
  .card {
    width: min(300px, calc(100vw - 2 * var(--s2)));
    display: grid;
    /* One column, as wide as the card and no wider: a row of buttons too long for it gives
       way, and nothing after it runs out under the padding. */
    grid-template-columns: minmax(0, 1fr);
    gap: var(--s3);
    padding: var(--s4);
    overflow: hidden;
  }

  /* The picture runs to the card's edges, and the disc rides its lower edge (L6). */
  .band {
    height: 96px;
    margin: calc(-1 * var(--s4)) calc(-1 * var(--s4)) 0;
    background-color: var(--surface-rail);
    background-size: cover;
    background-position: center;
  }

  /* Half of the disc is on the picture; the name starts under it, never on it. */
  header {
    /* Over the picture, which is a layer of its own. */
    position: relative;
    display: flex;
    align-items: flex-start;
    gap: var(--s3);
    min-width: 0;
    margin-top: calc(-1 * var(--s3) - 32px);
  }

  .who {
    min-width: 0;
    display: grid;
    gap: 2px;
    margin-top: calc(32px + var(--s1));
  }

  .disc {
    flex: none;
    display: grid;
    border-radius: 50%;
    background: var(--surface);
  }

  .disc.square {
    border-radius: var(--radius-s);
  }

  /* A bot carries no colour, on its card either. */
  .band.grey {
    filter: grayscale(1);
  }

  h3 {
    margin: 0;
    font-size: var(--fs-l);
    font-weight: var(--w-strong);
    line-height: 1.3;
  }

  .key {
    display: flex;
    align-items: center;
    gap: var(--s2);
  }

  .mono {
    font-family: var(--mono);
  }

  .status {
    color: var(--text-2);
  }

  .status.live {
    color: var(--live);
  }

  .actions {
    display: flex;
    gap: var(--s2);
  }

  /* The buttons share the row evenly and give way before the card does; a word too long for
     its share is cut by whoever wraps it in .truncate (PersonCard.svelte). */
  .actions :global(.btn) {
    flex: 1 1 0;
    min-width: 0;
    padding: 0 var(--s2);
  }

  .actions :global(.icon-btn) {
    width: var(--h-control);
    height: var(--h-control);
  }
</style>
