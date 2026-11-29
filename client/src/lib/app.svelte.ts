import { importIdentity, loadIdentity, saveIdentity, type Identity } from './identity';
import { filesLabel } from './files';
import { Inbox } from './inbox.svelte';
import type { InboxEntry } from './inbox';
import { t, tn } from './i18n.svelte';
import { plainText } from './markup';
import { MAX_NAME_LEN, desktopOffer, limitOf, nameProblem, shouldNotice, type ChannelKind, type DesktopKey, type DesktopWord, type Ephemeral, type Message } from './protocol';
import { ServerConn, type ConnHooks, type Poke, type ReactionToMine } from './server.svelte';
import { LocalSounds } from './sounds.svelte';
import { Settings } from './settings.svelte';
import { cleanName, loadJson, parseHashParams, parseServerAddress, saveJson, preparePicture } from './util';
import { Voice } from './voice.svelte';

const SERVERS_KEY = 'schatter.servers';
const ACTIVE_KEY = 'schatter.active';
const AVATAR_KEY = 'schatter.avatar';

interface SavedServer {
  base: string;
  name: string;
}

export type Dialog =
  | { kind: 'settings' }
  | { kind: 'add-server' }
  | { kind: 'invite'; conn: ServerConn }
  | { kind: 'create-channel'; conn: ServerConn; channelKind: ChannelKind }
  | { kind: 'server-settings'; conn: ServerConn }
  | { kind: 'moderate'; conn: ServerConn; user: string; action: 'timeout' | 'kick' | 'ban' }
  | { kind: 'moderation'; conn: ServerConn }
  | { kind: 'notifications'; conn: ServerConn }
  | { kind: 'channel-settings'; conn: ServerConn; channel: string }
  | { kind: 'groups'; conn: ServerConn }
  | { kind: 'files'; conn: ServerConn; channel?: string }
  | { kind: 'confirm'; title: string; body: string; action: string; danger?: boolean; run: () => void };

const UPDATE_CHECK_MS = 5 * 60 * 1000;

function originBase(): string | null {
  if (location.protocol !== 'http:' && location.protocol !== 'https:') return null;
  return location.origin;
}

export class App {
  identity = $state<Identity>(loadIdentity());
  settings = new Settings();
  voice = new Voice(this.settings);
  servers = $state<ServerConn[]>([]);
  activeBase = $state<string | null>(null);
  dialog = $state<Dialog | null>(null);
  focused = $state(typeof document !== 'undefined' ? document.hasFocus() : true);
  /** Which side panel is open as an overlay on narrow screens. */
  drawer = $state<'none' | 'nav' | 'members'>('none');
  /** The notifications behind the bell. */
  inbox = new Inbox(this.identity.pub);
  started = false;

  private hooks: ConnHooks = {
    identity: () => this.identity,
    stripLocation: () => this.settings.data.stripLocation,
    isViewing: (conn, channelId) =>
      this.focused && this.active === conn && conn.activeChannel === channelId && this.dialog === null,
    onReady: (conn) => {
      void this.checkUpdate();
      this.voice.onConnReady(conn);
      // The picture kept here is this identity's: a server that has none of us yet gets it.
      if (this.avatar && !conn.me?.avatar) conn.setAvatar(this.avatar);
    },
    onDisconnected: (conn) => this.voice.onConnDisconnected(conn),
    onInfo: () => this.persistServers(),
    onUnseen: (conn, m, ping) => {
      this.listUnseen(conn, m, ping);
      this.notify(conn, m, ping);
    },
    onEphemeral: (conn, e) => this.notifyEphemeral(conn, e),
    onLeft: (conn) => this.removeServer(conn.base),
    onVoiceAnswer: (conn, sdp) => this.voice.onAnswer(conn, sdp),
    onVoiceOffer: (conn, sdp, screen) => this.voice.onOffer(conn, sdp, screen),
    onScreenCodecs: (conn, accepts) => this.voice.onScreenCodecs(conn, accepts),
    onVoiceClosed: (conn, reason) => this.voice.onClosed(conn, reason),
    onVoiceRefused: (conn, what, message) => this.voice.onRefused(conn, what, message),
    onVoiceState: (conn, state, prev) => this.voice.onState(conn, state, prev),
    onPoke: (conn, poke) => this.poked(conn, poke),
    onReactionToMine: (conn, r) => this.reacted(conn, r),
    onChannelRead: (conn, channelId) => this.inbox.channelRead(conn.base, channelId),
    onMessageGone: (conn, _channelId, id) => this.inbox.gone(conn.base, id),
  };

