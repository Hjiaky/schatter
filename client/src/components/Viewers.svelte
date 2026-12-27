<script lang="ts">
  import { t } from '../lib/i18n.svelte';
  import type { ServerConn } from '../lib/server.svelte';
  import Icon from './Icon.svelte';

  /**
   * Who watches the screen of `user`, or their `camera`: a count in the top right corner, the names
   * on hover or focus. A camera nobody watches says nothing: there are many, and small.
   */
  let { user, conn, camera = false }: { user: string; conn: ServerConn; camera?: boolean } = $props();

  const names = $derived(((camera ? conn.voice[user]?.camera_viewers : conn.voice[user]?.viewers) ?? []).map((id) => conn.memberName(id)));
</script>

{#if !camera || names.length}
  <div class="viewers">
    <button
      type="button"
      class="count"
      data-testid="{camera ? 'camera-' : ''}viewers-{user}"
      aria-label={names.length ? t('people.viewers.watching', { names: names.join(', ') }) : t('people.viewers.none')}
    >
      <Icon name="eye" size={14} />
      {names.length}
    </button>
    {#if names.length}
      <!-- The button's label says the same. -->
      <span class="names scroll" data-testid="viewer-names-{user}" aria-hidden="true">
        {#each names as name, i (i)}
          <span>{name}</span>
        {/each}
      </span>
    {/if}
  </div>
{/if}

<style>
  /* Lies over the whole picture and lets the pointer through, so that the names are measured
     against the picture: placed under the count itself they got the count's width, and a name
     was cut to its first letter. */
  .viewers {
    position: absolute;
    inset: 0;
    z-index: var(--z-raised);
    pointer-events: none;
  }

  .count {
    position: absolute;
    top: var(--s2);
    right: var(--s2);
    display: flex;
    align-items: center;
    gap: var(--s1);
    height: var(--h-count);
    padding: 0 var(--s2);
    border-radius: var(--radius-full);
    font-size: var(--fs-s);
    color: var(--on-media);
    background: var(--media-scrim);
    cursor: default;
    pointer-events: auto;
  }

  /* The gap down to the names belongs to the count, so the pointer can cross it to scroll them. */
  .count::after {
    content: '';
    position: absolute;
    inset: 100% 0 auto;
    height: var(--s1);
  }

  /* As wide as the longest name, as tall as all of them; within the picture a long name wraps
     and many names scroll. */
  .names {
    display: none;
    position: absolute;
    top: calc(var(--s2) + var(--h-count) + var(--s1));
    right: var(--s2);
    width: max-content;
    max-width: min(280px, 100% - 2 * var(--s2));
    max-height: calc(100% - 2 * var(--s2) - var(--h-count) - var(--s1));
    padding: var(--s1) var(--s2);
    border-radius: var(--radius-s);
    font-size: var(--fs-s);
    text-align: left;
    overflow-wrap: anywhere;
    color: var(--on-media);
    background: var(--media-scrim);
    scrollbar-color: var(--on-media) transparent;
    pointer-events: auto;
  }

  .names span {
    display: block;
  }

  .count:hover + .names,
  .count:focus + .names,
  .names:hover {
    display: block;
  }
</style>
