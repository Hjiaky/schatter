<script lang="ts">
  import { app } from '../lib/app.svelte';
  import { dismissable } from '../lib/actions';
  import type { Channel } from '../lib/protocol';
  import type { ServerConn } from '../lib/server.svelte';
  import { MAX_VOLUME, type ScreenHint } from '../lib/settings.svelte';
  import { shareDetail, shareLine } from '../lib/voice.svelte';
  import { copyText } from '../lib/util';
  import ShareSound from './ShareSound.svelte';
  import SharePreview from './SharePreview.svelte';
  import Soundboard from './Soundboard.svelte';
  import Avatar from './Avatar.svelte';
  import Icon from './Icon.svelte';

  let { conn }: { conn: ServerConn | null } = $props();

  const voice = app.voice;
  let menuOpen = $state(false);
  /** `${channelId}:${userId}` of the occupant whose volume popover is open. */
  let volumeFor = $state<string | null>(null);
  /** The question what is about to be shared is open. */
  let shareMenu = $state(false);
  let shareButton = $state<HTMLButtonElement>();
  // A press on the button itself is the button's to answer, or its click would open the menu again.
  const closeShareMenu = (e: Event) => {
    if (!shareButton?.contains(e.target as Node)) shareMenu = false;
  };

  // The answer decides how the screen is sent, so it is asked every time. The capture prompt
  // has to open inside the click, which this still is.
  function share(kind: ScreenHint) {
    shareMenu = false;
    void voice.startShare(kind);
  }

  const ready = $derived(conn?.status === 'ready');
  const voiceChannelName = $derived(voice.conn?.channel(voice.channelId)?.name ?? '');
  const voiceLine = $derived(
    voice.status === 'connected'
      ? voice.sharing
        ? 'Sharing your screen'
        : 'Voice connected'
      : voice.status === 'connecting'
        ? 'Connecting'
        : voice.status === 'reconnecting'
          ? 'Reconnecting'
          : 'Voice unavailable',
  );

  // A passing remark (e.g. sharing failed) leaves on its own.
  $effect(() => {
    if (!voice.notice) return;
    const t = setTimeout(() => (voice.notice = null), 6000);
    return () => clearTimeout(t);
  });

  function menu(run: () => void) {
    menuOpen = false;
    run();
  }

  function confirmDelete(c: Channel) {
    if (!conn) return;
    const target = conn;
    app.dialog = {
      kind: 'confirm',
      title: `Delete ${c.kind === 'text' ? '#' : ''}${c.name}?`,
      body:
        c.kind === 'text'
          ? 'The channel and all of its messages are removed for everyone.'
          : 'Everyone in the channel is disconnected.',
      action: 'Delete',
      danger: true,
      run: () => target.deleteChannel(c.id),
    };
  }

  function confirmLeave() {
    if (!conn) return;
    const target = conn;
    app.dialog = {
      kind: 'confirm',
      title: `Leave ${target.name}?`,
      body: 'You stop being a member and need an invite to come back. Your messages stay, with your name.',
      action: 'Leave',
      danger: true,
      run: () => target.leave(),
    };
  }

  function confirmRemove() {
    if (!conn) return;
    const target = conn;
    app.dialog = {
      kind: 'confirm',
      title: `Remove ${target.name}?`,
      body: 'It disappears from your list. Your membership on the server stays, and you can add it again any time.',
      action: 'Remove',
      danger: true,
      run: () => app.removeServer(target.base),
    };
  }
</script>

