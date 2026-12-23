<script lang="ts">
  // Under a message that carries an invitation to a game: a button to join,
  // or why there is none. Only one its author signed is an invitation: the
  // server could otherwise invite in anyone's name.
  import { app } from '../lib/app.svelte';
  import { t } from '../lib/i18n.svelte';
  import { invitationIn, playable } from '../lib/game/invitation';
  import type { ServerConn, UiMessage } from '../lib/server.svelte';

  let { conn, m }: { conn: ServerConn; m: UiMessage } = $props();

  const invitation = $derived(m.verified === true && !m.pending ? invitationIn(m.meta, m.channel) : null);

  // Which games this client has is known once their modules are loaded.
  $effect(() => {
    if (invitation && app.gameHashes === null) void app.loadGames();
  });

  const game = $derived(invitation && app.gameHashes ? playable(invitation, app.gameHashes) : null);

  const note = $derived.by(() => {
    if (!invitation) return null;
    if (!conn.has('table')) return t('games.note.off');
    if (conn.isGuest) return t('games.note.guest');
    if (app.gameHashes !== null && !game) return t('games.note.missing');
    if (m.author === conn.me?.id) return t('games.note.mine');
    if (app.atTableOf(conn, invitation.table)) return t('games.note.here');
    return null;
  });
</script>

{#if invitation}
  <div class="invite" data-testid="game-invitation" data-table={invitation.table} data-game={game?.id ?? ''}>
    {#if note}
      <span class="hint">{note}</span>
    {:else}
      <button
        class="btn primary"
        data-testid="game-join"
        disabled={!game}
        onclick={() => game && app.joinTable(conn, invitation, game)}
      >
        {t('games.join')}
      </button>
    {/if}
  </div>
{/if}

<style>
  .invite {
    display: flex;
    padding-top: var(--s1);
  }
</style>
