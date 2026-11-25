<script lang="ts">
  // The games, behind one button in the channel's header: what starts one, joins one, or does
  // something about the one there is. Every game and everything about it is reached from here,
  // without a key to know.
  import { app } from '../lib/app.svelte';
  import { t } from '../lib/i18n.svelte';
  import { dismissable } from '../lib/actions';
  import { playable, readInvitation } from '../lib/game/invitation';
  import type { Channel } from '../lib/protocol';
  import type { ServerConn } from '../lib/server.svelte';
  import Icon from './Icon.svelte';

  let { conn, channel }: { conn: ServerConn; channel: Channel } = $props();

  let open = $state(false);
  let button: HTMLButtonElement | undefined = $state();

  // Which game this client has is known once the module is loaded.
  $effect(() => {
    if (open && app.poolHash === null) void app.loadGame();
  });

  // The newest invitation in this channel this client can join: signed by its author, someone
  // else's, for a game it has, at a table it is not at.
  const joinable = $derived.by(() => {
    if (!conn.has('table')) return null;
    const items = conn.logs[channel.id]?.items ?? [];
    for (let i = items.length - 1; i >= 0; i--) {
      const m = items[i];
      if (m.verified !== true || m.pending) continue;
      const invitation = readInvitation(m.meta);
      if (!invitation || m.author === conn.me?.id || app.atTableOf(conn, invitation.table)) continue;
      if (app.poolHash !== null && !playable(invitation, app.poolHash)) continue;
      return invitation;
    }
    return null;
  });

  function act(f: () => void) {
    open = false;
    f();
  }
</script>

<div class="anchor">
  <button
    class="icon-btn"
    class:on={open}
    class:playing={!!app.game || app.waitingAtTable}
    bind:this={button}
    aria-label={t('games.menu')}
    aria-haspopup="menu"
    aria-expanded={open}
    title={t('games.menu')}
    data-testid="games-menu"
    onclick={() => (open = !open)}
  >
    <Icon name="gamepad" />
  </button>
  {#if open}
    <div class="popover games" role="menu" data-testid="games" use:dismissable={{ close: () => (open = false), opener: button }}>
      <span class="label head">{t('games.pool')}</span>
      {#if app.waitingAtTable}
        <p class="hint" data-testid="game-waiting">{t('games.waitingJoin')}</p>
        <button class="menu-item" role="menuitem" data-testid="game-close" onclick={() => act(() => app.closeGame())}>
          {t('games.leave')}
        </button>
      {:else if app.game}
        <button class="menu-item" role="menuitem" data-testid="game-sound-menu" onclick={() => act(() => app.toggleGameSound())}>
          {app.gameSound ? t('games.soundTurnOff') : t('games.soundTurnOn')}
        </button>
        <button class="menu-item" role="menuitem" data-testid="game-close" onclick={() => act(() => app.closeGame())}>
          {t('games.close')}
        </button>
      {:else}
        {#if conn.has('table')}
          <button class="menu-item" role="menuitem" data-testid="game-invite" onclick={() => act(() => void app.inviteToPool(conn, channel.id))}>
            {t('games.invite')}
          </button>
          {#if joinable}
            {@const invitation = joinable}
            <button
              class="menu-item"
              role="menuitem"
              data-testid="game-join-newest"
              onclick={() => act(() => app.joinTable(conn, invitation.table, invitation.channel))}
            >
              {t('games.joinNewest')}
            </button>
          {/if}
        {:else}
          <!-- Said, not hidden: someone invited elsewhere should learn why there is no way to play here. -->
          <p class="hint">{t('games.off')}</p>
          {#if conn.canSwitchTables}
            <button class="menu-item" role="menuitem" data-testid="tables-on" onclick={() => act(() => conn.setTables(true))}>
              {t('games.switchOn')}
            </button>
          {/if}
        {/if}
        <button class="menu-item" role="menuitem" data-testid="game-here" onclick={() => act(() => void app.playHere())}>
          {t('games.playHere')}
        </button>
      {/if}
    </div>
  {/if}
</div>

<style>
  .anchor {
    position: relative;
    flex: none;
  }

  /* Open, or a game is on: the button says so in the accent. */
  .icon-btn.on,
  .icon-btn.playing {
    color: var(--accent);
  }

  .games {
    top: calc(100% + var(--s1));
    right: 0;
    width: 280px;
    padding: var(--s1);
  }

  .head {
    display: block;
    padding: var(--s2) var(--s2) var(--s1);
  }

  .hint {
    margin: 0;
    padding: var(--s1) var(--s2) var(--s2);
  }

  .games .menu-item {
    padding: 0 var(--s2);
  }
</style>
