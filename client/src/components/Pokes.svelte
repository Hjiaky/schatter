<script lang="ts">
  import { app } from '../lib/app.svelte';
  import { t, tn } from '../lib/i18n.svelte';
  import { entryKey } from '../lib/inbox';
  import { kindName } from '../lib/mls/words';
  import { person } from '../lib/people.svelte';
  import Avatar from './Avatar.svelte';

  // Pokes of every server: someone wants our attention wherever we look.
  const pokes = $derived(app.servers.flatMap((conn) => conn.pokes.map((poke) => ({ conn, poke }))));
  // And cases that came, by time in voice or from the owner: said once, quietly, with the way
  // to them. Looked at or put away, the notice is gone until more come.
  const cases = $derived(
    app.servers.flatMap((conn) => {
      const gain = conn.caseGain;
      return gain && conn.has('cases') && gain.serial !== (app.caseNewsSeen[conn.base] ?? 0) ? [{ conn, gain }] : [];
    }),
  );
  // A device of one's own that is new: said on every other, since it may be somebody else's hand.
  const fresh = $derived(app.servers.flatMap((conn) => conn.enc.fresh.map((device) => ({ conn, device }))));
</script>

{#if pokes.length > 0 || cases.length > 0 || fresh.length > 0}
  <div class="pokes">
    {#each fresh as { conn, device } (conn.base + device.key)}
      <div class="poke long" role="alert" data-testid="new-device">
        <div class="words">
          <p class="who">{t('encrypted.ownNew', { kind: kindName(device.kind) })}{app.servers.length > 1 ? ` · ${conn.name}` : ''}</p>
          <p class="hint">{t('encrypted.ownNewWhy')}</p>
        </div>
        <button
          class="btn"
          onclick={() => {
            conn.enc.saw(device.key);
            app.dialog = { kind: 'settings', tab: 'profile' };
          }}>{t('encrypted.own')}</button
        >
        <button class="btn quiet" data-testid="new-device-dismiss" onclick={() => conn.enc.saw(device.key)}>{t('sidebar.dismiss')}</button>
      </div>
    {/each}
    {#each cases as { conn, gain } (conn.base)}
      <div class="poke" role="status" data-testid="case-news" data-by={gain.by}>
        <div class="words">
          <p class="who">
            {#if app.servers.length > 1}
              {tn(gain.by === 'gift' ? 'cases.news.giftOn' : 'cases.news.timeOn', gain.n, { server: conn.name })}
            {:else}
              {tn(gain.by === 'gift' ? 'cases.news.gift' : 'cases.news.time', gain.n)}
            {/if}
          </p>
        </div>
        <button
          class="btn"
          data-testid="case-news-show"
          onclick={() => {
            if (app.active !== conn) app.selectServer(conn.base);
            app.openCollection(conn);
          }}
        >
          {t('cases.news.show')}
        </button>
        <button class="btn quiet" data-testid="case-news-dismiss" onclick={() => app.sawCaseNews(conn)}>
          {t('sidebar.dismiss')}
        </button>
      </div>
    {/each}
    {#each pokes as { conn, poke } (conn.base + poke.id)}
      {@const member = conn.members[poke.from]}
      <div class="poke" role="alert" data-testid="poke">
        <button class="from" data-testid="poke-from" aria-label={conn.memberName(poke.from)} use:person={{ conn, id: poke.from }}>
          <Avatar id={poke.from} name={conn.memberName(poke.from)} size={32} src={conn.pictureUrl(member?.avatar)} bot={conn.isBot(poke.from)} />
        </button>
        <div class="words">
          <p class="who truncate">
            {app.servers.length > 1
              ? t('people.poke.titleOn', { name: conn.memberName(poke.from), server: conn.name })
              : t('people.poke.titleHere', { name: conn.memberName(poke.from) })}
          </p>
          {#if poke.text}
            <p class="text" data-testid="poke-message">{poke.text}</p>
          {/if}
        </div>
        <button class="btn quiet" data-testid="poke-dismiss" onclick={() => {
            conn.dismissPoke(poke.id);
            app.inbox.markRead(entryKey({ kind: 'poke', base: conn.base, channel: '', msg: poke.id, from: poke.from, emoji: '' }));
          }}>
          {t('sidebar.dismiss')}
        </button>
      </div>
    {/each}
  </div>
{/if}

<style>
  .pokes {
    position: fixed;
    /* At the top, like the other notices: at the bottom it would lie on the message field. */
    top: var(--s4);
    left: 50%;
    transform: translateX(-50%);
    z-index: var(--z-drawer);
    display: grid;
    gap: var(--s2);
    width: min(420px, calc(100vw - 2 * var(--s4)));
  }

  .poke {
    display: flex;
    align-items: center;
    gap: var(--s3);
    padding: var(--s3) var(--s3) var(--s3) var(--s4);
    border-radius: var(--radius);
    background: var(--surface);
    box-shadow:
      0 0 0 1px var(--ring),
      var(--shadow);
    animation: knock var(--dur) var(--ease);
  }

  .from {
    flex: none;
    display: grid;
    border-radius: var(--radius-full);
  }

  .words {
    display: grid;
    gap: var(--s1);
    min-width: 0;
    flex: 1;
  }

  .who {
    margin: 0;
    font-weight: var(--w-strong);
  }

  .text {
    margin: 0;
    color: var(--text-2);
    overflow-wrap: anywhere;
  }

  @keyframes knock {
    from {
      transform: translateY(-8px);
      opacity: 0;
    }
  }

  @media (prefers-reduced-motion: reduce) {
    .poke {
      animation: none;
    }
  }

  /* More to say than a line: the buttons stand below it. */
  .long {
    flex-wrap: wrap;
    justify-content: flex-end;
  }

  .long .words {
    flex: 1 1 100%;
  }
</style>
