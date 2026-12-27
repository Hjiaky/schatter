<script lang="ts">
  import { app } from '../lib/app.svelte';
  import { t, tn } from '../lib/i18n.svelte';
  import { dismissable } from '../lib/actions';
  import { person } from '../lib/people.svelte';
  import { isolated, type Channel } from '../lib/protocol';
  import type { ServerConn } from '../lib/server.svelte';
  import type { ScreenHint } from '../lib/settings.svelte';
  import { shareDetail, shareLine } from '../lib/voice.svelte';
  import { copyText } from '../lib/util';
  import ShareSound from './ShareSound.svelte';
  import SharePreview from './SharePreview.svelte';
  import Soundboard from './Soundboard.svelte';
  import Avatar from './Avatar.svelte';
  import ContextMenu, { ours, pointOf, type Point } from './ContextMenu.svelte';
  import Icon from './Icon.svelte';
  import ServerMenu from './ServerMenu.svelte';

  let { conn }: { conn: ServerConn | null } = $props();

  const voice = app.voice;
  let menuOpen = $state(false);
  let menuButton = $state<HTMLButtonElement>();
  let userMenu = $state(false);
  let userButton = $state<HTMLButtonElement>();
  /** The question what is about to be shared is open. */
  let shareMenu = $state(false);
  let shareButton = $state<HTMLButtonElement>();
  /** The soundboard is placed by the voice controls and opened by a button in them. */
  let voicePanel = $state<HTMLDivElement>();
  let soundButton = $state<HTMLButtonElement>();

  // The answer decides how the screen is sent, so it is asked every time. The capture prompt
  // has to open inside the click, which this still is.
  function share(kind: ScreenHint) {
    shareMenu = false;
    void voice.startShare(kind);
  }

  // Why nobody hears someone in voice: said of the others, and of ourselves.
  const QUIET = { channel: 'sidebar.occupant.listenOnly', moderator: 'sidebar.occupant.mutedByModerator' } as const;
  const QUIET_SELF = { channel: 'sidebar.voice.listenOnly', moderator: 'sidebar.occupant.mutedByModerator' } as const;

  const ready = $derived(conn?.status === 'ready');
  const voiceChannelName = $derived(voice.conn?.channel(voice.channelId)?.name ?? '');
  const voiceLine = $derived(
    t(
      voice.status === 'connected'
        ? voice.sharing && voice.camera.on
          ? 'sidebar.voice.both'
          : voice.sharing
            ? 'sidebar.voice.sharing'
            : voice.camera.on
              ? 'sidebar.voice.cameraOn'
              : voice.silenced
                ? QUIET_SELF[voice.silenced]
                : 'sidebar.voice.connected'
        : voice.status === 'connecting'
          ? 'sidebar.voice.connecting'
          : voice.status === 'reconnecting'
            ? 'sidebar.voice.reconnecting'
            : 'sidebar.voice.unavailable',
    ),
  );

  // A passing remark (e.g. sharing failed) leaves on its own.
  $effect(() => {
    if (!voice.notice) return;
    const timer = setTimeout(() => (voice.notice = null), 6000);
    return () => clearTimeout(timer);
  });

  /**
   * Whether this click joins a voice channel: the second of a double click with a mouse, so that
   * a click that missed its mark puts nobody into a call. The first opens what is written there.
   * A key press (no click counted) and a finger or pen join at once: they have no double click
   * that is easy to make, and the button beside the row opens the text for them.
   */
  function joinOn(e: MouseEvent): boolean {
    const pointer = (e as PointerEvent).pointerType;
    return e.detail !== 1 || pointer === 'touch' || pointer === 'pen';
  }

  function menu(run: () => void) {
    menuOpen = false;
    run();
  }

  /** The menu of a channel: what the buttons of its row do, and to mark it read and copy its name. */
  let channelMenu = $state<{ conn: ServerConn; id: string; at: Point | null; anchor: HTMLElement } | null>(null);

  function openChannelMenu(e: MouseEvent, c: Channel) {
    if (!conn || !ours(e)) return;
    e.preventDefault();
    channelMenu = { conn, id: c.id, at: pointOf(e), anchor: e.currentTarget as HTMLElement };
  }

  function confirmDelete(c: Channel) {
    if (!conn) return;
    const target = conn;
    app.dialog = {
      kind: 'confirm',
      title: t('sidebar.confirm.deleteTitle', { name: `${c.kind === 'text' ? '#' : ''}${c.name}` }),
      body:
        c.kind === 'text'
          ? t('sidebar.confirm.deleteTextBody')
          : target.hasChat(c)
            ? t('sidebar.confirm.deleteVoiceTextBody')
            : t('sidebar.confirm.deleteVoiceBody'),
      action: t('common.delete'),
      danger: true,
      run: () => target.deleteChannel(c.id),
    };
  }
