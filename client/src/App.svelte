<script lang="ts">
  import { app } from './lib/app.svelte';
  import { t } from './lib/i18n.svelte';
  import { applyTheme, followTheme } from './lib/themes';
  import Chat from './components/Chat.svelte';
  import ConnState from './components/ConnState.svelte';
  import GamePanel from './components/GamePanel.svelte';
  import Dialogs from './components/Dialogs.svelte';
  import Members from './components/Members.svelte';
  import Pokes from './components/Pokes.svelte';
  import ServerRail from './components/ServerRail.svelte';
  import Sidebar from './components/Sidebar.svelte';
  import T from './components/T.svelte';
  import Welcome from './components/Welcome.svelte';

  const conn = $derived(app.active);
  const channel = $derived(conn?.status === 'ready' ? conn.channel(conn.activeChannel) : undefined);

  // The tab says how many messages are waiting that mention you.
  $effect(() => {
    const n = app.mentionTotal;
    document.title = n > 0 ? `(${n}) Schatter` : 'Schatter';
  });

  // The page wears the chosen theme and accent. theme.js has set them once
  // already, before the first paint; from here on they follow the settings.
  followTheme();
  $effect(() => {
    const accent = app.settings.data.accent;
    applyTheme(app.settings.data.theme, accent ? { hue: accent.hue, chroma: accent.chroma } : null);
  });

  // Speaking counts as being there, like typing and clicking do.
  $effect(() => {
    if (app.voice.micOpen && app.voice.status === 'connected' && !app.voice.muted) app.noteActive();
  });

  // The tab icon gets a red dot while this tab sends your microphone or your screen.
  $effect(() => {
    const voice = app.voice;
    const live = voice.status === 'connected' && ((!voice.muted && !voice.silenced) || voice.sharing);
    document.getElementById('favicon')?.setAttribute('href', live ? '/favicon-live.svg' : '/favicon.svg');
  });
</script>

<svelte:window onkeydown={() => app.noteActive()} onpointerdown={() => app.noteActive()} />

{#if !app.identity.name}
  <Welcome />
{:else}
  <div
    class="shell"
    class:nav-open={app.drawer === 'nav'}
    class:members-open={app.drawer === 'members'}
    class:members-hidden={app.settings.data.membersFolded || !conn || conn.status !== 'ready'}
    class:gaming={app.game !== null}
  >
    <div class="nav">
      <ServerRail />
      <Sidebar {conn} />
    </div>

    <main>
      {#if conn && channel}
        {#key conn.base}
          <Chat {conn} {channel} />
        {/key}
      {:else}
        <ConnState {conn} />
      {/if}
    </main>

    {#if app.game}
      <aside class="game-panel">
        {#key app.game}
          <GamePanel game={app.game} />
        {/key}
      </aside>
    {/if}
    {#if conn && conn.status === 'ready'}
      <aside class="members">
        <Members {conn} />
      </aside>
    {/if}

    {#if app.drawer !== 'none'}
      <button class="veil" aria-label={t('sidebar.app.closePanel')} onclick={() => (app.drawer = 'none')}></button>
    {/if}
  </div>
{/if}

{#if app.desktopNotice}
  {@const n = app.desktopNotice}
  <p class="update" role="status" data-testid="desktop-notice">
    <span>
      <T k="sidebar.app.desktopNotice" params={{ version: n.version, server: n.server }}>
        {#snippet link(words: string)}<a href={n.href} target="_blank" rel="noopener" onclick={() => app.noticed(n.base, n.version)}>{words}</a>{/snippet}
      </T>
    </span>
    <button class="btn" onclick={() => app.noticed(n.base, n.version)}>{t('sidebar.dismiss')}</button>
  </p>
{/if}

{#if app.updateReady}
  <p class="update" role="status" data-testid="update-notice">
    <span>{t('sidebar.app.updateReady')}</span>
    <button class="btn primary" onclick={() => location.reload()}>{t('sidebar.app.reload')}</button>
    <button class="btn" onclick={() => app.putOffUpdate()}>{t('sidebar.app.later')}</button>
  </p>
{/if}

<Pokes />

<Dialogs />

<style>
  .update {
    position: fixed;
    /* At the top: at the bottom it would lie on the message field. */
    top: var(--s4);
    left: 50%;
    transform: translateX(-50%);
    z-index: var(--z-drawer);
    display: flex;
    align-items: center;
    gap: var(--s3);
    padding: var(--s2) var(--s4);
    border-radius: var(--radius);
    background: var(--surface);
    box-shadow:
      0 0 0 1px var(--ring),
      var(--shadow);
    font-size: var(--fs-s);
  }

  .shell {
    display: grid;
    grid-template-columns: auto minmax(0, 1fr) auto;
    height: 100dvh;
    position: relative;
  }

  .nav {
    display: grid;
    grid-template-columns: 64px 256px;
    min-height: 0;
  }

  main {
    min-width: 0;
    min-height: 0;
    display: flex;
    flex-direction: column;
    background: var(--surface);
  }

  .members {
    width: 224px;
    min-height: 0;
    background: var(--surface-side);
  }

  .members-hidden .members {
    display: none;
  }

  /* A game takes the place of the members, who lie over the channel when asked for. */
  .gaming {
    grid-template-columns: auto minmax(0, 1fr) auto;
  }
  .game-panel {
    /* What the window spares after the sidebar and a channel still worth reading, within reason. */
    width: clamp(480px, calc(100vw - 700px), 1100px);
    min-height: 0;
    overflow: auto;
  }
  .gaming .members {
    display: none;
    position: absolute;
    inset: 0 0 0 auto;
    z-index: var(--z-drawer);
    animation: slide-left var(--dur) var(--ease);
  }
  .gaming.members-open .members {
    display: block;
  }
  .gaming.members-open .veil {
    display: block;
    position: absolute;
    inset: 0;
    z-index: var(--z-scrim);
    background: var(--veil);
    border-radius: 0;
  }

  .veil {
    display: none;
  }

  @media (max-width: 1040px) {
    /* No room beside the channel: the game lies over it, closed with its button. */
    .game-panel {
      position: absolute;
      inset: 0 0 0 auto;
      width: min(100%, 720px);
      z-index: var(--z-drawer);
    }
    .members {
      display: none;
      position: absolute;
      inset: 0 0 0 auto;
      z-index: var(--z-drawer);
      animation: slide-left var(--dur) var(--ease);
    }

    .members-open .members {
      display: block;
    }

    .members-open .veil {
      display: block;
      position: absolute;
      inset: 0;
      z-index: var(--z-scrim);
      background: var(--veil);
      border-radius: 0;
    }
  }

  @media (max-width: 760px) {
    .shell {
      grid-template-columns: minmax(0, 1fr);
    }

    .nav {
      display: none;
      position: absolute;
      inset: 0 auto 0 0;
      z-index: var(--z-drawer);
      max-width: calc(100vw - 48px);
      animation: slide-right var(--dur) var(--ease);
    }

    .nav-open .nav {
      display: grid;
    }

    .nav-open .veil {
      display: block;
      position: absolute;
      inset: 0;
      z-index: var(--z-scrim);
      background: var(--veil);
      border-radius: 0;
    }
  }

  @keyframes slide-left {
    from {
      transform: translateX(16px);
      opacity: 0;
    }
  }

  @keyframes slide-right {
    from {
      transform: translateX(-16px);
      opacity: 0;
    }
  }
</style>
