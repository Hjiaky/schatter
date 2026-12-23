<script lang="ts">
  // The games, behind one button in the channel's header: the list of them, and for the one
  // picked what starts it, here or with the channel; what joins one; or what there is to do
  // about the one being played. Every game and everything about it is reached from here,
  // without a key to know. The list is `GAMES`: a game more is a row more.
  import { app } from '../lib/app.svelte';
  import { t, tn } from '../lib/i18n.svelte';
  import { dismissable } from '../lib/actions';
  import { GAMES, type GameInfo } from '../lib/game/games';
  import { invitationIn, playable } from '../lib/game/invitation';
  import type { Channel } from '../lib/protocol';
  import type { ServerConn } from '../lib/server.svelte';
  import Icon from './Icon.svelte';

  let { conn, channel }: { conn: ServerConn; channel: Channel } = $props();

  let open = $state(false);
  let button: HTMLButtonElement | undefined = $state();

  // Which games this client has is known once their modules are loaded.
  $effect(() => {
    if (open && app.gameHashes === null) void app.loadGames();
  });

  // The newest invitation in this channel this client can join: signed by its author, someone
  // else's, for a game it has, at a table it is not at.
  const joinable = $derived.by(() => {
    const hashes = app.gameHashes;
    if (!conn.has('table') || conn.isGuest || !hashes) return null;
    const items = conn.logs[channel.id]?.items ?? [];
    for (let i = items.length - 1; i >= 0; i--) {
      const m = items[i];
      if (m.verified !== true || m.pending) continue;
      const invitation = invitationIn(m.meta, m.channel);
      if (!invitation || m.author === conn.me?.id || app.atTableOf(conn, invitation.table)) continue;
      const game = playable(invitation, hashes);
      if (game) return { invitation, game };
    }
    return null;
  });

  const waiting = $derived(app.waitingFor);

  const seatsOf = (game: GameInfo) =>
    game.seats.min === game.seats.max
      ? tn('games.seats', game.seats.min)
      : t('games.seatsRange', { min: game.seats.min, max: game.seats.max });

  function act(f: () => void) {
    open = false;
    f();
  }

  function seats(game: GameInfo, by: number) {
    app.gameSeats[game.id] = Math.min(game.seats.max, Math.max(game.seats.min, app.seatsFor(game) + by));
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
      {#if waiting}
        <span class="label head">{t(`games.name.${waiting.game.id}`)}</span>
        <p class="hint" data-testid="game-waiting">{t('games.waitingJoin', { here: waiting.here, seats: waiting.seats })}</p>
        <button class="menu-item" role="menuitem" data-testid="game-close" onclick={() => act(() => app.closeGame())}>
          {t('games.leave')}
        </button>
      {:else if app.game}
        <span class="label head">{t(`games.name.${app.game.where.game}`)}</span>
        <button class="menu-item" role="menuitem" data-testid="game-sound-menu" onclick={() => act(() => app.toggleGameSound())}>
          {app.gameSound ? t('games.soundTurnOff') : t('games.soundTurnOn')}
        </button>
        <button class="menu-item" role="menuitem" data-testid="game-close" onclick={() => act(() => app.closeGame())}>
          {t('games.close')}
        </button>
      {:else}
        <span class="label head">{t('games.menu')}</span>
        {#if !conn.has('table')}
          <!-- Said, not hidden: someone invited elsewhere should learn why there is no way to play here. -->
          <p class="hint">{t('games.off')}</p>
          {#if conn.canSwitchTables}
            <button class="menu-item" role="menuitem" data-testid="tables-on" onclick={() => act(() => conn.setTables(true))}>
              {t('games.switchOn')}
            </button>
          {/if}
        {:else if joinable}
          {@const found = joinable}
          <button
            class="menu-item"
            role="menuitem"
            data-testid="game-join-newest"
            onclick={() => act(() => app.joinTable(conn, found.invitation, found.game))}
          >
            {GAMES.length > 1 ? t('games.joinNewestOf', { game: t(`games.name.${found.game.id}`) }) : t('games.joinNewest')}
          </button>
        {/if}
        <ul class="list">
          {#each GAMES as game (game.id)}
            {@const picked = app.gamePick === game.id}
            <li class:picked>
              <button
                class="menu-item game"
                role="menuitemradio"
                aria-checked={picked}
                data-testid="game-pick-{game.id}"
                onclick={() => (app.gamePick = game.id)}
              >
                <span class="name">{t(`games.name.${game.id}`)}</span>
                <span class="seats">{seatsOf(game)}</span>
              </button>
              {#if picked}
                <div class="picked-game" data-testid="game-picked" data-game={game.id}>
                  <p class="hint">{t(`games.about.${game.id}`)}</p>
                  {#if game.seats.max > game.seats.min}
                    {@const n = app.seatsFor(game)}
                    <div class="stepper">
                      <span class="hint">{t('games.players')}</span>
                      <button
                        class="icon-btn"
                        aria-label={t('games.fewer')}
                        title={t('games.fewer')}
                        data-testid="game-seats-fewer"
                        disabled={n <= game.seats.min}
                        onclick={() => seats(game, -1)}>−</button
                      >
                      <output data-testid="game-seats">{n}</output>
                      <button
                        class="icon-btn"
                        aria-label={t('games.more')}
                        title={t('games.more')}
                        data-testid="game-seats-more"
                        disabled={n >= game.seats.max}
                        onclick={() => seats(game, 1)}>+</button
                      >
                    </div>
                  {/if}
                  {#if conn.has('table') && !conn.isGuest}
                    <button class="menu-item" role="menuitem" data-testid="game-invite" onclick={() => act(() => void app.invite(conn, channel.id, game))}>
                      {t('games.invite')}
                    </button>
                  {/if}
                  <button class="menu-item" role="menuitem" data-testid="game-here" onclick={() => act(() => void app.playHere(game))}>
                    {t('games.playHere')}
                  </button>
                </div>
              {/if}
            </li>
          {/each}
        </ul>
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
    width: 320px;
    max-height: min(70vh, 560px);
    overflow-y: auto;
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

  /* The games: a row each, and under the one picked what can be done with it. */
  .list {
    list-style: none;
    margin: 0;
    padding: 0;
  }

  .list li.picked {
    margin: var(--s1) 0;
    border-radius: var(--radius);
    background: var(--surface-rail);
  }

  .game {
    display: flex;
    align-items: baseline;
    gap: var(--s2);
    width: 100%;
  }

  .game .name {
    flex: 1;
    min-width: 0;
    text-align: start;
    font-weight: var(--w-strong);
  }

  .picked .game .name {
    color: var(--accent);
  }

  .game .seats {
    flex: none;
    color: var(--text-3);
    font-size: var(--fs-s);
  }

  .picked-game {
    padding: 0 0 var(--s1);
  }

  .stepper {
    display: flex;
    align-items: center;
    gap: var(--s1);
    padding: 0 var(--s2) var(--s1);
  }

  .stepper .hint {
    flex: 1;
    padding: 0;
  }

  .stepper output {
    min-width: 2ch;
    text-align: center;
    font-variant-numeric: tabular-nums;
  }
</style>
