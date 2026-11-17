<script lang="ts">
  import { app } from '../lib/app.svelte';
  import { initials } from '../lib/util';
  import Icon from './Icon.svelte';
</script>

<nav class="rail scroll" aria-label="Servers">
  {#each app.servers as s (s.base)}
    <button
      class="server"
      class:active={s.base === app.activeBase}
      class:away={s.status !== 'ready'}
      title={s.name}
      aria-label={s.name}
      aria-current={s.base === app.activeBase ? 'true' : undefined}
      data-testid="server-{s.host}"
      onclick={() => app.selectServer(s.base)}
    >
      {#if s.iconUrl}
        <img class="icon" src={s.iconUrl} alt="" draggable="false" />
      {:else}
        <span class="glyph">{initials(s.name)}</span>
      {/if}
      {#if s.mentionTotal > 0}
        <span class="count" aria-label="{s.mentionTotal} mentions">{s.mentionTotal}</span>
      {:else if s.hasUnread && s.base !== app.activeBase}
        <span class="dot" aria-label="Unread messages"></span>
      {/if}
    </button>
  {/each}
  <button
    class="server add"
    title="Add a server"
    aria-label="Add a server"
    data-testid="add-server"
    onclick={() => (app.dialog = { kind: 'add-server' })}
  >
    <Icon name="plus" />
  </button>
</nav>

<style>
  .icon {
    width: 100%;
    height: 100%;
    border-radius: inherit;
    object-fit: cover;
  }

  .count {
    position: absolute;
    right: -2px;
    bottom: -2px;
    min-width: 18px;
    height: 18px;
    padding: 0 5px;
    border-radius: var(--radius-full);
    font-size: var(--fs-s);
    line-height: 18px;
    text-align: center;
    color: var(--on-accent);
    background: var(--accent);
  }

  .rail {
    display: flex;
    flex-direction: column;
    align-items: center;
    gap: var(--s2);
    padding: var(--s2) 0;
    background: var(--surface-rail);
    scrollbar-width: none;
  }

  .server {
    position: relative;
    display: grid;
    place-items: center;
    width: 40px;
    height: 40px;
    flex: none;
    border-radius: 50%;
    color: var(--text-2);
    transition:
      background var(--dur) var(--ease),
      color var(--dur) var(--ease);
  }

  .server:hover {
    background: var(--fill);
    color: var(--text);
  }

  .server.active {
    background: var(--fill);
    color: var(--text);
  }

  .server.away .glyph {
    opacity: 0.45;
  }

  .server.add {
    color: var(--text-3);
  }

  .glyph {
    font-size: var(--fs-s);
    font-weight: var(--w-strong);
  }

  .dot {
    position: absolute;
    top: 4px;
    right: 4px;
    width: 6px;
    height: 6px;
    border-radius: 50%;
    background: var(--accent);
  }
</style>