</script>

<!--
  The direct messages, or the ones that were put away. A folded list shows none of its rows, the
  open conversation included (it stays open in the chat), so the control answers every time; what
  is unread in the rows it hides is counted on the head instead.
-->
{#snippet dmSection(on: ServerConn, kind: 'dms' | 'archive', list: Channel[])}
  {#if list.length > 0}
    {@const archive = kind === 'archive'}
    {@const folded = archive ? app.settings.data.archiveFolded : app.settings.data.dmsFolded}
    {@const pings = list.reduce((sum, c) => sum + (on.mentions[c.id] ?? 0), 0)}
    <section aria-label={t(archive ? 'sidebar.section.archivedDms' : 'sidebar.section.directMessages')}>
      <div class="section-head">
        <button
          class="fold-head"
          class:folded
          data-testid="{kind}-fold"
          aria-expanded={!folded}
          onclick={() => {
            if (archive) app.settings.data.archiveFolded = !folded;
            else app.settings.data.dmsFolded = !folded;
            app.settings.save();
          }}
        >
          <span class="label">{t(archive ? 'sidebar.section.archived' : 'sidebar.section.directMessages')}</span>
          <span class="fold-mark"><Icon name="chevron" size={14} /></span>
          {#if folded && pings}
            <span class="count" data-testid="{kind}-fold-badge" aria-label={tn('sidebar.mentions', pings)}>{pings}</span>
          {:else if folded && list.some((c) => on.isUnread(c))}
            <span class="dot" data-testid="{kind}-fold-unread" aria-label={t('sidebar.unread')}></span>
          {/if}
        </button>
      </div>
      {#if !folded}
        {#each list as c (c.id)}
          {@const name = on.channelLabel(c)}
          {@const open = on === app.active && c.id === on.activeChannel}
          <div class="row" class:active={open} class:unread={on.isUnread(c)}>
            <button
              class="channel"
              data-testid="dm-{c.peer}"
              use:person={c.peer ? { conn: on, id: c.peer, click: false } : null}
              aria-current={open ? 'page' : undefined}
              onclick={() => {
                app.selectServer(on.base);
                app.selectChannel(on, c.id);
              }}
            >
              <Avatar id={c.peer ?? ''} {name} size={20} src={on.avatarOf(c.peer ?? '')} bot={on.isBot(c.peer ?? '')} />
              <span class="truncate">{name}</span>
              {#if on.mentions[c.id]}
                <span class="count" data-testid="dm-badge" aria-label={tn('sidebar.mentions', on.mentions[c.id])}>
                  {on.mentions[c.id]}
                </span>
              {:else if on.isUnread(c)}<span class="dot" aria-label={t('sidebar.unread')}></span>{/if}
            </button>
            {#if on.has('archive')}
              <button
                class="icon-btn reveal"
                aria-label={t(archive ? 'sidebar.dm.unarchive' : 'sidebar.dm.archive', { name })}
                title={t(archive ? 'sidebar.dm.unarchiveShort' : 'sidebar.dm.archiveShort')}
                data-testid="dm-{archive ? 'unarchive' : 'archive'}-{c.peer}"
                onclick={() => on.setArchived(c.id, !archive)}
              >
                <Icon name={archive ? 'unarchive' : 'archive'} size={16} />
              </button>
            {/if}
          </div>
        {/each}
      {/if}
    </section>
  {/if}
{/snippet}

<!-- In guest mode the members are told where guests read and listen along. -->
{#snippet forGuests(on: ServerConn, c: Channel)}
  {#if c.guests && on.guestMode && !on.isGuest}
    <span class="open-to" data-testid="guests-{c.name}" role="img" aria-label={t('sidebar.channel.guestsHint')} title={t('sidebar.channel.guestsHint')}>
      <Icon name="users" size={14} />
    </span>
  {/if}
{/snippet}

<div class="sidebar">
  <header>
    {#if app.dmView}
      <span class="title static" data-testid="dms-title">{t('sidebar.section.directMessages')}</span>
      {#if app.servers.some((s) => s.status === 'ready' && s.has('dm') && !s.isGuest)}
        <button
          class="icon-btn new-dm"
          data-testid="dm-new"
          aria-label={t('sidebar.dm.new')}
          title={t('sidebar.dm.new')}
          onclick={() => (app.dialog = { kind: 'new-dm' })}
        >
          <Icon name="plus" size={16} />
        </button>
      {/if}
    {:else if conn}
      <button
        class="title"
        aria-haspopup="menu"
        aria-expanded={menuOpen}
        data-testid="server-menu"
        bind:this={menuButton}
        onclick={() => (menuOpen = !menuOpen)}
      >
        <span class="truncate">{conn.name}</span>
        <span class="chev"><Icon name="chevron" size={16} /></span>
      </button>
      {#if menuOpen}
        <div class="popover server-menu" role="menu" use:dismissable={{ close: () => (menuOpen = false), opener: menuButton }}>
          <ServerMenu {conn} pick={menu} />
        </div>
      {/if}
    {:else}
      <span class="title static">Schatter</span>
    {/if}
  </header>

  {#if !app.dmView && conn?.iconUrl}
    {@const folded = app.settings.data.bannerFolded}
    <!-- As wide as the list; its height follows from the picture's own shape. -->
    <button
      class="banner"
      class:folded
      data-testid="server-banner"
      aria-expanded={!folded}
      aria-label={folded ? t('sidebar.banner.show') : t('sidebar.banner.hide')}
      title={folded ? t('sidebar.banner.show') : t('sidebar.banner.hide')}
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
    {#if app.dmView}
      <!-- Every server's conversations; under the server's name once there is more than one with any. -->
      {@const withDms = app.servers.filter((s) => s.status === 'ready' && (s.dmChannels.length || s.archivedDms.length))}
      {#each withDms as on (on.base)}
        {#if withDms.length > 1}
          <div class="server-label truncate" data-testid="dms-server-{on.host}">{on.name}</div>
        {/if}
        {@render dmSection(on, 'dms', on.dmChannels)}
        {@render dmSection(on, 'archive', on.archivedDms)}
      {:else}
        <p class="hint empty" data-testid="dms-empty">{t('sidebar.dm.none')}</p>
      {/each}
    {:else if conn && ready}
      <!-- To a guest who sees none, the heading would say that there is something. -->
      <section hidden={conn.isGuest && conn.textChannels.length === 0} aria-label={t('sidebar.section.textChannels')}>
        <div class="section-head">
          <span class="label">{t('sidebar.section.text')}</span>
          {#if conn.canManage}
            <button
              class="icon-btn reveal"
              aria-label={t('sidebar.channel.newText')}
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
              oncontextmenu={(e) => openChannelMenu(e, c)}
            >
              <span class="glyph"><Icon name={c.restricted ? 'lock' : 'hash'} size={16} /></span>
              <span class="truncate">{c.name}</span>
              {@render forGuests(conn, c)}
              {#if conn.mentions[c.id]}
                <span class="count" data-testid="mention-badge" aria-label={tn('sidebar.mentions', conn.mentions[c.id])}>
                  {conn.mentions[c.id]}
                </span>
              {:else if conn.isUnread(c)}<span class="dot" aria-label={t('sidebar.unread')}></span>{/if}
            </button>
            {#if conn.managedChannels.some((x) => x.id === c.id)}
              <button
                class="icon-btn reveal"
                aria-label={t('sidebar.channel.files', { name: c.name })}
                data-testid="open-files-{c.name}"
                onclick={() => (app.dialog = { kind: 'files', conn, channel: c.id })}
              >
                <Icon name="file" size={16} />
              </button>
            {/if}
            {#if conn.canManage && conn.has('acl')}
              <button
                class="icon-btn reveal"
                aria-label={t('sidebar.channel.settings', { name: c.name })}
                data-testid="channel-settings-{c.name}"
                onclick={() => (app.dialog = { kind: 'channel-settings', conn, channel: c.id })}
              >
                <Icon name="sliders" size={16} />
              </button>
            {/if}
            {#if conn.canManage}
              <button class="icon-btn reveal" aria-label={t('sidebar.channel.delete', { name: c.name })} onclick={() => confirmDelete(c)}>
                <Icon name="trash" size={16} />
              </button>
            {/if}
          </div>
        {/each}
      </section>

      <section hidden={conn.isGuest && conn.voiceChannels.length === 0} aria-label={t('sidebar.section.voiceChannels')}>
        <div class="section-head">
          <span class="label">{t('sidebar.section.voice')}</span>
          {#if conn.canManage}
            <button
              class="icon-btn reveal"
              aria-label={t('sidebar.channel.newVoice')}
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
              title={here ? undefined : t('sidebar.channel.joinHint')}
              onclick={(e) => {
                if (joinOn(e)) void voice.join(conn, c.id);
                else if (conn.hasChat(c)) app.selectChannel(conn, c.id);
              }}
              oncontextmenu={(e) => openChannelMenu(e, c)}
            >
              <span class="glyph"><Icon name="speaker" size={16} /></span>
              <span class="truncate">{c.name}</span>
              {@render forGuests(conn, c)}
            </button>
            {#if conn.hasChat(c)}
              <!-- Its text: this opens what is written there, as one click of a mouse on the row does. -->
              {@const open = c.id === conn.activeChannel}
              <button
                class="icon-btn chat"
                class:open
                class:unread={conn.isUnread(c)}
                data-testid="open-chat-{c.name}"
                aria-label={t('sidebar.channel.chat', { name: c.name })}
                aria-current={open ? 'page' : undefined}
                title={t('sidebar.channel.chat', { name: c.name })}
                onclick={() => app.selectChannel(conn, c.id)}
              >
                {#if conn.mentions[c.id]}
                  <span class="count" data-testid="mention-badge" aria-label={tn('sidebar.mentions', conn.mentions[c.id])}>
                    {conn.mentions[c.id]}
                  </span>
                {/if}
                <Icon name="chat" size={16} />
                {#if !conn.mentions[c.id] && conn.isUnread(c)}<span class="dot" aria-label={t('sidebar.unread')}></span>{/if}
              </button>
            {/if}
            {#if conn.canManage && conn.has('acl')}
              <button
                class="icon-btn reveal"
                aria-label={t('sidebar.channel.settings', { name: c.name })}
                data-testid="channel-settings-{c.name}"
                onclick={() => (app.dialog = { kind: 'channel-settings', conn, channel: c.id })}
              >
                <Icon name="sliders" size={16} />
              </button>
            {/if}
            {#if conn.canManage}
              <button class="icon-btn reveal" aria-label={t('sidebar.channel.delete', { name: c.name })} onclick={() => confirmDelete(c)}>
                <Icon name="trash" size={16} />
              </button>
            {/if}
          </div>
          <ul class="occupants">
            {#each conn.occupants(c.id) as o (o.user)}
              {@const self = o.user === conn.me?.id}
              {@const quiet = conn.silenced(o)}
              <li>
                <div class="occupant-row">
                  <button
                    class="occupant"
                    data-testid="voice-user-{o.user}"
                    data-speaking={here && voice.speaking[o.user] ? 'true' : 'false'}
                    data-silenced={quiet}
                    use:person={{ conn, id: o.user }}
                  >
                    <Avatar
                      id={o.user}
                      name={conn.memberName(o.user)}
                      size={24}
                      src={conn.avatarOf(o.user)}
                      bot={conn.isBot(o.user)}
                      speaking={here && !!voice.speaking[o.user]}
                    />
                    {#if o.screen && o.title}
                      <!-- What they say their screen shows: text of theirs, never markup. Cut where the row ends, whole on hover. -->
                      <span class="who">
                        <span class="truncate">{conn.memberName(o.user)}</span>
                        <span
                          class="truncate showing"
                          data-testid="screen-title-{o.user}"
                          title={t('voice.title.showing', { name: conn.memberName(o.user), title: isolated(o.title) })}
                        >
                          {t('voice.title.short', { title: isolated(o.title) })}
                        </span>
                      </span>
                    {:else}
                      <span class="truncate">{conn.memberName(o.user)}</span>
                    {/if}
                    {#if quiet}
                      <span class="state" title={t(QUIET[quiet])}><Icon name="mic-off" size={14} /></span>
                    {:else if o.deafened}
                      <span class="state" title={t('sidebar.occupant.deafened')}><Icon name="headphones-off" size={14} /></span>
                    {:else if o.muted}
                      <span class="state" title={t('sidebar.occupant.muted')}><Icon name="mic-off" size={14} /></span>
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
                        ? t('sidebar.screen.stopWatching', { name: conn.memberName(o.user) })
                        : t('sidebar.screen.watch', { name: conn.memberName(o.user) })}
                      title={watching ? t('sidebar.screen.stopWatchingShort') : t('sidebar.screen.watchShort')}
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
                    <span class="screen quiet" title={t('sidebar.occupant.sharing')} data-testid="screen-on-{o.user}">
                      <Icon name="screen" size={16} />
                    </span>
                  {/if}
                  {#if o.camera && here && !self}
                    {@const watching = !!voice.camera.watching[o.user]}
                    {@const label = t(watching ? 'voice.camera.stop' : 'voice.camera.watch', { name: conn.memberName(o.user) })}
                    <button
                      class="icon-btn screen"
                      class:watching
                      data-testid="camera-toggle-{o.user}"
                      aria-pressed={watching}
                      aria-label={label}
                      title={label}
                      onclick={() => {
                        voice.camera.watch(o.user, !watching);
                        if (!watching) app.drawer = 'none';
                      }}
                    >
                      <Icon name="camera" size={16} />
                    </button>
                  {:else if o.camera}
                    <span class="screen quiet" title={t('sidebar.occupant.camera')} data-testid="camera-on-{o.user}">
                      <Icon name="camera" size={16} />
                    </span>
                  {/if}
                </div>
              </li>
            {/each}
          </ul>
        {/each}
      </section>
    {/if}
  </div>

  {#if channelMenu && conn && channelMenu.conn === conn && ready && !app.dmView}
    {@const on = channelMenu.conn}
    {@const c = on.channel(channelMenu.id)}
    {#if c}
      {@const shown = `${c.kind === 'voice' ? '' : '#'}${c.name}`}
      <ContextMenu at={channelMenu.at} anchor={channelMenu.anchor} label={shown} testid="channel-menu" onclose={() => (channelMenu = null)}>
        {#snippet children(pick)}
          {#if on.hasChat(c) && (on.isUnread(c) || !!on.mentions[c.id])}
            <button class="menu-item" role="menuitem" data-testid="cm-read" onclick={() => pick(() => on.markRead(c.id))}>
              {t('sidebar.channel.markRead')}
            </button>
          {/if}
          <button class="menu-item" role="menuitem" data-testid="cm-copy-name" onclick={() => pick(() => void copyText(shown))}>
            {t('sidebar.channel.copyName')}
          </button>
          {#if c.kind === 'text' && on.managedChannels.some((x) => x.id === c.id)}
            <button class="menu-item" role="menuitem" data-testid="cm-files" onclick={() => pick(() => (app.dialog = { kind: 'files', conn: on, channel: c.id }))}>
              {t('sidebar.menu.files')}
            </button>
          {/if}
          {#if on.canManage && on.has('acl')}
            <button
              class="menu-item"
              role="menuitem"
              data-testid="cm-settings"
              onclick={() => pick(() => (app.dialog = { kind: 'channel-settings', conn: on, channel: c.id }))}
            >
              {t('sidebar.user.settings')}
            </button>
          {/if}
          {#if on.canManage}
            <button class="menu-item danger" role="menuitem" data-testid="cm-delete" onclick={() => pick(() => confirmDelete(c))}>
              {t('common.delete')}
            </button>
          {/if}
        {/snippet}
      </ContextMenu>
    {/if}
  {/if}

  {#if voice.active && voice.conn && app.soundboard}
    <Soundboard conn={voice.conn} anchor={voicePanel} opener={soundButton} onclose={() => (app.soundboard = false)} />
  {/if}
  {#if voice.active}
    <div
      class="voice"
      class:live={voice.status === 'connected'}
      data-testid="voice-panel"
      data-status={voice.status}
      data-silenced={voice.silenced}
      bind:this={voicePanel}
    >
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
          <!-- The microphone's state first, where the call is, as in the native client. -->
          <span class="hint truncate" data-testid="voice-place">
            {#if voice.status === 'connected' && !voice.silenced}{voice.deafened
                ? t('sidebar.voice.stateDeafened')
                : voice.muted
                  ? t('sidebar.voice.stateMuted')
                  : t('sidebar.voice.stateOn')}{' · '}{/if}{voiceChannelName}{voice.conn && voice.conn !== conn ? ` · ${voice.conn.name}` : ''}
          </span>
        {/if}
      </div>
      <div class="voice-actions">
        {#if voice.status !== 'failed'}
          {@const quiet = voice.silenced}
          {@const micLabel = quiet ? t(QUIET_SELF[quiet]) : voice.muted ? t('sidebar.voice.unmute') : t('sidebar.voice.mute')}
          <!-- While nobody can hear us the button says so, and is no switch. -->
          <button
            class="icon-btn"
            class:on={voice.muted}
            data-testid="voice-mute"
            aria-label={micLabel}
            aria-pressed={voice.muted}
            title={micLabel}
            disabled={!!quiet}
            onclick={() => voice.setMuted(!voice.muted)}
          >
            <Icon name={voice.muted || quiet ? 'mic-off' : 'mic'} />
          </button>
          <button
            class="icon-btn"
            class:on={voice.deafened}
            data-testid="voice-deafen"
            aria-label={voice.deafened ? t('sidebar.voice.undeafen') : t('sidebar.voice.deafen')}
            aria-pressed={voice.deafened}
            title={voice.deafened ? t('sidebar.voice.undeafen') : t('sidebar.voice.deafen')}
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
              bind:this={soundButton}
              aria-label={t('sidebar.voice.soundboard')}
              aria-expanded={app.soundboard}
              title={t('sidebar.voice.soundboard')}
              onclick={() => (app.soundboard = !app.soundboard)}
            >
              <Icon name="music" />
            </button>
          {/if}
          {#if voice.camera.canShow && !voice.conn?.isGuest}
            {@const on = voice.camera.on}
            {@const cameraLabel = t(on ? 'sidebar.voice.cameraStop' : voice.mayShare ? 'sidebar.voice.camera' : 'sidebar.voice.noCamera')}
            <button
              class="icon-btn"
              class:recording={on}
              data-testid="camera-button"
              aria-label={cameraLabel}
              aria-pressed={on}
              title={cameraLabel}
              disabled={!on && (voice.status !== 'connected' || !voice.mayShare)}
              onclick={() => voice.camera.press()}
            >
              <Icon name="camera" />
            </button>
          {/if}
          {#if voice.canShare && !voice.conn?.isGuest}
            <!-- One that waits for its call to be back is on, and can be ended. -->
            {@const shared = voice.shareOn}
            {@const noShare = !shared && !voice.mayShare}
            <button
              class="icon-btn"
              class:sharing={shared}
              class:on={shareMenu}
              bind:this={shareButton}
              data-testid="screen-share"
              aria-label={shared
                ? t('sidebar.voice.stopShare')
                : noShare
                  ? t('sidebar.voice.noShare')
                  : t('sidebar.voice.share')}
              aria-pressed={shared}
              aria-haspopup={shared ? undefined : 'menu'}
              aria-expanded={shared ? undefined : shareMenu}
              title={shared
                ? t('sidebar.voice.stopShareShort')
                : noShare
                  ? t('sidebar.voice.noShare')
                  : t('sidebar.voice.share')}
              disabled={!shared && (voice.status !== 'connected' || noShare)}
              onclick={() => {
                if (shared) voice.stopShare();
                else shareMenu = !shareMenu;
              }}
            >
              <Icon name="screen" />
            </button>
          {/if}
        {/if}
        <button
          class="icon-btn leave"
          data-testid="voice-leave"
          aria-label={voice.status === 'failed' ? t('sidebar.dismiss') : t('sidebar.voice.leave')}
          title={voice.status === 'failed' ? t('sidebar.dismiss') : t('sidebar.voice.leave')}
          onclick={() => voice.leave()}
        >
          <Icon name={voice.status === 'failed' ? 'x' : 'hangup'} />
        </button>
      </div>
      {#if shareMenu && !voice.sharing && voice.status === 'connected' && voice.mayShare}
        <div class="popover share-menu" role="menu" aria-label={t('sidebar.share.menu')} use:dismissable={{ close: () => (shareMenu = false), opener: shareButton }}>
          <span class="label">{t('sidebar.share.question')}</span>
          <button class="menu-item" role="menuitem" data-testid="screen-share-detail" onclick={() => share('detail')}>
            {t('sidebar.share.detail')}
          </button>
          <button class="menu-item" role="menuitem" data-testid="screen-share-motion" onclick={() => share('motion')}>
            {t('sidebar.share.motion')}
          </button>
          <div class="share-sound"><ShareSound /></div>
        </div>
      {/if}
      {#if voice.capture && voice.conn}
        <SharePreview stream={voice.capture} conn={voice.conn} />
      {/if}
    </div>
  {:else if voice.error}
    <button class="voice note" onclick={() => (voice.error = null)} title={t('sidebar.dismiss')}>
      <span class="hint">{voice.error}</span>
    </button>
  {/if}

  <div class="foot">
    <button class="me" aria-label={t('sidebar.user.settings')} data-testid="open-settings" onclick={() => (app.dialog = { kind: 'settings' })}>
      <span class="who">
        <Avatar
          id={app.identity.pub}
          name={app.identity.name}
          size={32}
          src={app.picture}
          speaking={!!voice.conn?.me && !!voice.speaking[voice.conn.me.id]}
        />
        {#if app.settings.data.dnd}
          <span class="dnd" data-testid="dnd-on" title={t('sidebar.user.dndOn')}></span>
        {/if}
      </span>
      <span class="truncate">{app.identity.name}</span>
      <span class="gear"><Icon name="sliders" size={16} /></span>
    </button>
    <button
      class="icon-btn"
      title={t('sidebar.user.menu')}
      aria-label={t('sidebar.user.menu')}
      aria-haspopup="menu"
      aria-expanded={userMenu}
      data-testid="user-menu"
      bind:this={userButton}
      onclick={() => (userMenu = !userMenu)}
    >
      <Icon name="more" size={20} />
    </button>
    {#if userMenu}
      <div class="popover user-menu" role="menu" use:dismissable={{ close: () => (userMenu = false), opener: userButton }}>
        <button
          class="menu-item"
          role="menuitemcheckbox"
          aria-checked={app.settings.data.dnd}
          data-testid="menu-dnd"
          onclick={() => {
            app.settings.data.dnd = !app.settings.data.dnd;
            app.settings.save();
          }}
        >
          {t('sidebar.user.dnd')}
          {#if app.settings.data.dnd}<span class="tick"><Icon name="check" size={16} /></span>{/if}
        </button>
      </div>
    {/if}
    {#if conn && ready && conn.has('cases_switch')}
      {@const waiting = conn.casesOn ? conn.cases.n : 0}
      <!-- What we have of cases on this server. A count where cases wait to be opened: the accent marks what is new (L2). -->
      <button
        class="icon-btn shelf"
        data-testid="open-collection"
        title={t('sidebar.user.collection')}
        aria-label={waiting > 0 ? tn('sidebar.user.collectionWaiting', waiting) : t('sidebar.user.collection')}
        onclick={() => app.openCollection(conn)}
      >
        <Icon name="case" size={20} />
        {#if waiting > 0}
          <span class="count rides" data-testid="cases-waiting" aria-hidden="true">{waiting}</span>
        {/if}
      </button>
    {/if}
  </div>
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

  /* Beside the title, which gives way to it. */
  .title.static:not(:last-child) {
    width: auto;
    flex: 1;
    min-width: 0;
  }

  .new-dm {
    flex: none;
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

  /* In the direct messages, which server the conversations below are on. */
  .server-label {
    padding: var(--s3) var(--s2) var(--s1);
    font-size: var(--fs-s);
    font-weight: var(--w-strong);
    color: var(--text-2);
  }

  .empty {
    padding: var(--s2);
  }

  /* The head of a list that folds: the whole line is the control. */
  .fold-head {
    flex: 1;
    min-width: 0;
    align-self: stretch;
    display: flex;
    align-items: center;
    gap: var(--s1);
    padding-right: var(--s2);
    border-radius: var(--radius-s);
  }

  .fold-mark {
    color: var(--text-3);
    transition: transform var(--dur) var(--ease);
  }

  .fold-head.folded .fold-mark {
    transform: rotate(-90deg);
  }

  .fold-head:hover .label {
    color: var(--text-2);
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

  .open-to {
    flex: none;
    display: inline-flex;
    color: var(--text-3);
  }

  .count,
  .dot {
    margin-left: auto;
  }

  /* The text of a voice channel: always there, since it says what is unread. */
  .chat {
    position: relative;
    display: inline-flex;
    align-items: center;
    justify-content: center;
    gap: var(--s1);
    width: auto;
    min-width: 28px;
    height: var(--h-small);
    margin-right: var(--s1);
    padding: 0 var(--s1);
  }

  .chat.open,
  .chat.unread {
    color: var(--text);
  }

  .chat.open {
    background: var(--fill);
  }

  .chat .dot {
    position: absolute;
    top: 3px;
    right: 3px;
    margin: 0;
  }

  .chat .count {
    margin: 0;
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

  .occupant-row:hover,
  .occupant-row:has(:global([aria-expanded='true'])) {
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

  /* What everyone sees for as long as it is lit. */
  .icon-btn.recording {
    background: var(--danger);
    color: var(--on-danger);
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

  /* A name with what its screen shows under it: the row grows by that line. */
  .occupant:has(.who) {
    height: auto;
    min-height: var(--h-control);
    padding-block: var(--s1);
  }

  .who {
    display: grid;
    min-width: 0;
    text-align: left;
    line-height: 1.25;
  }

  .showing {
    color: var(--text-3);
  }

  .state {
    margin-left: auto;
    color: var(--text-3);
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

  .foot {
    position: relative;
    flex: none;
    display: flex;
    align-items: center;
    gap: var(--s1);
    margin: var(--s2);
  }

  /* Centred on the corner of its button, cut out of the list behind it. */
  .shelf {
    position: relative;
    width: var(--h-control);
    height: var(--h-control);
  }

  .shelf .count {
    --ground: var(--surface-side);
    position: absolute;
    top: 0;
    right: 0;
    transform: translate(25%, -25%);
  }

  .me {
    flex: 1;
    min-width: 0;
    display: flex;
    align-items: center;
    gap: var(--s3);
    height: 48px;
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

  .user-menu {
    bottom: calc(100% + var(--s2));
    left: 0;
    right: 0;
    padding: var(--s1);
  }

  .user-menu .tick {
    margin-left: auto;
    color: var(--accent);
  }

  /* Do not disturb: a red disc with a bar, on the corner of one's picture. */
  .who {
    position: relative;
    display: flex;
  }

  .dnd {
    position: absolute;
    right: -2px;
    bottom: -2px;
    width: 12px;
    height: 12px;
    border-radius: var(--radius-full);
    background: var(--danger);
    box-shadow: 0 0 0 2px var(--surface-side);
  }

  .dnd::after {
    content: '';
    position: absolute;
    left: 3px;
    right: 3px;
    top: 5px;
    height: 2px;
    background: var(--on-danger);
  }

  /* Hanging up is set apart from the switches, in the colour of what ends something. */
  .voice-actions .leave {
    margin-left: var(--s2);
    color: var(--danger);
  }

  .voice-actions .leave:hover {
    background: var(--danger-soft);
  }
</style>
