<script lang="ts">
  import { app } from '../lib/app.svelte';
  import { t, tn } from '../lib/i18n.svelte';
  import type { ServerConn } from '../lib/server.svelte';
  import { initials } from '../lib/util';
  import ContextMenu, { ours, pointOf, type Point } from './ContextMenu.svelte';
  import Icon from './Icon.svelte';
  import ServerMenu from './ServerMenu.svelte';

  // A right click on a server opens its menu, the one behind the chevron of its name, without
  // switching to it.
  let menu = $state<{ conn: ServerConn; at: Point | null; anchor: HTMLElement } | null>(null);
</script>

<nav class="rail scroll" aria-label={t('sidebar.rail.servers')}>
  <button
    class="server dms"
    class:active={app.dmView}
    title={t('sidebar.section.directMessages')}
    aria-label={t('sidebar.section.directMessages')}
    aria-current={app.dmView ? 'true' : undefined}
    data-testid="rail-dms"
    onclick={() => app.openDms()}
  >
    <Icon name="chat" />
    {#if app.dmMentions > 0}
      <span class="count rides" aria-label={tn('sidebar.mentions', app.dmMentions)}>{app.dmMentions}</span>
    {:else if app.dmUnread && !app.dmView}
      <span class="dot" aria-label={t('sidebar.rail.unread')}></span>
    {/if}
  </button>
  <span class="rule" aria-hidden="true"></span>
  {#each app.servers as s (s.base)}
    <button
      class="server"
      class:active={!app.dmView && s.base === app.activeBase}
      class:away={s.status !== 'ready'}
      title={s.name}
      aria-label={s.name}
      aria-current={!app.dmView && s.base === app.activeBase ? 'true' : undefined}
      data-testid="server-{s.host}"
      onclick={() => app.openServer(s.base)}
      oncontextmenu={(e) => {
        if (!ours(e)) return;
        e.preventDefault();
        menu = { conn: s, at: pointOf(e), anchor: e.currentTarget };
      }}
    >
      {#if s.iconUrl}
        <img class="icon" src={s.iconUrl} alt="" draggable="false" />
      {:else}
        <span class="glyph">{initials(s.name)}</span>
      {/if}
      {#if s.channelMentions > 0}
        <span class="count rides" aria-label={tn('sidebar.mentions', s.channelMentions)}>{s.channelMentions}</span>
      {:else if s.channelsUnread && (app.dmView || s.base !== app.activeBase)}
        <span class="dot" aria-label={t('sidebar.rail.unread')}></span>
      {/if}
    </button>
  {/each}
  <button
    class="server add"
    title={t('sidebar.addServer')}
    aria-label={t('sidebar.addServer')}
    data-testid="add-server"
    onclick={() => (app.dialog = { kind: 'add-server' })}
  >
    <Icon name="plus" />
  </button>
</nav>

{#if menu && app.servers.includes(menu.conn)}
  {@const conn = menu.conn}
  <ContextMenu at={menu.at} anchor={menu.anchor} label={conn.name} testid="rail-menu" onclose={() => (menu = null)}>
    {#snippet children(pick)}
      <ServerMenu {conn} {pick} />
    {/snippet}
  </ContextMenu>
{/if}

<style>
  .icon {
    width: 100%;
    height: 100%;
    border-radius: inherit;
    object-fit: cover;
  }

  /* Centred on the rim of the round picture, cut out of the rail. */
  .count {
    --ground: var(--surface-rail);
    position: absolute;
    right: -3px;
    bottom: -3px;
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

  /* A server is round on the fill; the one in view is a square with round
     corners in the accent, as in the native client. */
  .server {
    position: relative;
    display: grid;
    place-items: center;
    width: 40px;
    height: var(--h-control);
    flex: none;
    border-radius: 50%;
    background: var(--fill);
    color: var(--text-2);
    transition:
      background var(--dur) var(--ease),
      color var(--dur) var(--ease),
      border-radius var(--dur) var(--ease);
  }

  .server:hover {
    background: var(--fill-hover);
    color: var(--text);
  }

  .server.active {
    border-radius: var(--radius-l);
    background: var(--accent);
    color: var(--on-accent);
  }

  .server.away .glyph {
    opacity: 0.45;
  }

  .server.add {
    background: none;
    color: var(--text-3);
  }

  .server.add:hover {
    background: var(--fill);
    color: var(--text);
  }

  /* Between the conversations and the servers. */
  .rule {
    flex: none;
    width: 24px;
    height: 2px;
    border-radius: var(--radius-xs);
    background: var(--fill);
  }

  .glyph {
    font-size: var(--fs-s);
    font-weight: var(--w-strong);
  }

  .dot {
    position: absolute;
    top: 4px;
    right: 4px;
  }
</style>
