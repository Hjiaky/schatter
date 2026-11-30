<script lang="ts">
  // PROTOTYPE, shown on the specimen page only. A person's card: who they are, what they are
  // doing, and what one does most with them. With a picture of their choosing behind the top,
  // or plain. The picture carries no writing, so no picture can make the card unreadable.
  import type { Snippet } from 'svelte';
  import Avatar from './Avatar.svelte';

  let {
    id,
    name,
    key,
    src,
    background,
    role,
    groups = [],
    status,
    live = false,
    speaking = false,
    away = false,
    actions,
    extra,
  }: {
    id: string;
    name: string;
    /** Their identity key, shortened. */
    key: string;
    /** Their picture. */
    src?: string;
    /** The picture they chose for their card; without one the card is plain. */
    background?: string;
    role?: string;
    groups?: { name: string; color: string }[];
    /** What they are doing, in a line. */
    status: string;
    /** That line is about now: in a call, speaking, sharing. */
    live?: boolean;
    speaking?: boolean;
    away?: boolean;
    actions?: Snippet;
    extra?: Snippet;
  } = $props();

  const picture = $derived(background ? `url(${JSON.stringify(background)})` : undefined);
</script>

<article class="float ground card" class:plain={!background} aria-label={name}>
  {#if background}
    <div class="band" style:background-image={picture}></div>
  {/if}
  <header>
    <span class="disc rides">
      <Avatar {id} {name} size={background ? 64 : 56} {src} {speaking} dim={away} />
    </span>
    <div class="who">
      <h3 class="truncate selectable">{name}</h3>
      <p class="hint key">
        <span class="mono">{key}</span>
        {#if role}<span>{role}</span>{/if}
        {#each groups as g (g.name)}
          <span class="swatch small" title={g.name} style:background={g.color}></span>
        {/each}
      </p>
    </div>
  </header>
  <p class="status" class:live role="status">{status}</p>
  {#if actions}
    <div class="actions">{@render actions()}</div>
  {/if}
  {#if extra}{@render extra()}{/if}
</article>

<style>
  .card {
    width: 300px;
    display: grid;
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

  header {
    display: flex;
    align-items: center;
    gap: var(--s3);
    min-width: 0;
  }

  /* Half of the disc is on the picture; the name starts under it, never on it. */
  .card:not(.plain) header {
    align-items: flex-start;
    margin-top: calc(-1 * var(--s3) - 32px);
  }

  .card:not(.plain) .who {
    margin-top: calc(32px + var(--s1));
  }

  .disc {
    flex: none;
    display: grid;
    border-radius: 50%;
    background: var(--surface);
  }

  .plain .disc {
    box-shadow: none;
  }

  .who {
    min-width: 0;
    display: grid;
    gap: 2px;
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

  .actions :global(.btn) {
    flex: 1;
  }

  .actions :global(.icon-btn) {
    width: var(--h-control);
    height: var(--h-control);
  }
</style>
