<script lang="ts" module>
  import type { Item, Tier } from '../lib/skin';

  /** An item on the shelf: what it is to the server, how it looks, and what is said of it. */
  export interface Shelved {
    id: string;
    look: Item;
    tier: Tier;
    /** Its finish in words, its pattern number, and its heat as it is written. */
    finish: string;
    pattern: number;
    heat: string;
  }
</script>

<script lang="ts">
  // The items someone has, as a grid of small pictures to choose from. There may be hundreds
  // (a server holds a member to 640), and a picture is a drawing of its own: so only the rows
  // in view are there at all, with a row to spare above and below, and the rest is height.
  // Small pictures stand still (`SkinBand still`); the one that moves is the chosen one, large,
  // beside the grid (Collection.svelte). docs/design/identity.md, section 9.3.
  import { t } from '../lib/i18n.svelte';
  import { TIER_COLOUR } from '../lib/skin';
  import SkinBand from './SkinBand.svelte';

  let {
    items,
    chosen = $bindable(null),
    worn,
    picking,
  }: {
    items: Shelved[];
    /** The id of the item that was picked, to look at and to act on. */
    chosen?: string | null;
    /** The id of the item on the card. */
    worn?: string;
    /** Several are picked, to be fused (Crucible.svelte): those taken off the shelf, and what a press does; none on the card, none while `locked`, and while it is `full` none but those in it: a press on one is still told, so that it can be said why. */
    picking?: { taken: Set<string>; locked: boolean; full: boolean; toggle: (id: string, band: Element | null) => void };
  } = $props();

  /** A tile is at least this wide; the gap between two; what stands under a picture (its tier's colour, two lines). */
  const LEAST = 132;
  const GAP = 8;
  const UNDER = 48;
  /** Rows kept ready above and below what is in view. */
  const SPARE = 2;

  let box = $state<HTMLElement>();
  let width = $state(0);
  /** The part of the grid's height that is in view, in pixels from its top. */
  let view = $state({ top: 0, bottom: 600 });

  const columns = $derived(Math.max(1, Math.floor((width + GAP) / (LEAST + GAP))));
  const tile = $derived(Math.max(1, (width - (columns - 1) * GAP) / columns));
  /** A row and the gap under it. */
  const pitch = $derived(Math.round((tile * 96) / 300) + UNDER + GAP);
  const rows = $derived(Math.ceil(items.length / columns));
  const first = $derived(Math.max(0, Math.min(rows - 1, Math.floor(view.top / pitch) - SPARE)));
  const last = $derived(Math.max(first, Math.min(rows - 1, Math.floor(view.bottom / pitch) + SPARE)));
  const tracks = $derived(`repeat(${columns}, minmax(0, 1fr))`);
  const shown = $derived(width > 0 ? items.slice(first * columns, (last + 1) * columns) : []);

  // What is in view: the grid's own box, cut by whatever scrolls around it and by the window.
  function look() {
    if (!box) return;
    const mine = box.getBoundingClientRect();
    const around = box.closest('.scroll')?.getBoundingClientRect();
    const top = Math.max(around?.top ?? 0, 0);
    const bottom = Math.min(around?.bottom ?? window.innerHeight, window.innerHeight);
    const next = { top: Math.max(0, top - mine.top), bottom: Math.max(0, bottom - mine.top) };
    if (next.top !== view.top || next.bottom !== view.bottom) view = next;
  }

  $effect(() => {
    if (!box) return;
    const watch = new ResizeObserver(() => {
      width = box?.clientWidth ?? 0;
      look();
    });
    watch.observe(box);
    return () => watch.disconnect();
  });
  // Fewer or more items move what is in view without anything scrolling.
  $effect(() => {
    void items.length;
    look();
  });

  const said = (item: Shelved) =>
    t(item.id === worn ? 'cases.item.saidWorn' : 'cases.item.said', {
      tier: t(`cases.tier.${item.tier}`),
      finish: item.finish,
      pattern: item.pattern,
      heat: item.heat,
    });
</script>

<svelte:window onscrollcapture={look} onresize={look} />

