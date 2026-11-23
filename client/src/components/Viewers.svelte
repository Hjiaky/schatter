<script lang="ts">
  import { t } from '../lib/i18n.svelte';
  import type { ServerConn } from '../lib/server.svelte';
  import Icon from './Icon.svelte';

  /** Who watches the screen of `user`: a count in the top right corner, the names on hover or focus. */
  let { user, conn }: { user: string; conn: ServerConn } = $props();

  const names = $derived((conn.voice[user]?.viewers ?? []).map((id) => conn.memberName(id)));
</script>

<button
  type="button"
  class="viewers"
  data-testid="viewers-{user}"
  aria-label={names.length ? t('people.viewers.watching', { names: names.join(', ') }) : t('people.viewers.none')}
>
  <Icon name="eye" size={14} />
  {names.length}
  {#if names.length}
    <span class="names scroll">
      {#each names as name, i (i)}
        <span class="truncate">{name}</span>
      {/each}
    </span>
  {/if}
</button>

<style>
  .viewers {
    position: absolute;
    top: var(--s2);
    right: var(--s2);
    z-index: var(--z-raised);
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
  }

  .names {
    display: none;
    position: absolute;
    top: calc(100% + var(--s1));
    right: 0;
    max-width: 200px;
    max-height: 96px;
    padding: var(--s1) var(--s2);
    border-radius: var(--radius-s);
    text-align: left;
    background: var(--media-scrim);
  }

  .viewers:hover .names,
  .viewers:focus .names {
    display: grid;
  }
</style>