  constructor() {
    const saved = loadJson<SavedServer[]>(SERVERS_KEY, []).filter(
      (s) => s && typeof s.base === 'string' && /^https?:\/\//.test(s.base),
    );
    const origin = originBase();
    const list: SavedServer[] = [];
    if (origin) list.push(saved.find((s) => s.base === origin) ?? { base: origin, name: '' });
    for (const s of saved) if (!list.some((x) => x.base === s.base)) list.push(s);
    this.servers = list.map((s) => new ServerConn(s.base, this.hooks, s.name));

    // Invite / owner-claim links point at the server that served this page.
    const params = parseHashParams(location.hash);
    if ((params.invite || params.claim) && origin) {
      const conn = this.servers.find((s) => s.base === origin);
      if (conn) {
        conn.invite = params.invite;
        conn.claim = params.claim;
      }
      history.replaceState(null, '', location.pathname + location.search);
    }

    const wanted = loadJson<string | null>(ACTIVE_KEY, null);
    this.activeBase =
      (params.invite || params.claim ? origin : null) ??
      this.servers.find((s) => s.base === wanted)?.base ??
      this.servers[0]?.base ??
      null;

    window.addEventListener('focus', () => {
      this.focused = true;
      this.markActiveRead();
    });
    window.addEventListener('blur', () => {
      this.focused = false;
    });
    // A window hidden to the tray may not blur.
    document.addEventListener('visibilitychange', () => {
      this.focused = document.visibilityState === 'visible' && document.hasFocus();
    });

    this.bridgeDesktop();
    void this.checkUpdate();
    setInterval(() => void this.checkUpdate(), UPDATE_CHECK_MS);

    if (this.identity.name) this.start();
  }

  /** The browser only: the server this page came from now serves another build of it. */
  updateReady = $state(false);
  /** Told once and put off: this page does not ask again. */
  private updateLater = false;

  putOffUpdate(): void {
    this.updateLater = true;
    this.updateReady = false;
  }

  /** Asked at the start, whenever a server connection comes up, and every few minutes. */
  async checkUpdate(): Promise<void> {
    // The dev server proxies to a server with a build of its own.
    if (this.updateReady || this.updateLater || import.meta.env.DEV || !originBase()) return;
    try {
      const info = (await (await fetch('/api/info', { cache: 'no-store' })).json()) as { build?: unknown };
      this.updateReady = typeof info.build === 'string' && info.build !== __APP_BUILD__;
    } catch {
      /* out of reach: the next check asks again */
    }
  }

  /** Saved global keys that the desktop could not register (another program holds them). */
  desktopKeysRefused = $state<DesktopKey[]>([]);

  /** The app only: a newer version some connected server hands out, not yet noticed. */
  get desktopNotice(): { version: string; href: string; server: string; base: string } | null {
    const mine = typeof window !== 'undefined' ? window.schatterDesktop?.version : undefined;
    if (!mine) return null;
    for (const s of this.servers) {
      const o = s.info && desktopOffer(s.info, s.base);
      if (o && shouldNotice(o.version, mine, this.settings.data.desktopNoticed[s.base] ?? '')) {
        // The host, not the name: a server chooses its own name.
        return { version: o.version, href: o.href, server: new URL(s.base).host, base: s.base };
      }
    }
    return null;
  }

  noticed(base: string, version: string): void {
    this.settings.data.desktopNoticed[base] = version;
    this.settings.save();
  }

