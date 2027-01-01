<script lang="ts">
  import { untrack } from 'svelte';
  import { apart } from './lib/apart.svelte';
  import { app } from './lib/app.svelte';
  import { wholeWhenCut } from './lib/actions';
  import { tabTitle } from './lib/attention';
  import { t } from './lib/i18n.svelte';
  import { applyTheme, followTheme } from './lib/themes';
  import Chat from './components/Chat.svelte';
  import ConnState from './components/ConnState.svelte';
  import CameraDialog from './components/CameraDialog.svelte';
  import Dialogs from './components/Dialogs.svelte';
  import Members from './components/Members.svelte';
  import PersonCard from './components/PersonCard.svelte';
  import Pokes from './components/Pokes.svelte';
  import ServerRail from './components/ServerRail.svelte';
  import Sidebar from './components/Sidebar.svelte';
  import T from './components/T.svelte';
  import Welcome from './components/Welcome.svelte';

  const conn = $derived(app.active);
  const channel = $derived(conn?.status === 'ready' ? conn.channel(conn.activeChannel) : undefined);
  const shown = $derived(app.inView?.channel);

  // A conversation opened from anywhere (a member's menu, a notification) shows the direct messages.
  $effect(() => {
    if (channel?.kind === 'dm' && conn) {
      app.dmView = true;
      app.noteDm(conn, channel.id);
    }
  });

  // What comes into view is read, and only that: a server gone to has a channel open that may not be the one shown.
  const looking = $derived(app.inView && `${app.inView.conn.base} ${app.inView.channel.id}`);
  $effect(() => {
    if (looking) untrack(() => app.dialog === null && app.markActiveRead());
  });

  // The tab says how many messages are waiting that mention you, and blinks while something
  // chosen in the settings wants you to look (lib/attention.ts).
  $effect(() => {
    document.title = tabTitle(app.mentionTotal, app.blinking, t('core.attention.title'));
  });

  // The page wears the chosen theme and accent. theme.js has set them once
  // already, before the first paint; from here on they follow the settings.
  followTheme();
  $effect(() => {
    const accent = app.settings.data.accent;
    applyTheme(app.settings.data.theme, accent ? { hue: accent.hue, chroma: accent.chroma } : null);
  });

  // Less motion, where the settings ask for it (base.css).
  $effect(() => {
    document.documentElement.toggleAttribute('data-less-motion', !!app.settings.data.lessMotion);
  });

  // A screen no longer watched, or no longer shared, takes its own window with it.
  $effect(() => apart.keep(Object.keys(app.voice.watching)));

  // Speaking counts as being there, like typing and clicking do.
  $effect(() => {
    if (app.voice.micOpen && app.voice.status === 'connected' && !app.voice.muted) app.noteActive();
  });

  // The tab icon gets a red dot while this tab sends your microphone, your screen or your camera.
  $effect(() => {
    const voice = app.voice;
    const live = voice.status === 'connected' && ((!voice.muted && !voice.silenced) || voice.sharing || voice.camera.on);
    document.getElementById('favicon')?.setAttribute('href', live ? '/favicon-live.svg' : '/favicon.svg');
  });
</script>