<ul
  class="grid"
  data-testid="items"
  data-count={items.length}
  bind:this={box}
  style:height="{Math.max(0, rows * pitch - GAP)}px"
  style:padding-top="{first * pitch}px"
  style:grid-template-columns={tracks}
  style:grid-auto-rows="{pitch - GAP}px"
>
  {#each shown as item, i (item.id)}
    <li aria-setsize={items.length} aria-posinset={first * columns + i + 1}>
      <button
        class="tile"
        class:worn={item.id === worn}
        class:taken={picking?.taken.has(item.id)}
        class:over={picking?.full && !picking.taken.has(item.id) && item.id !== worn}
        disabled={picking && (picking.locked || item.id === worn)}
        aria-disabled={picking?.full && !picking.taken.has(item.id) ? true : undefined}
        data-testid="item"
        data-item={item.id}
        data-tier={item.tier}
        aria-pressed={picking ? picking.taken.has(item.id) : item.id === chosen}
        aria-label={said(item)}
        onclick={(e) => {
          if (picking) picking.toggle(item.id, e.currentTarget.querySelector('.band'));
          else chosen = chosen === item.id ? null : item.id;
        }}
      >
        <span class="band"><SkinBand seed={item.look.seed} tier={item.look.tier} heat={item.look.heat} still /></span>
        <span class="rank" style:background={TIER_COLOUR[item.tier]}></span>
        <span class="words">
          <span class="truncate">{item.finish}</span>
          <span class="hint truncate">
            {#if item.id === worn}<span class="on" data-testid="item-worn">{t('cases.item.worn')}</span>{:else}{t('cases.item.short', { pattern: item.pattern, heat: item.heat })}{/if}
          </span>
        </span>
      </button>
    </li>
  {/each}
</ul>

<style>
  .grid {
    display: grid;
    gap: var(--s2);
    align-content: start;
    margin: 0;
    padding: 0;
    list-style: none;
    box-sizing: border-box;
  }

  li {
    display: grid;
    min-width: 0;
  }

  /* The picture, its tier's colour under it, and two lines: UNDER in the script is the last two. */
  .tile {
    position: relative;
    display: grid;
    grid-template-rows: minmax(0, 1fr) var(--s1) 44px;
    min-width: 0;
    border-radius: var(--radius-s);
    background: var(--surface-side);
    text-align: left;
    transition: background var(--dur) var(--ease);
  }

  .tile:hover:not(:disabled, .over) {
    background: var(--fill);
  }

  /* One that lies in the crucible has left its place here, which stays free for it. */
  .tile.taken .band,
  .tile.taken .rank {
    opacity: 0.12;
  }

  .tile.taken .words {
    opacity: 0.55;
  }

  /* The one on the card is barred, and says so: its picture is dimmed and not its words. */
  .tile.worn:disabled {
    opacity: 1;
  }

  .tile.worn:disabled .band,
  .tile.worn:disabled .rank {
    opacity: 0.4;
  }

  /* The crucible has no place left for it. */
  .tile.over {
    cursor: default;
  }

  .tile.over .band,
  .tile.over .rank {
    opacity: 0.45;
  }

  .tile.over .words {
    color: var(--text-2);
  }

  .tile:not(.taken)[aria-pressed='true'] {
    background: var(--fill-hover);
  }

  /* A ring laid over the tile, so that the ring of the keyboard's focus stays what it is
     everywhere. The one on the card is ours: the accent (L2). The one picked is where the eye is. */
  .tile.worn::after,
  .tile:not(.taken)[aria-pressed='true']::after {
    content: '';
    position: absolute;
    inset: 0;
    border-radius: inherit;
    box-shadow: inset 0 0 0 2px var(--accent);
    pointer-events: none;
  }

  .tile:not(.taken)[aria-pressed='true']::after {
    box-shadow: inset 0 0 0 2px var(--text);
  }

  .band {
    display: block;
    min-height: 0;
    overflow: hidden;
    border-radius: var(--radius-s) var(--radius-s) 0 0;
  }

  .words {
    display: grid;
    align-content: center;
    min-width: 0;
    padding: 0 var(--s2);
    font-size: var(--fs-s);
    line-height: 1.35;
  }

  .hint {
    font-variant-numeric: tabular-nums;
  }

  .on {
    color: var(--accent);
  }
</style>