  /** The browser only: the package of the server this page came from. */
  get homeOffer(): ReturnType<typeof desktopOffer> {
    const home = originBase();
    const info = home && !window.schatterDesktop ? this.servers.find((s) => s.base === home)?.info : null;
    return info && home ? desktopOffer(info, home) : null;
  }

  /** Registers the keys; resolves to the names refused. */
  async applyDesktopKeys(keys: Record<DesktopKey, string | null>): Promise<DesktopKey[]> {
    const refused = (await window.schatterDesktop?.setKeys($state.snapshot(keys))) ?? [];
    this.desktopKeysRefused = refused;
    return refused;
  }

  /** In the desktop app: tell the tray the voice state and unread count, and take its keys. */
  private bridgeDesktop(): void {
    const desktop = typeof window !== 'undefined' ? window.schatterDesktop : undefined;
    if (!desktop) return;
    $effect.root(() => {
      $effect(() => {
        const v = this.voice;
        desktop.setVoiceState(!v.active ? 'off' : v.deafened ? 'deaf' : v.muted || v.silenced ? 'muted' : 'live');
      });
      // Direct messages already count in mentionTotal: a message to us is always a ping.
      $effect(() => desktop.setUnread(this.mentionTotal));
      // The tray speaks the language the page is in; an app older than that keeps its English.
      $effect(() => {
        const word = (name: DesktopWord) => t(`core.desktop.${name}`);
        desktop.setWords?.({
          show: word('show'),
          mute: word('mute'),
          deafen: word('deafen'),
          leave: word('leave'),
          quit: word('quit'),
          off: word('off'),
          live: word('live'),
          muted: word('muted'),
          deaf: word('deaf'),
          tray: word('tray'),
        });
      });
    });
    void this.applyDesktopKeys(this.settings.data.desktopKeys);
    desktop.onOpen((o) => {
      const conn = this.servers.find((s) => s.base === o.server);
      if (!conn) return;
      this.selectServer(conn.base);
      this.selectChannel(conn, o.channel);
    });
    desktop.onKey((k) => {
      const v = this.voice;
      if (k === 'leave') v.leave();
      else if (!v.active) return;
      else if (k === 'mute') v.setMuted(!v.muted);
      else v.setDeafened(!v.deafened);
    });
  }

  get active(): ServerConn | null {
    return this.servers.find((s) => s.base === this.activeBase) ?? null;
  }

  /** Connect to every saved server. Requires a display name. */
  start(): void {
    if (this.started) return;
    this.started = true;
    for (const s of this.servers) s.connect();
  }

  /** Unread messages that ping us, everywhere. */
  get mentionTotal(): number {
    return this.servers.reduce((sum, s) => sum + s.mentionTotal, 0);
  }

  /** A system notification, if the user asked for them and wants this one. */
  private notify(conn: ServerConn, m: Message, ping: boolean): void {
    const level = conn.notifyLevel(m.channel);
    if (level === 'none' || (level === 'mentions' && !ping)) return;
    if (!this.settings.data.notifications || this.focused) return;
    const desktop = window.schatterDesktop;
    if (!desktop && (typeof Notification === 'undefined' || Notification.permission !== 'granted')) return;
    const ch = conn.channel(m.channel);
    const where =
      ch?.kind === 'dm'
        ? t('core.notify.inDm', { server: conn.name })
        : t('core.notify.inChannel', { channel: ch?.name ?? '…', server: conn.name });
    const title = t('core.notify.title', { author: conn.memberName(m.author), where });
    const body = !this.settings.data.notifyPreview
      ? t('core.notify.newMessage')
      : (m.content ? plainText(m.content, (id) => conn.memberName(id)) : filesLabel(m.meta, (n) => tn('files.count', n))).slice(0, 200);
    if (desktop) return desktop.notify({ title, body, tag: m.id, server: conn.base, channel: m.channel });
    // The same tag in every tab of this browser: one notification, not several.
    const n = new Notification(title, { body, tag: m.id });
    n.onclick = () => {
      window.focus();
      this.selectServer(conn.base);
      this.selectChannel(conn, m.channel);
      n.close();
    };
  }