{#snippet broken(reset: () => void)}
  <p class="dm-pick hint" data-testid="part-failed">
    {t('core.view.failed')}
    <button class="btn quiet" onclick={reset}>{t('core.view.again')}</button>
  </p>
{/snippet}

<!-- A file dropped where nothing takes it would open in the tab, away from the app: it is held
     here, and an identity file among such files is offered to be taken. -->
<svelte:window
  onkeydown={(e) => {
    app.noteActive();
    app.windowKey(e);
  }}
  onpointerdown={() => app.noteActive()}
  onpointerover={wholeWhenCut}
  ondragover={(e) => {
    if (e.dataTransfer?.types.includes('Files')) e.preventDefault();
  }}
  ondrop={(e) => {
    if (e.defaultPrevented || !e.dataTransfer?.files.length) return;
    e.preventDefault();
    void app.withoutIdentities([...e.dataTransfer.files]);
  }}
/>

{#if !app.identity.name}
  <Welcome />
{:else}
  <div
    class="shell"
    class:nav-open={app.drawer === 'nav'}
    class:members-open={app.drawer === 'members'}
    class:members-hidden={app.settings.data.membersFolded || app.dmView || !conn || conn.status !== 'ready'}
  >
    <div class="nav">
      <ServerRail />
      <!-- What one server sent cannot take the whole page down (fix-10: R16-4): a part that fails to draw says so, and can be drawn again. -->
      <svelte:boundary onerror={(e) => console.error('[schatter] a part failed to draw', e)}>
        <Sidebar {conn} />
        {#snippet failed(_e, reset)}{@render broken(reset)}{/snippet}
      </svelte:boundary>
    </div>

    <main>
      {#if conn && shown}
        {#key conn.base}
          <svelte:boundary onerror={(e) => console.error('[schatter] a part failed to draw', e)}>
            <Chat {conn} channel={shown} />
            {#snippet failed(_e, reset)}{@render broken(reset)}{/snippet}
          </svelte:boundary>
        {/key}
      {:else if conn?.status === 'ready' && conn.encLeft && !app.dmView}
        {@const left = conn.encLeft}
        <p class="dm-pick hint" role="alert" data-testid="encrypted-left">{t(left.id in conn.enc.missing ? 'encrypted.missing' : 'encrypted.left', { name: left.name })}</p>
      {:else if app.dmView}
        <p class="dm-pick hint">{t(app.servers.some((s) => s.dmChannels.length) ? 'sidebar.dm.pick' : 'sidebar.dm.none')}</p>
      {:else}
        <ConnState {conn} />
      {/if}
    </main>

    {#if conn && conn.status === 'ready' && !app.dmView}
      <aside class="members">
        <svelte:boundary onerror={(e) => console.error('[schatter] a part failed to draw', e)}>
          <Members {conn} />
          {#snippet failed(_e, reset)}{@render broken(reset)}{/snippet}
        </svelte:boundary>
      </aside>
    {/if}

    {#if app.drawer !== 'none'}
      <button class="veil" aria-label={t('sidebar.app.closePanel')} onclick={() => (app.drawer = 'none')}></button>
    {/if}
  </div>
{/if}

{#if app.appUpdate && !app.appUpdate.putOff}
  {@const u = app.appUpdate}
  <p class="update" role="status" data-testid="app-update">
    {#if u.state === 'loading'}
      <span>{t('sidebar.app.updateLoading', { version: u.version, server: u.server, part: u.part })}</span>
      <button class="btn" onclick={() => (u.putOff = true)}>{t('sidebar.dismiss')}</button>
    {:else if u.state === 'ready'}
      <span>{t('sidebar.app.updateLoaded', { version: u.version })}</span>
      <button class="btn primary" data-testid="app-update-restart" onclick={() => app.restartToUpdate()}>{t('sidebar.app.restart')}</button>
      <button class="btn" onclick={() => (u.putOff = true)}>{t('sidebar.app.later')}</button>
    {:else}
      <!-- No link to the package: what is wrong with it may be that it is not the one that was signed. -->
      <span>{t('sidebar.app.updateFailed', { version: u.version, server: u.server })}</span>
      <button class="btn" onclick={() => (app.appUpdate = null)}>{t('sidebar.dismiss')}</button>
    {/if}
  </p>
{:else if app.desktopNotice && !app.appUpdate}
  {@const n = app.desktopNotice}
  <p class="update" role="status" data-testid="desktop-notice">
    {#if n.self}
      <span>{t('sidebar.app.updateOffer', { version: n.version, server: n.server })}</span>
      <button class="btn primary" data-testid="app-update-load" onclick={() => app.loadAppUpdate(n)}>{t('sidebar.app.update')}</button>
    {:else}
      <span>
        <T k="sidebar.app.desktopNotice" params={{ version: n.version, server: n.server }}>
          {#snippet link(words: string)}<a href={n.href} target="_blank" rel="noopener" onclick={() => app.noticed(n.base, n.version)}>{words}</a>{/snippet}
        </T>
      </span>
    {/if}
    <button class="btn" onclick={() => app.noticed(n.base, n.version)}>{t('sidebar.dismiss')}</button>
  </p>
{/if}

{#if app.updatedTo && !app.appUpdate && !app.updateReady}
  <p class="update" role="status" data-testid="app-updated">
    <span>{t('sidebar.app.updated', { version: app.updatedTo })}</span>
    <button
      class="btn primary"
      onclick={() => {
        app.updatedTo = null;
        app.dialog = { kind: 'settings', tab: 'about' };
      }}>{t('sidebar.app.whatChanged')}</button
    >
    <button class="btn" onclick={() => (app.updatedTo = null)}>{t('sidebar.dismiss')}</button>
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

<!-- The one card and the one menu of a person, for wherever someone is shown. -->
<PersonCard />

<Dialogs />
{#if app.voice.camera.asking}<CameraDialog />{/if}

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

  .dm-pick {
    margin: auto;
    padding: var(--s4);
    text-align: center;
  }

  .members {
    width: 224px;
    min-height: 0;
    background: var(--surface-side);
  }

  .members-hidden .members {
    display: none;
  }

  .veil {
    display: none;
  }

  @media (max-width: 1040px) {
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
