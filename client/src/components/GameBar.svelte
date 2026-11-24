<script lang="ts">
  // What starts a game, at the foot of the sidebar: pool with the channel on
  // screen (where the server has tables), or two at this window; or what
  // closes the one there is.
  import { app } from '../lib/app.svelte';
  import { t } from '../lib/i18n.svelte';
  import type { ServerConn } from '../lib/server.svelte';

  let { conn }: { conn: ServerConn | null } = $props();

  const channel = $derived(conn?.status === 'ready' ? conn.channel(conn.activeChannel) : undefined);
</script>

<div class="games" data-testid="games">
  {#if app.waitingAtTable}
    <p class="hint" data-testid="game-waiting">{t('games.waitingJoin')}</p>
    <button class="btn quiet" data-testid="game-close" onclick={() => app.closeGame()}>{t('games.leave')}</button>
  {:else if app.game}
    <button class="btn quiet" data-testid="game-close" onclick={() => app.closeGame()}>{t('games.close')}</button>
  {:else}
    {#if conn && channel && channel.kind !== 'voice'}
      {#if conn.has('table')}
        <button class="btn quiet" data-testid="game-invite" onclick={() => void app.inviteToPool(conn, channel.id)}>
          {t('games.invite')}
        </button>
      {:else}
        <!-- Said, not hidden: someone invited elsewhere should learn why there is no way to play here. -->
        <p class="hint">{t('games.off')}</p>
        {#if conn.canSwitchTables}
          <button class="btn quiet" data-testid="tables-on" onclick={() => conn.setTables(true)}>
            {t('games.switchOn')}
          </button>
        {/if}
      {/if}
    {/if}
    <button class="btn quiet" data-testid="game-here" onclick={() => void app.playHere()}>{t('games.playHere')}</button>
  {/if}
</div>

<style>
  .games {
    display: flex;
    flex-direction: column;
    gap: var(--s1);
    padding: var(--s2) var(--s3);
  }
  .games .btn {
    justify-content: flex-start;
  }
  .hint {
    margin: 0;
    padding: 0 var(--s2);
  }
</style>