  /** A message that mentions us, or a direct message, goes on the list behind the bell. */
  private listUnseen(conn: ServerConn, m: Message, ping: boolean): void {
    if (!ping || conn.notifyLevel(m.channel) === 'none') return;
    this.inbox.add({
      kind: conn.channel(m.channel)?.kind === 'dm' ? 'dm' : 'mention',
      base: conn.base,
      channel: m.channel,
      msg: m.id,
      from: m.author,
      emoji: '',
      text: conn.wordsOf(m.content, m.meta),
      at: Date.now(),
      read: false,
    });
  }

  /**
   * Someone reacted to a message of ours: it goes on the list (read already if we watched it
   * happen), and a system notification if that was asked for. One taken back leaves the list.
   */
  private reacted(conn: ServerConn, r: ReactionToMine): void {
    if (!r.on) return this.inbox.takeBack(conn.base, r.id, r.user, r.emoji);
    if (conn.notifyLevel(r.channel) === 'none') return;
    const seen = this.hooks.isViewing(conn, r.channel);
    this.inbox.add({
      kind: 'reaction',
      base: conn.base,
      channel: r.channel,
      msg: r.id,
      from: r.user,
      emoji: r.emoji,
      text: r.text,
      at: Date.now(),
      read: seen,
    });
    if (seen || this.settings.data.notifyReactions !== true || !this.settings.data.notifications || this.focused) return;
    const desktop = window.schatterDesktop;
    if (!desktop && (typeof Notification === 'undefined' || Notification.permission !== 'granted')) return;
    const ch = conn.channel(r.channel);
    const where =
      ch?.kind === 'dm'
        ? t('core.notify.inDm', { server: conn.name })
        : t('core.notify.inChannel', { channel: ch?.name ?? '…', server: conn.name });
    const title = t('chat.inbox.reactionNotify', { name: conn.memberName(r.user), emoji: r.emoji, where });
    const body = this.settings.data.notifyPreview ? r.text : '';
    const tag = `${r.id} ${r.user.slice(0, 16)} ${r.emoji}`;
    if (desktop) return desktop.notify({ title, body, tag, server: conn.base, channel: r.channel });
    const n = new Notification(title, { body, tag });
    n.onclick = () => {
      window.focus();
      this.selectServer(conn.base);
      this.selectChannel(conn, r.channel);
      conn.jump(r.channel, r.id);
      n.close();
    };
  }

  /** An entry of the list was opened: to its server, its channel and its message, and it is read. */
  openEntry(e: InboxEntry): void {
    this.inbox.markRead(e.key);
    const conn = this.servers.find((s) => s.base === e.base);
    if (!conn) return;
    this.selectServer(conn.base);
    if (e.kind === 'poke' || !conn.channel(e.channel)) return;
    // Jumping first: it loads the place around the message, which selecting then leaves alone.
    if (!conn.logs[e.channel]?.loading) conn.jump(e.channel, e.msg);
    this.selectChannel(conn, e.channel);
  }

  /**
   * Every entry read, and the channels in which something was said to us read too: the same as
   * opening each of them, told to the server the way reading always is.
   */
  readAll(): void {
    for (const e of this.inbox.entries) {
      if (e.read || (e.kind !== 'mention' && e.kind !== 'dm')) continue;
      this.servers.find((s) => s.base === e.base)?.markRead(e.channel);
    }
    this.inbox.markAllRead();
  }

  /** Someone wants our attention: a sound, and a notification if the window is not in front. */
  private poked(conn: ServerConn, poke: Poke): void {
    this.voice.cue('poke');
    this.inbox.add({
      kind: 'poke',
      base: conn.base,
      channel: '',
      msg: poke.id,
      from: poke.from,
      emoji: '',
      text: poke.text,
      at: poke.at,
      read: false,
    });
    if (!this.settings.data.notifications || this.focused) return;
    const desktop = window.schatterDesktop;
    if (!desktop && (typeof Notification === 'undefined' || Notification.permission !== 'granted')) return;
    const title = t('people.poke.title', { name: conn.memberName(poke.from), server: conn.name });
    const body = poke.text || t('people.poke.noText');
    if (desktop) return desktop.notify({ title, body, tag: poke.id, server: conn.base, channel: conn.activeChannel ?? '' });
    const n = new Notification(title, { body, tag: poke.id });
    n.onclick = () => {
      window.focus();
      this.selectServer(conn.base);
      n.close();
    };
  }