<div class="sidebar">
  <header>
    {#if conn}
      <button
        class="title"
        aria-haspopup="menu"
        aria-expanded={menuOpen}
        data-testid="server-menu"
        onclick={() => (menuOpen = !menuOpen)}
      >
        <span class="truncate">{conn.name}</span>
        <span class="chev"><Icon name="chevron" size={16} /></span>
      </button>
      {#if menuOpen}
        <div class="popover server-menu" role="menu" use:dismissable={() => (menuOpen = false)}>
          {#if ready && conn.canInvite}
            <button
              class="menu-item"
              role="menuitem"
              data-testid="menu-invite"
              onclick={() => menu(() => (app.dialog = { kind: 'invite', conn }))}
            >
              Invite people
            </button>
          {/if}
          {#if ready && conn.managedChannels.length}
            <button
              class="menu-item"
              role="menuitem"
              data-testid="open-files"
              onclick={() => menu(() => (app.dialog = { kind: 'files', conn }))}
            >
              Files
            </button>
          {/if}
          {#if ready && conn.canManage && conn.has('acl')}
            <button
              class="menu-item"
              role="menuitem"
              data-testid="menu-groups"
              onclick={() => menu(() => (app.dialog = { kind: 'groups', conn }))}
            >
              Groups and access
            </button>
          {/if}
          {#if ready && conn.has('read')}
            <button
              class="menu-item"
              role="menuitem"
              data-testid="menu-notifications"
              onclick={() => menu(() => (app.dialog = { kind: 'notifications', conn }))}
            >
              Notifications
            </button>
          {/if}
          {#if ready && conn.canModerate}
            <button
              class="menu-item"
              role="menuitem"
              data-testid="menu-moderation"
              onclick={() => menu(() => (app.dialog = { kind: 'moderation', conn }))}
            >
              Moderation
            </button>
          {/if}
          {#if ready && conn.canManage}
            <button
              class="menu-item"
              role="menuitem"
              data-testid="menu-new-text"
              onclick={() => menu(() => (app.dialog = { kind: 'create-channel', conn, channelKind: 'text' }))}
            >
              New text channel
            </button>
            <button
              class="menu-item"
              role="menuitem"
              data-testid="menu-new-voice"
              onclick={() => menu(() => (app.dialog = { kind: 'create-channel', conn, channelKind: 'voice' }))}
            >
              New voice channel
            </button>
          {/if}
          {#if ready && conn.me?.role === 'owner'}
            <button
              class="menu-item"
              role="menuitem"
              data-testid="menu-rename"
              onclick={() => menu(() => (app.dialog = { kind: 'rename-server', conn }))}
            >
              Server settings
            </button>
          {/if}
          <button class="menu-item" role="menuitem" onclick={() => menu(() => void copyText(conn.base))}>
            Copy address
          </button>
          {#if conn.canLeave}
            <button class="menu-item danger" role="menuitem" data-testid="menu-leave" onclick={() => menu(confirmLeave)}>
              Leave server
            </button>
          {/if}
          <button class="menu-item danger" role="menuitem" onclick={() => menu(confirmRemove)}>
            Remove from list
          </button>
        </div>
      {/if}
    {:else}
      <span class="title static">Schatter</span>
    {/if}
  </header>

  {#if conn?.iconUrl}
    {@const folded = app.settings.data.bannerFolded}
    <!-- As wide as the list; its height follows from the picture's own shape. -->
    <button
      class="banner"
      class:folded
      data-testid="server-banner"
      aria-expanded={!folded}
      aria-label={folded ? 'Show the server picture' : 'Hide the server picture'}
      title={folded ? 'Show the server picture' : 'Hide the server picture'}
      onclick={() => {
        app.settings.data.bannerFolded = !folded;
        app.settings.save();
      }}
    >
      {#if !folded}
        <img src={conn.iconUrl} alt="" draggable="false" />
      {/if}
      <span class="fold"><Icon name="chevron" size={14} /></span>
    </button>
  {/if}

  <div class="channels scroll">
    {#if conn && ready}
      {#if conn.dmChannels.length > 0}
        <section aria-label="Direct messages">
          <div class="section-head">
            <span class="label">Direct messages</span>
          </div>
          {#each conn.dmChannels as c (c.id)}
            <div class="row" class:active={c.id === conn.activeChannel} class:unread={conn.isUnread(c)}>
              <button
                class="channel"
                data-testid="dm-{c.peer}"
                aria-current={c.id === conn.activeChannel ? 'page' : undefined}
                onclick={() => app.selectChannel(conn, c.id)}
              >
                <Avatar id={c.peer ?? ''} name={conn.channelLabel(c)} size={20} src={conn.avatarOf(c.peer ?? '')} />
                <span class="truncate">{conn.channelLabel(c)}</span>
                {#if conn.mentions[c.id]}
                  <span class="count" data-testid="dm-badge">{conn.mentions[c.id]}</span>
                {:else if conn.isUnread(c)}<span class="dot" aria-label="Unread"></span>{/if}
              </button>
            </div>
          {/each}
        </section>
      {/if}
      <section aria-label="Text channels">
        <div class="section-head">
          <span class="label">Text</span>
          {#if conn.canManage}
            <button
              class="icon-btn reveal"
              aria-label="New text channel"
              onclick={() => (app.dialog = { kind: 'create-channel', conn, channelKind: 'text' })}
            >
              <Icon name="plus" size={16} />
            </button>
          {/if}
        </div>
        {#each conn.textChannels as c (c.id)}
          <div class="row" class:active={c.id === conn.activeChannel} class:unread={conn.isUnread(c)}>
            <button
              class="channel"
              data-testid="channel-{c.name}"
              aria-current={c.id === conn.activeChannel ? 'page' : undefined}
              onclick={() => app.selectChannel(conn, c.id)}
            >
              <span class="glyph"><Icon name={c.restricted ? 'lock' : 'hash'} size={16} /></span>
              <span class="truncate">{c.name}</span>
              {#if conn.mentions[c.id]}
                <span class="count" data-testid="mention-badge" aria-label="{conn.mentions[c.id]} mentions">
                  {conn.mentions[c.id]}
                </span>
              {:else if conn.isUnread(c)}<span class="dot" aria-label="Unread"></span>{/if}
            </button>
            {#if conn.managedChannels.some((x) => x.id === c.id)}
              <button
                class="icon-btn reveal"
                aria-label="Files of {c.name}"
                data-testid="open-files-{c.name}"
                onclick={() => (app.dialog = { kind: 'files', conn, channel: c.id })}
              >
                <Icon name="file" size={16} />
              </button>
            {/if}
            {#if conn.canManage && conn.has('acl')}
              <button
                class="icon-btn reveal"
                aria-label="Settings of {c.name}"
                data-testid="channel-settings-{c.name}"
                onclick={() => (app.dialog = { kind: 'channel-settings', conn, channel: c.id })}
              >
                <Icon name="sliders" size={16} />
              </button>
            {/if}
            {#if conn.canManage}
              <button class="icon-btn reveal" aria-label="Delete {c.name}" onclick={() => confirmDelete(c)}>
                <Icon name="trash" size={16} />
              </button>
            {/if}
          </div>
        {/each}
      </section>

      <section aria-label="Voice channels">
        <div class="section-head">
          <span class="label">Voice</span>
          {#if conn.canManage}
            <button
              class="icon-btn reveal"
              aria-label="New voice channel"
              onclick={() => (app.dialog = { kind: 'create-channel', conn, channelKind: 'voice' })}
            >
              <Icon name="plus" size={16} />
            </button>
          {/if}
        </div>
        {#each conn.voiceChannels as c (c.id)}
          {@const here = voice.isIn(conn, c.id) && voice.status !== 'failed'}
          <div class="row" class:active={here}>
            <button
              class="channel"
              data-testid="channel-{c.name}"
              aria-pressed={here}
              onclick={() => void voice.join(conn, c.id)}
            >
              <span class="glyph"><Icon name="speaker" size={16} /></span>
              <span class="truncate">{c.name}</span>
            </button>
            {#if conn.canManage && conn.has('acl')}
              <button
                class="icon-btn reveal"
                aria-label="Settings of {c.name}"
                data-testid="channel-settings-{c.name}"
                onclick={() => (app.dialog = { kind: 'channel-settings', conn, channel: c.id })}
              >
                <Icon name="sliders" size={16} />
              </button>
            {/if}
            {#if conn.canManage}
              <button class="icon-btn reveal" aria-label="Delete {c.name}" onclick={() => confirmDelete(c)}>
                <Icon name="trash" size={16} />
              </button>
            {/if}
          </div>
          <ul class="occupants">
            {#each conn.occupants(c.id) as o (o.user)}
              {@const self = o.user === conn.me?.id}
              {@const key = `${c.id}:${o.user}`}
              <li>
                <div class="occupant-row">
                  <button
                    class="occupant"
                    data-testid="voice-user-{o.user}"
                    data-speaking={here && voice.speaking[o.user] ? 'true' : 'false'}
                    disabled={self || !here}
                    title={self || !here ? undefined : 'Adjust volume'}
                    onclick={() => (volumeFor = volumeFor === key ? null : key)}
                  >
                    <Avatar
                      id={o.user}
                      name={conn.memberName(o.user)}
                      size={24}
                      src={conn.avatarOf(o.user)}
                      speaking={here && !!voice.speaking[o.user]}
                    />
                    <span class="truncate">{conn.memberName(o.user)}</span>
                    {#if o.gagged}
                      <span class="state" title="Muted by a moderator"><Icon name="mic-off" size={14} /></span>
                    {:else if o.deafened}
                      <span class="state" title="Deafened"><Icon name="headphones-off" size={14} /></span>
                    {:else if o.muted}
                      <span class="state" title="Muted"><Icon name="mic-off" size={14} /></span>
                    {/if}
                  </button>
                  {#if o.screen && here && !self}
                    {@const watching = !!voice.watching[o.user]}
                    <button
                      class="icon-btn screen"
                      class:watching
                      data-testid="screen-watch-{o.user}"
                      aria-pressed={watching}
                      aria-label={watching
                        ? `Stop watching the screen of ${conn.memberName(o.user)}`
                        : `Watch the screen of ${conn.memberName(o.user)}`}
                      title={watching ? 'Stop watching' : 'Watch screen'}
                      onclick={() => {
                        const open = !watching;
                        voice.watch(o.user, open);
                        // On a narrow screen, step aside so the screen can be seen.
                        if (open) app.drawer = 'none';
                      }}
                    >
                      <Icon name="screen" size={16} />
                    </button>
                  {:else if o.screen}
                    <span class="screen quiet" title="Sharing a screen" data-testid="screen-on-{o.user}">
                      <Icon name="screen" size={16} />
                    </span>
                  {/if}
                </div>
                {#if volumeFor === key}
                  <div class="popover volume" use:dismissable={() => (volumeFor = null)}>
                    <label class="field">
                      <span class="label">
                        Volume of {conn.memberName(o.user)}: {Math.round(app.settings.volumeOf(o.user) * 100)} %
                      </span>
                      <input
                        type="range"
                        min="0"
                        max={MAX_VOLUME * 100}
                        step="5"
                        value={Math.round(app.settings.volumeOf(o.user) * 100)}
                        oninput={(e) => voice.setUserVolume(o.user, Number(e.currentTarget.value) / 100)}
                      />
                    </label>
                  </div>
                {/if}
              </li>
            {/each}
          </ul>
        {/each}
      </section>
    {/if}
  </div>

  {#if voice.active && voice.conn && app.soundboard}
    <Soundboard conn={voice.conn} onclose={() => (app.soundboard = false)} />
  {/if}
  {#if voice.active}
    <div class="voice" class:live={voice.status === 'connected'} data-testid="voice-panel" data-status={voice.status}>
      <div class="voice-text">
        <span class="voice-status" role="status">{voiceLine}</span>
        {#if voice.status === 'failed' && voice.error}
          <span class="hint">{voice.error}</span>
        {:else if voice.notice}
          <span class="hint">{voice.notice}</span>
        {:else if voice.shareStats}
          <span class="hint truncate" data-testid="share-stats" title={shareDetail(voice.shareStats)}>
            {shareLine(voice.shareStats)}
          </span>
        {:else}
          <span class="hint truncate">
            {voiceChannelName}{voice.conn && voice.conn !== conn ? ` · ${voice.conn.name}` : ''}
          </span>
        {/if}
      </div>
      <div class="voice-actions">
        {#if voice.status !== 'failed'}
          <button
            class="icon-btn"
            class:on={voice.muted}
            data-testid="voice-mute"
            aria-label={voice.muted ? 'Unmute' : 'Mute'}
            aria-pressed={voice.muted}
            title={voice.muted ? 'Unmute' : 'Mute'}
            onclick={() => voice.setMuted(!voice.muted)}
          >
            <Icon name={voice.muted ? 'mic-off' : 'mic'} />
          </button>
          <button
            class="icon-btn"
            class:on={voice.deafened}
            data-testid="voice-deafen"
            aria-label={voice.deafened ? 'Undeafen' : 'Deafen'}
            aria-pressed={voice.deafened}
            title={voice.deafened ? 'Undeafen' : 'Deafen'}
            onclick={() => voice.setDeafened(!voice.deafened)}
          >
            <Icon name={voice.deafened ? 'headphones-off' : 'headphones'} />
          </button>
          {#if voice.conn?.has('sound')}
            <button
              class="icon-btn"
              class:sharing={!!voice.playing}
              class:on={app.soundboard}
              data-testid="open-soundboard"
              aria-label="Soundboard"
              aria-expanded={app.soundboard}
              title="Soundboard"
              onclick={() => (app.soundboard = !app.soundboard)}
            >
              <Icon name="music" />
            </button>
          {/if}
          {#if voice.canShare}
            <button
              class="icon-btn"
              class:sharing={voice.sharing}
              class:on={shareMenu}
              bind:this={shareButton}
              data-testid="screen-share"
              aria-label={voice.sharing ? 'Stop sharing your screen' : 'Share your screen'}
              aria-pressed={voice.sharing}
              aria-haspopup={voice.sharing ? undefined : 'menu'}
              aria-expanded={voice.sharing ? undefined : shareMenu}
              title={voice.sharing ? 'Stop sharing' : 'Share your screen'}
              disabled={voice.status !== 'connected'}
              onclick={() => {
                if (voice.sharing) voice.stopShare();
                else shareMenu = !shareMenu;
              }}
            >
              <Icon name="screen" />
            </button>
          {/if}
        {/if}
        <button
          class="icon-btn"
          data-testid="voice-leave"
          aria-label={voice.status === 'failed' ? 'Dismiss' : 'Leave voice'}
          title={voice.status === 'failed' ? 'Dismiss' : 'Leave voice'}
          onclick={() => voice.leave()}
        >
          <Icon name={voice.status === 'failed' ? 'x' : 'hangup'} />
        </button>
      </div>
      {#if shareMenu && !voice.sharing && voice.status === 'connected'}
        <div class="popover share-menu" role="menu" aria-label="What you share" use:dismissable={closeShareMenu}>
          <span class="label">What do you share?</span>
          <button class="menu-item" role="menuitem" data-testid="screen-share-detail" onclick={() => share('detail')}>
            Text and code, kept sharp
          </button>
          <button class="menu-item" role="menuitem" data-testid="screen-share-motion" onclick={() => share('motion')}>
            A game or video, kept smooth
          </button>
          <div class="share-sound"><ShareSound /></div>
        </div>
      {/if}
      {#if voice.capture && voice.conn}
        <SharePreview stream={voice.capture} conn={voice.conn} />
      {/if}
    </div>
  {:else if voice.error}
    <button class="voice note" onclick={() => (voice.error = null)} title="Dismiss">
      <span class="hint">{voice.error}</span>
    </button>
  {/if}

  <button class="me" aria-label="Settings" data-testid="open-settings" onclick={() => (app.dialog = { kind: 'settings' })}>
    <Avatar
      id={app.identity.pub}
      name={app.identity.name}
      size={32}
      src={app.avatar ?? conn?.pictureUrl(conn.me?.avatar)}
      speaking={!!voice.conn?.me && !!voice.speaking[voice.conn.me.id]}
    />
    <span class="truncate">{app.identity.name}</span>
    <span class="gear"><Icon name="sliders" size={16} /></span>
  </button>
</div>

<style>
  .banner {
    position: relative;
    flex: none;
    display: block;
    margin: 0 var(--s2) var(--s2);
    border-radius: var(--radius-s);
    overflow: hidden;
    line-height: 0;
  }

  .banner img {
    width: 100%;
    height: auto;
    /* A very tall picture must not push the channels off the screen. */
    max-height: 45dvh;
    object-fit: cover;
  }

  .banner.folded {
    height: 16px;
    background: var(--fill);
  }

  .banner .fold {
    position: absolute;
    right: var(--s1);
    bottom: var(--s1);
    display: grid;
    place-items: center;
    width: 20px;
    height: 20px;
    border-radius: 50%;
    color: var(--on-media);
    background: var(--media-veil);
    opacity: 0;
    transform: rotate(180deg);
    transition: opacity var(--dur) var(--ease);
  }

  .banner:hover .fold,
  .banner:focus-visible .fold {
    opacity: 1;
  }

  .banner.folded .fold {
    inset: 0;
    width: auto;
    height: auto;
    border-radius: 0;
    color: var(--text-3);
    background: none;
    opacity: 1;
    transform: none;
  }

  .sidebar {
    display: flex;
    flex-direction: column;
    min-height: 0;
    min-width: 0;
    background: var(--surface-side);
  }

  header {
    position: relative;
    height: 56px;
    flex: none;
    display: flex;
    align-items: center;
    padding: 0 var(--s2);
  }

  .title {
    display: flex;
    align-items: center;
    gap: var(--s2);
    width: 100%;
    height: var(--h-control);
    padding: 0 var(--s2);
    border-radius: var(--radius-s);
    font-weight: var(--w-strong);
    transition: background var(--dur) var(--ease);
  }

  .title.static {
    cursor: default;
  }

  button.title:hover,
  button.title[aria-expanded='true'] {
    background: var(--fill);
  }

  .chev {
    margin-left: auto;
    color: var(--text-3);
    opacity: 0;
    transition: opacity var(--dur) var(--ease);
  }

  .title:hover .chev,
  .title:focus-visible .chev,
  .title[aria-expanded='true'] .chev {
    opacity: 1;
  }

  /* Menu text lines up with the server name above it. */
  .server-menu {
    top: 52px;
    left: var(--s1);
    right: var(--s1);
    padding: var(--s1);
  }

  .server-menu .menu-item {
    padding: 0 var(--s2);
  }

  .channels {
    flex: 1;
    min-height: 0;
    padding: var(--s2) var(--s2) var(--s4);
    display: flex;
    flex-direction: column;
    gap: var(--s4);
  }

  .section-head {
    display: flex;
    align-items: center;
    justify-content: space-between;
    height: var(--h-icon);
    padding-left: var(--s2);
  }

  .row {
    display: flex;
    align-items: center;
    border-radius: var(--radius-s);
    color: var(--text-2);
    transition: background var(--dur) var(--ease);
  }

  .row:hover {
    background: var(--surface);
  }

  .row.active {
    background: var(--fill);
    color: var(--text);
  }

  .row.unread {
    color: var(--text);
  }

  .channel {
    flex: 1;
    min-width: 0;
    display: flex;
    align-items: center;
    gap: var(--s2);
    height: var(--h-row);
    padding: 0 var(--s2);
    border-radius: var(--radius-s);
  }

  .glyph {
    color: var(--text-3);
  }

  .count,
  .dot {
    margin-left: auto;
  }

  /* Secondary controls stay out of sight until they are wanted. */
  .reveal {
    opacity: 0;
    width: 28px;
    height: var(--h-small);
    margin-right: var(--s1);
  }

  .row:hover .reveal,
  .section-head:hover .reveal,
  .reveal:focus-visible {
    opacity: 1;
  }

  @media (hover: none) {
    .reveal {
      opacity: 1;
    }
  }

  .occupants {
    list-style: none;
    margin: 0;
    padding: 0 0 0 var(--s5);
  }

  .occupants li {
    position: relative;
  }

  .occupant-row {
    display: flex;
    align-items: center;
    border-radius: var(--radius-s);
  }

  .occupant-row:has(button:not(:disabled)):hover {
    background: var(--surface);
  }

  .screen {
    width: 28px;
    height: var(--h-small);
    margin-right: var(--s1);
    flex: none;
  }

  .screen.quiet {
    display: inline-grid;
    place-items: center;
    color: var(--text-3);
  }

  .screen.watching,
  .icon-btn.sharing {
    color: var(--accent);
  }

  .occupant {
    display: flex;
    align-items: center;
    gap: var(--s2);
    flex: 1;
    min-width: 0;
    height: var(--h-icon);
    padding: 0 var(--s2);
    border-radius: var(--radius-s);
    font-size: var(--fs-s);
    color: var(--text-2);
  }

  .occupant:disabled {
    opacity: 1;
  }


  .state {
    margin-left: auto;
    color: var(--text-3);
  }

  .volume {
    top: 34px;
    left: 0;
    right: 0;
    padding: var(--s3);
  }

  .volume input {
    width: 100%;
    accent-color: var(--accent);
  }

  .voice {
    position: relative;
    flex: none;
    display: grid;
    gap: var(--s1);
    margin: 0 var(--s2);
    padding: var(--s3) var(--s2) var(--s2);
    border-radius: var(--radius);
    background: var(--surface);
  }

  .voice.note {
    padding: var(--s3);
    text-align: left;
  }

  .voice-text {
    min-width: 0;
    display: grid;
    padding: 0 var(--s2);
  }

  .voice-status {
    font-size: var(--fs-s);
    color: var(--text-2);
  }

  .voice.live .voice-status {
    color: var(--accent);
  }

  .voice-actions {
    display: flex;
    justify-content: space-between;
  }

  .share-menu {
    bottom: calc(100% + var(--s2));
    left: 0;
    right: 0;
    padding: var(--s1);
  }

  .share-menu .label {
    display: block;
    padding: var(--s2) var(--s2) var(--s1);
  }

  .share-menu .menu-item {
    padding: 0 var(--s2);
  }

  .share-sound:not(:empty) {
    margin-top: var(--s1);
    padding: var(--s2);
    border-top: 1px solid var(--ring);
  }

  .me {
    flex: none;
    display: flex;
    align-items: center;
    gap: var(--s3);
    height: 48px;
    margin: var(--s2);
    padding: 0 var(--s2);
    border-radius: var(--radius-s);
    transition: background var(--dur) var(--ease);
  }

  .me:hover {
    background: var(--fill);
  }

  .gear {
    margin-left: auto;
    color: var(--text-3);
    opacity: 0;
    transition: opacity var(--dur) var(--ease);
  }

  .me:hover .gear,
  .me:focus-visible .gear {
    opacity: 1;
  }
</style>