  /**
   * Never with what it says: a notification outlives the message in the system's list of them,
   * which is what an ephemeral message must not do.
   */
  private notifyEphemeral(conn: ServerConn, e: Ephemeral): void {
    const level = conn.notifyLevel(e.channel);
    const dm = conn.channel(e.channel)?.kind === 'dm';
    if (level === 'none' || (level === 'mentions' && !dm)) return;
    if (!this.settings.data.notifications || this.focused) return;
    const desktop = window.schatterDesktop;
    if (!desktop && (typeof Notification === 'undefined' || Notification.permission !== 'granted')) return;
    const ch = conn.channel(e.channel);
    const where = dm
      ? t('core.notify.inDm', { server: conn.name })
      : t('core.notify.inChannel', { channel: ch?.name ?? '…', server: conn.name });
    const title = t('core.notify.title', { author: conn.memberName(e.author), where });
    const body = t('core.notify.ephemeral');
    if (desktop) return desktop.notify({ title, body, tag: e.id, server: conn.base, channel: e.channel });
    const n = new Notification(title, { body, tag: e.id });
    n.onclick = () => {
      window.focus();
      this.selectServer(conn.base);
      this.selectChannel(conn, e.channel);
      n.close();
    };
  }

  private persistServers(): void {
    const list: SavedServer[] = this.servers.map((s) => ({ base: s.base, name: s.cachedName }));
    saveJson(SERVERS_KEY, list);
  }

  markActiveRead(): void {
    const conn = this.active;
    if (conn?.activeChannel && this.focused) conn.markRead(conn.activeChannel);
  }

  selectServer(base: string): void {
    this.activeBase = base;
    saveJson(ACTIVE_KEY, base);
    const conn = this.active;
    if (conn?.activeChannel) {
      conn.ensureHistory(conn.activeChannel);
      this.markActiveRead();
    }
  }

  selectChannel(conn: ServerConn, channelId: string): void {
    conn.select(channelId);
    this.drawer = 'none';
  }

  /** On a narrow screen the member list is a drawer; on a wide one it folds away, and stays so (the settings keep it). */
  toggleMembers(): void {
    if (window.matchMedia('(max-width: 1040px)').matches) {
      this.drawer = this.drawer === 'members' ? 'none' : 'members';
    } else {
      this.settings.data.membersFolded = !this.settings.data.membersFolded;
      this.settings.save();
    }
  }

  closeDialog(): void {
    this.dialog = null;
    this.markActiveRead();
  }

  /** Add a server by URL, host or invite link. Returns an error message or null. */
  addServer(input: string): string | null {
    const parsed = parseServerAddress(input);
    if (!parsed) return t('core.add.notAddress');
    if (location.protocol === 'https:' && parsed.base.startsWith('http:')) {
      return t('core.add.httpsOnly');
    }
    let conn = this.servers.find((s) => s.base === parsed.base);
    if (conn) {
      if (parsed.invite && conn.status !== 'ready') conn.submitInvite(parsed.invite);
    } else {
      conn = new ServerConn(parsed.base, this.hooks);
      conn.invite = parsed.invite;
      conn.claim = parsed.claim;
      this.servers.push(conn);
      this.persistServers();
      if (this.started) conn.connect();
    }
    this.selectServer(parsed.base);
    return null;
  }

  removeServer(base: string): void {
    const conn = this.servers.find((s) => s.base === base);
    if (!conn) return;
    this.voice.onConnRemoved(conn);
    conn.dispose();
    this.inbox.forgetServer(base);
    this.servers = this.servers.filter((s) => s.base !== base);
    this.persistServers();
    if (this.activeBase === base) {
      this.activeBase = this.servers[0]?.base ?? null;
      saveJson(ACTIVE_KEY, this.activeBase);
    }
  }

  /** The soundboard is open: a small panel beside the voice controls, not a dialog. */
  soundboard = $state(false);

  /** Our own soundboard buttons; they stay in this browser. */
  sounds = new LocalSounds();

  /**
   * Our own picture as a `data:` URL, as it was last chosen in this browser; kept so that a
   * server we join later gets it too. It belongs to the identity it was chosen for and is
   * dropped when another one is imported. The identity file does not carry it: the servers do.
   */
  avatar = $state<string | null>(loadJson<string | null>(AVATAR_KEY, null));

  /**
   * Our picture as we are shown it: what the server looked at holds of us, which is what the
   * others there see, also when it was chosen on another device. The copy kept here stands in
   * where that server has none.
   */
  get picture(): string | undefined {
    const conn = this.active;
    // While reconnecting after an import, `me` is still who we were.
    const held = conn?.me?.id === this.identity.pub ? conn.pictureUrl(conn.me.avatar) : undefined;
    return held ?? this.avatar ?? undefined;
  }

  /** Set or remove the picture here and on every connected server. Throws with the reason. */
  async setAvatar(file: File | null): Promise<void> {
    // Prepared for the strictest of the servers, so that all of them take it.
    const limits = this.servers.filter((s) => s.connected).map((s) => s.pictureLimits);
    const picture = file
      ? await preparePicture(
          file,
          Math.min(256 * 1024, ...limits.map((l) => l[0])),
          Math.min(1024, ...limits.map((l) => l[1])),
        )
      : null;
    this.avatar = picture;
    saveJson(AVATAR_KEY, picture);
    for (const s of this.servers) if (s.connected) s.setAvatar(picture);
  }

  private lastActive = 0;

  /** The person did something. Told to the servers at most twice a minute. */
  noteActive(): void {
    const now = Date.now();
    if (now - this.lastActive < 30_000) return;
    this.lastActive = now;
    for (const s of this.servers) s.active();
  }

  /** Characters a display name may have: one name goes to every server, so the least any of them allows. */
  get nameLimit(): number {
    const told = this.servers.map((s) => limitOf(s.info, 'name'));
    return told.length > 0 ? Math.min(...told) : MAX_NAME_LEN;
  }

  /** Set the display name here and on every connected server. False for a name a server would refuse. */
  setName(raw: string): boolean {
    const name = cleanName(raw);
    if (nameProblem(name, this.nameLimit)) return false;
    this.identity = { ...this.identity, name };
    saveIdentity(this.identity);
    if (!this.started) {
      this.start();
    } else {
      for (const s of this.servers) s.setName(name);
    }
    return true;
  }

  /** Replace the identity with an imported one and reconnect everywhere. */
  importIdentity(text: string): void {
    const next = importIdentity(text);
    if (!next.name) next.name = this.identity.name;
    this.voice.leave();
    if (next.pub !== this.identity.pub) {
      // The picture kept here was chosen for the identity that goes; it is not the new one's to wear.
      this.avatar = null;
      saveJson(AVATAR_KEY, null);
    }
    this.identity = next;
    saveIdentity(next);
    this.inbox.setUser(next.pub);
    if (this.started) {
      for (const s of this.servers) s.reconnect();
    } else if (next.name) {
      this.start();
    }
  }
}

export const app = new App();

// A handle on the app for the browser test (e2e/smoke.mjs), which reads state and drives a few
// things no button reaches. It holds everything the page holds, the identity included, so it is
// only put there on a page that was asked to before it loaded: the test sets the flag in an init
// script. Nothing that comes later finds the app under a known name.
if (typeof window !== 'undefined' && (window as unknown as { __schatterTest?: unknown }).__schatterTest === true) {
  (window as unknown as { __schatter: App }).__schatter = app;
}
