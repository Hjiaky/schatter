import { BLINK_MS, shouldBlink, type AttentionTrigger } from './attention';
import { holdsIdentity, identitySetAside, loadIdentity, readIdentity, saveIdentity, type Identity, type Locked } from './identity';
import { filesLabel, sha256Hex } from './files';
import { SvelteMap } from 'svelte/reactivity';
import { Inbox } from './inbox.svelte';
import type { InboxEntry } from './inbox';
import { t, tn } from './i18n.svelte';
import { plainText } from './markup';
import { MAX_NAME_LEN, desktopOffer, desktopUpdate, limitOf, nameProblem, newerVersion, shouldNotice, type AppPackage, type Channel, type ChannelKind, type DesktopBridge, type DesktopKey, type DesktopWord, type Ephemeral } from './protocol';
import { ServerConn, type ConnHooks, type Poke, type ReactionToMine, type Heard } from './server.svelte';
import { LocalSounds } from './sounds.svelte';
import { Staged, type StagedFile } from './staged';
import { Settings } from './settings.svelte';
import { canStore, cleanName, fingerprint, hasStored, loadJson, parseHashParams, parseServerAddress, refusedHere, saveJson, prepareCard, preparePicture } from './util';
import { Voice } from './voice.svelte';
import { createIdentity } from './identity';
import { AVATAR_KEY, CARD_KEY, keyring } from './keyring.svelte';
import { GameSession, loadModule } from './game/session.svelte';
import { invitationIn, invitationTo, newTableId, playable, type Invitation } from './game/invitation';
import { PUSH_SCOPE, canPush, syncPush } from './push';
import { REPEATS, keyAction, keyTypes, type KeyAction } from './keys';
import { GAMES, type GameId, type GameInfo, type Hashes } from './game/games';

const SERVERS_KEY = 'schatter.servers';
const ACTIVE_KEY = 'schatter.active';

interface SavedServer {
  base: string;
  name: string;
}

export type Dialog =
  | { kind: 'settings'; tab?: 'profile' | 'about' }
  | { kind: 'add-server' }
  | { kind: 'new-dm' }
  | { kind: 'invite'; conn: ServerConn }
  | { kind: 'create-channel'; conn: ServerConn; channelKind: ChannelKind }
  | { kind: 'server-settings'; conn: ServerConn }
  /** The owner switches guest mode on: what comes with it is asked first. */
  | { kind: 'guest-mode'; conn: ServerConn }
  | { kind: 'moderate'; conn: ServerConn; user: string; action: 'timeout' | 'kick' | 'ban' }
  | { kind: 'moderation'; conn: ServerConn }
  | { kind: 'notifications'; conn: ServerConn }
  | { kind: 'channel-settings'; conn: ServerConn; channel: string }
  | { kind: 'groups'; conn: ServerConn }
  /** What we have of cases on a server: the cases, opening one, the items, our card. */
  | { kind: 'collection'; conn: ServerConn }
  /** The owner gives a member cases. */
  | { kind: 'gift-cases'; conn: ServerConn; user: string }
  | { kind: 'files'; conn: ServerConn; channel?: string }
  /** `other`: a button beside the action that does something first and leaves the question open ("Export first"). */
  /** Saves the identity as a file; `back` is what stands there again afterwards. */
  | { kind: 'identity-export'; back: Dialog | null }
  /** Asks for the password of a file; `done` gets what was in it. */
  | { kind: 'identity-unlock'; locked: Locked; done: (id: Identity) => void }
  /** `told`: there is nothing to decide, so there is one way out of it. */
  | { kind: 'confirm'; title: string; body: string; action: string; danger?: boolean; told?: true; run: () => void; other?: { label: string; run: () => void } };

const UPDATE_CHECK_MS = 5 * 60 * 1000;

function originBase(): string | null {
  if (location.protocol !== 'http:' && location.protocol !== 'https:') return null;
  return location.origin;
}

/** A newer version of the app on a server: `server` is its host, `self` whether the app can load and install it itself. */
export interface AppOffer {
  version: string;
  href: string;
  sha256: string;
  size: number;
  sig?: string;
  server: string;
  base: string;
  self: boolean;
}

/** An offer as the app's main process takes it. */
const packageOf = (o: { href: string; sha256: string; size: number; version: string; sig?: string }): AppPackage => ({ url: o.href, sha256: o.sha256, size: o.size, version: o.version, sig: o.sig });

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
  /**
   * The direct messages of every server are in view, as their own place in the rail, instead of
   * one server's channels. It follows the open conversation: opening a direct message from
   * anywhere (a member's menu, a notification) shows this view.
   */
  dmView = $state(false);
  /** The notifications behind the bell. */
  inbox = new Inbox(this.identity.pub);
  /** Files attached in composers and not sent yet; they outlive the view of their server. */
  staged = new Staged<StagedFile>(new SvelteMap());
  started = false;
  /** A game in this window: two at it, or a table on a server. One at a time. */
  game = $state<GameSession | null>(null);
  /** Whether games are heard (for as long as the page is open). */
  gameSound = $state(true);
  /** The SHA-256 of each game's module, once they are loaded: which invitations this client can take up. */
  gameHashes = $state.raw<Hashes | null>(null);
  /** The game picked in the games menu, and how many it was last set to be played by. */
  gamePick = $state<GameId>(GAMES[0].id);
  gameSeats = $state<Partial<Record<GameId, number>>>({});
  /** The table this client sits at, on one server, and who the server last said sits there. */
  /** Whether each server had tables when it last said what it can do. */
  private tablesOn = new WeakMap<ServerConn, boolean>();
  private atTable = $state.raw<{ conn: ServerConn; id: string; channel: string; users: string[]; game: GameInfo; seats: number } | null>(null);
  private gameStarting = false;
  /** What games did, newest last (the browser test reads it). */
  gameTrace: string[] = [];
  /** Browser: the tab's title is in the other half of a blink (App.svelte). */
  blinking = $state(false);
  private blinkTimer: ReturnType<typeof setInterval> | null = null;

  private hooks: ConnHooks = {
    identity: () => this.identity,
    stripLocation: () => this.settings.data.stripLocation,
    isViewing: (conn, channelId) =>
      this.focused && this.active === conn && conn.activeChannel === channelId && this.dialog === null,
    onReady: (conn) => {
      if (conn === this.home && this.pushed) this.openPushed(this.pushed);
      void this.checkUpdate();
      this.voice.onConnReady(conn);
      // The picture kept here is this identity's: a server that has none of us yet gets it.
      if (this.avatar && !conn.me?.avatar) conn.setAvatar(this.avatar);
      // And so with the picture behind our card, where the server knows such a thing.
      void this.syncCard(conn);
    },
    onAdmitted: (conn) => {
      // A guest has no pictures: now the server gets the ones kept here.
      if (this.avatar && !conn.me?.avatar) conn.setAvatar(this.avatar);
      void this.syncCard(conn);
    },
    onDisconnected: (conn) => {
      this.voice.onConnDisconnected(conn);
      // Messages missed meanwhile cannot be caught up yet: the game would stop at the gap.
      if (this.atTable?.conn === conn) this.tableGone(t('games.ended.lost'));
    },
    onInfo: (conn) => {
      this.persistServers();
      const on = conn.has('table');
      const was = this.tablesOn.get(conn);
      this.tablesOn.set(conn, on);
      if (on || was === false) return;
      if (this.atTable?.conn === conn) this.tableGone(t('games.ended.off'));
      // Said in these words even if the table's end came first: it is the reason.
      const game = this.game;
      if (game?.where.k === 'table' && game.where.base === conn.base) game.endBecause(t('games.ended.off'));
    },
    onUnseen: (conn, m, ping) => {
      this.listUnseen(conn, m, ping);
      this.notify(conn, m, ping);
    },
    onEphemeral: (conn, e) => this.notifyEphemeral(conn, e),
    onLeft: (conn) => this.removeServer(conn.base),
    onVoiceAnswer: (conn, sdp, call) => this.voice.onAnswer(conn, sdp, call),
    onVoiceOffer: (conn, sdp, screen, camera, call) => this.voice.onOffer(conn, sdp, screen, camera, call),
    onScreenCodecs: (conn, accepts) => this.voice.onScreenCodecs(conn, accepts),
    onCameraCodecs: (conn, accepts) => this.voice.onCameraCodecs(conn, accepts),
    onCameraStill: (conn, user, data) => this.voice.onCameraStill(conn, user, data),
    onLayersWanted: (conn, kind, layers) => this.voice.onLayersWanted(conn, kind, layers),
    onLayerShown: (conn, kind, user, layer, layers) => {
      if (conn === this.voice.conn) this.voice.sizes.onShown(kind, user, layer, layers);
    },
    onLine: (conn, lost) => {
      if (conn === this.voice.conn) this.voice.sizes.onLine(lost);
    },
    onWatchRefused: (conn, user, message) => this.voice.onWatchRefused(conn, user, message),
    onVoiceClosed: (conn, reason, call) => this.voice.onClosed(conn, reason, call),
    onVoiceRefused: (conn, what, message, call) => this.voice.onRefused(conn, what, message, call),
    onVoiceState: (conn, state, prev) => this.voice.onState(conn, state, prev),
    onPoke: (conn, poke) => this.poked(conn, poke),
    onPushRefused: (conn, message) => {
      if (conn === this.home) this.pushProblem = message;
    },
    onTable: (conn, id, _channel, users) => this.tableSeen(conn, id, users),
    onTableData: (conn, id, from, data) => {
      const at = this.atTable;
      if (at?.conn === conn && at.id === id && this.game?.where.k === 'table') this.game.arrived(from, data);
    },
    onTableError: (conn, id, message) => {
      if (this.atTable?.conn === conn && this.atTable.id === id) this.tableGone(message);
    },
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
    this.pushed = params.open ?? null;
    if ((params.invite || params.claim || params.open) && origin) {
      const conn = this.servers.find((s) => s.base === origin);
      if (conn) {
        conn.invite = params.invite;
        conn.claim = params.claim;
      }
      history.replaceState(null, '', location.pathname + location.search);
    }

    const wanted = loadJson<string | null>(ACTIVE_KEY, null);
    this.activeBase =
      (params.invite || params.claim || params.open ? origin : null) ??
      this.servers.find((s) => s.base === wanted)?.base ??
      this.servers[0]?.base ??
      null;

    this.voice.onPeer = (kind) => this.attend(kind);
    window.addEventListener('focus', () => {
      this.focused = true;
      this.stopAttention();
      this.markActiveRead();
      for (const s of this.servers) s.lookAgain();
    });
    window.addEventListener('blur', () => {
      this.focused = false;
    });
    // A window hidden to the tray may not blur.
    document.addEventListener('visibilitychange', () => {
      this.focused = document.visibilityState === 'visible' && document.hasFocus();
      if (this.focused) this.stopAttention();
      if (document.visibilityState === 'visible') for (const s of this.servers) s.lookAgain();
      else this.voice.camera.outOfSight();
    });

    // Back on the network: the servers that were given up on get another try.
    window.addEventListener('online', () => {
      if (!this.started) return;
      for (const s of this.servers) if (s.status === 'error' && s.errorCode === 'unreachable') s.reconnect();
    });

    this.bridgeDesktop();
    this.bridgePush();
    void this.checkUpdate();
    setInterval(() => void this.checkUpdate(), UPDATE_CHECK_MS);

    if (this.identity.name) this.start();
    // In the desktop app: the key is sealed with the system's keyring, once the window stands.
    void keyring.settle(this.identity);
    // fix-10 (R11-5): a stored identity that could not be read was kept aside, not overwritten; the person is told where.
    if (keyring.held !== null) this.tell(t('core.identity.setAsideTitle'), t('core.identity.held'));
    else if (identitySetAside) this.tell(t('core.identity.setAsideTitle'), t('core.identity.setAside', { key: identitySetAside }));
    else if (keyring.offer) {
      // Nobody has to enter a password to be here: whoever had to is told how to do without, once.
      keyring.offered();
      this.dialog = {
        kind: 'confirm',
        title: t('core.keyring.offerTitle'),
        body: `${t('core.keyring.offer')} ${t('settings.keyring.unsealBody')}`,
        action: t('settings.keyring.unseal'),
        danger: true,
        run: () => void keyring.switchOff(this.identity).then((done) => done || this.tell(t('settings.keyring.unseal'), t('core.keyring.notKept'))),
      };
    }
  }

  /** The browser only: the server this page came from now serves another build of it. */
  updateReady = $state(false);
  /**
   * The app only: the version it now is, when it was another the last time it ran; said once, as
   * the native client says it, with the way to what changed. Null otherwise.
   */
  updatedTo = $state<string | null>(updatedTo());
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

  /** The app only: the newer versions the connected servers hand out, in the order of the servers. */
  private appOffers(): AppOffer[] {
    const desktop = typeof window !== 'undefined' ? window.schatterDesktop : undefined;
    if (!desktop?.version) return [];
    const offers: AppOffer[] = [];
    for (const s of this.servers) {
      // Only a server reached over HTTPS is heard on this (`desktopUpdate`), so the package comes over HTTPS too.
      const o = s.info && desktopUpdate(s.info, s.base);
      if (!o || !newerVersion(o.version, desktop.version)) continue;
      // Nothing is said of a package the release key did not sign: a server could name any program.
      if (desktop.offerSigned?.(packageOf(o)) !== true) continue;
      // The host, not the name: a server chooses its own name.
      offers.push({ ...o, server: new URL(s.base).host, base: s.base, self: desktop.canUpdate === true && o.href.startsWith('https:') });
    }
    return offers;
  }

  /** The app only: a newer version some connected server hands out, not yet noticed. */
  get desktopNotice(): AppOffer | null {
    const mine = window.schatterDesktop?.version ?? '';
    return this.appOffers().find((o) => shouldNotice(o.version, mine, this.settings.data.desktopNoticed[o.base] ?? '')) ?? null;
  }

  /** The app only: the newest version on offer, noticed or not. */
  get appOffer(): AppOffer | null {
    return this.appOffers().reduce<AppOffer | null>((best, o) => (best && !newerVersion(o.version, best.version) ? best : o), null);
  }

  /** The app only: the version it is loading, or has loaded, to replace itself with. `putOff`: its notice is closed. */
  appUpdate = $state<{ version: string; server: string; state: 'loading' | 'ready' | 'failed'; part: number; putOff: boolean } | null>(null);

  /** Loads the offered version. Only ever called from a click: the app replaces itself on the user's word alone. */
  async loadAppUpdate(o: AppOffer): Promise<void> {
    const desktop = window.schatterDesktop;
    if (!desktop?.update || !o.self || this.appUpdate?.state === 'loading' || this.appUpdate?.state === 'ready') return;
    const mine = { version: o.version, server: o.server, part: 0, putOff: false };
    this.appUpdate = { ...mine, state: 'loading' };
    const r = await desktop.update(packageOf(o)).catch(() => 'failed');
    // Also when its notice was closed meanwhile: the question about the restart is asked.
    this.appUpdate = { ...mine, part: 100, state: r === 'ready' ? 'ready' : 'failed' };
  }

  /** Installs what was loaded and starts the app again; the user said yes to that. */
  async restartToUpdate(): Promise<void> {
    if (this.appUpdate?.state !== 'ready') return;
    const ok = await window.schatterDesktop?.restartToUpdate?.().catch(() => false);
    if (!ok && this.appUpdate) this.appUpdate = { ...this.appUpdate, state: 'failed', putOff: false };
  }

  noticed(base: string, version: string): void {
    this.settings.data.desktopNoticed[base] = version;
    this.settings.save();
  }

  /** The browser only: the packages of the server this page came from, one for each app it hands out. */
  get homeOffers(): (NonNullable<ReturnType<typeof desktopOffer>> & { app: 'desktop' | 'native' })[] {
    const home = originBase();
    const info = home && !window.schatterDesktop ? this.servers.find((s) => s.base === home)?.info : null;
    if (!info || !home) return [];
    return (['native', 'desktop'] as const).flatMap((app) => {
      const offer = desktopOffer(info, home, app);
      return offer ? [{ app, ...offer }] : [];
    });
  }

  /** Registers the keys; resolves to the names refused. */
  async applyDesktopKeys(keys: Record<DesktopKey, string | null>): Promise<DesktopKey[]> {
    const refused = (await window.schatterDesktop?.setKeys($state.snapshot(keys))) ?? [];
    this.desktopKeysRefused = refused;
    return refused;
  }

  /** The app only: how the key to talk can be heard while another program is in front; undefined until it said. */
  talkWay = $state<'look' | 'portal' | 'none' | null>();

  /** The app only: tells it the key to talk, for as long as it is to be heard in other programs. */
  private bridgeTalkKey(desktop: DesktopBridge): void {
    if (!desktop.talkWay || !desktop.setTalkKey) return;
    const s = this.settings.data;
    /** What the key types where it is, for the desktop's own dialog; null where the browser cannot say. */
    let typed = $state<{ code: string; types: string | null }>({ code: '', types: null });
    $effect(() => {
      if (s.mode === 'ptt' && this.talkWay === undefined) void desktop.talkWay?.().then((way) => (this.talkWay = way));
    });
    $effect(() => {
      const code = s.pttKey;
      if (s.mode !== 'ptt' || !s.pttElsewhere) return;
      void keyTypes(code).then((types) => {
        if (s.pttKey === code) typed = { code, types };
      });
    });
    $effect(() => {
      const on = s.mode === 'ptt' && s.pttElsewhere && typed.code === s.pttKey;
      desktop.setTalkKey?.(on ? { ...$state.snapshot(typed), call: this.voice.active && this.voice.status !== 'failed', words: t('settings.voice.ptt') } : null);
    });
    desktop.onTalk?.((k) => this.voice.heldElsewhere(k));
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
        // Behind its tooltip goes what others see of us: with the window in the tray, nothing else says it.
        const { camera, shareOn } = this.voice;
        const seen = camera.on && shareOn ? 'both' : camera.on ? 'camera' : shareOn ? 'screen' : null;
        const state = (name: DesktopWord) => (seen ? `${word(name)}, ${t(`core.desktop.${seen}`)}` : word(name));
        desktop.setWords?.({
          show: word('show'),
          mute: word('mute'),
          deafen: word('deafen'),
          leave: word('leave'),
          quit: word('quit'),
          off: word('off'),
          live: state('live'),
          muted: state('muted'),
          deaf: state('deaf'),
          tray: word('tray'),
        });
      });
      this.bridgeTalkKey(desktop);
    });
    void this.applyDesktopKeys(this.settings.data.desktopKeys);
    desktop.onUpdateProgress?.((part) => {
      if (this.appUpdate?.state === 'loading' && Number.isFinite(part)) this.appUpdate.part = Math.min(100, Math.max(0, Math.round(part)));
    });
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

  /** The channel shown: in the direct messages only a conversation, in a server's view only its channels. */
  get inView(): { conn: ServerConn; channel: Channel } | null {
    const conn = this.active;
    const channel = conn?.status === 'ready' ? conn.channel(conn.activeChannel) : undefined;
    return conn && channel && (channel.kind === 'dm') === this.dmView ? { conn, channel } : null;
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

  /**
   * The window asks to be looked at, if this event is one chosen for it and it is not in front:
   * the desktop app blinks the taskbar icon until the window is focused, a browser the tab's title.
   * Best effort: some systems show neither.
   */
  private attend(trigger: AttentionTrigger, muted = false): void {
    if (this.settings.data.dnd || !shouldBlink(trigger, this.settings.data.attention, this.focused, muted)) return;
    const desktop = window.schatterDesktop;
    if (desktop?.flash) return desktop.flash(true);
    if (this.blinkTimer) return;
    this.blinking = true;
    this.blinkTimer = setInterval(() => (this.blinking = !this.blinking), BLINK_MS);
  }

  private stopAttention(): void {
    window.schatterDesktop?.flash?.(false);
    if (this.blinkTimer) clearInterval(this.blinkTimer);
    this.blinkTimer = null;
    this.blinking = false;
  }

  /** The server this page comes from: the only one a service worker of this page can belong to. */
  get home(): ServerConn | undefined {
    const origin = originBase();
    return this.servers.find((s) => s.base === origin);
  }

  /** Why notifications with no Schatter open could not be set up; null when nothing went wrong. */
  pushProblem = $state<string | null>(null);
  /** The channel of a notification that was tapped, until its server is ready. */
  private pushed: string | null = null;

  /** Keeps the browser's subscription as the settings and the server this page comes from have it. */
  private bridgePush(): void {
    if (!canPush()) return;
    navigator.serviceWorker.addEventListener('message', (e) => {
      const open = (e.data as { open?: unknown } | null)?.open;
      if (typeof open === 'string') this.openPushed(open);
    });
    let last: Promise<void> = Promise.resolve();
    $effect.root(() => {
      $effect(() => {
        const { home } = this;
        const s = this.settings.data;
        const asked = s.push && s.notifications && !s.dnd && !!home;
        // Not known yet what the server does: as it was.
        if (asked && home.status !== 'ready') return;
        const key = asked && home.has('push') ? home.info?.push : undefined;
        const want = key && home ? { key, words: t('core.push.new', { server: home.name }) } : null;
        last = last
          .then(() => {
            this.pushProblem = null;
            return syncPush(want, (msg) => home?.send(msg));
          })
          .catch((e: unknown) => {
            if (want) this.pushProblem = (e as Error).message || String(e);
          });
      });
    });
  }

  private openPushed(channel: string): void {
    const { home } = this;
    if (home?.status !== 'ready') {
      this.pushed = channel;
      return;
    }
    this.pushed = null;
    if (!home.channel(channel)) return;
    this.selectServer(home.base);
    this.selectChannel(home, channel);
  }

  /** Puts a system notification up in the browser; `open` is what a click on it does. */
  private popup(conn: ServerConn, channel: string, title: string, options: NotificationOptions, open: () => void): void {
    try {
      const n = new Notification(title, options);
      n.onclick = () => {
        window.focus();
        open();
        n.close();
      };
    } catch {
      // On a phone only a worker may: the one for push, where that is switched on.
      const data = { channel: conn === this.home ? channel : '' };
      void navigator.serviceWorker
        ?.getRegistration(PUSH_SCOPE)
        .then((reg) => reg?.showNotification(title, { ...options, data }))
        .catch(() => {});
    }
  }

  /** System notifications are asked for and not held back by do not disturb. */
  private get notifying(): boolean {
    return this.settings.data.notifications && !this.settings.data.dnd;
  }

  /** A system notification, if the user asked for them and wants this one. */
  private notify(conn: ServerConn, m: Heard, ping: boolean): void {
    const level = conn.notifyLevel(m.channel);
    if (conn.channel(m.channel)?.kind === 'dm') this.attend('dm', level === 'none');
    if (level === 'none' || (level === 'mentions' && !ping)) return;
    if (!this.notifying || this.focused) return;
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
      : m.seal === 'shut'
        ? t('chat.sealed.shut')
        : (m.content ? plainText(m.content, (id) => conn.memberName(id)) : filesLabel(m.meta, (n) => tn('files.count', n))).slice(0, 200);
    if (desktop) return desktop.notify({ title, body, tag: m.id, server: conn.base, channel: m.channel });
    // The same tag in every tab of this browser: one notification, not several.
    this.popup(conn, m.channel, title, { body, tag: m.id }, () => {
      this.selectServer(conn.base);
      this.selectChannel(conn, m.channel);
    });
  }

  /** A message that mentions us, or a direct message, goes on the list behind the bell. */
  private listUnseen(conn: ServerConn, m: Heard, ping: boolean): void {
    if (!ping || conn.notifyLevel(m.channel) === 'none') return;
    this.inbox.add({
      kind: conn.channel(m.channel)?.kind === 'dm' ? 'dm' : 'mention',
      base: conn.base,
      channel: m.channel,
      msg: m.id,
      from: m.author,
      emoji: '',
      text: conn.wordsOf(m.content, m.meta, m.seal),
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
    if (seen || this.settings.data.notifyReactions !== true || !this.notifying || this.focused) return;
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
    this.popup(conn, r.channel, title, { body, tag }, () => {
      this.selectServer(conn.base);
      this.selectChannel(conn, r.channel);
      conn.jump(r.channel, r.id);
    });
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
    this.attend('poke');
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
    if (!this.notifying || this.focused) return;
    const desktop = window.schatterDesktop;
    if (!desktop && (typeof Notification === 'undefined' || Notification.permission !== 'granted')) return;
    const title = t('people.poke.title', { name: conn.memberName(poke.from), server: conn.name });
    const body = poke.text || t('people.poke.noText');
    if (desktop) return desktop.notify({ title, body, tag: poke.id, server: conn.base, channel: conn.activeChannel ?? '' });
    this.popup(conn, '', title, { body, tag: poke.id }, () => {
      this.selectServer(conn.base);
    });
  }

  /**
   * Never with what it says: a notification outlives the message in the system's list of them,
   * which is what an ephemeral message must not do.
   */
  private notifyEphemeral(conn: ServerConn, e: Ephemeral): void {
    const level = conn.notifyLevel(e.channel);
    const dm = conn.channel(e.channel)?.kind === 'dm';
    if (dm) this.attend('dm', level === 'none');
    if (level === 'none' || (level === 'mentions' && !dm)) return;
    if (!this.notifying || this.focused) return;
    const desktop = window.schatterDesktop;
    if (!desktop && (typeof Notification === 'undefined' || Notification.permission !== 'granted')) return;
    const ch = conn.channel(e.channel);
    const where = dm
      ? t('core.notify.inDm', { server: conn.name })
      : t('core.notify.inChannel', { channel: ch?.name ?? '…', server: conn.name });
    const title = t('core.notify.title', { author: conn.memberName(e.author), where });
    const body = t('core.notify.ephemeral');
    if (desktop) return desktop.notify({ title, body, tag: e.id, server: conn.base, channel: e.channel });
    this.popup(conn, e.channel, title, { body, tag: e.id }, () => {
      this.selectServer(conn.base);
      this.selectChannel(conn, e.channel);
    });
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

  /** A server from the rail: its channels, and a channel of its own rather than a conversation. */
  openServer(base: string): void {
    this.dmView = false;
    this.selectServer(base);
    const conn = this.active;
    if (conn && conn.channel(conn.activeChannel)?.kind === 'dm') {
      const last = conn.channel(conn.lastText);
      const back = last && last.kind !== 'dm' && conn.hasChat(last) ? last.id : conn.textChannels[0]?.id;
      if (back) conn.select(back);
      else conn.activeChannel = null;
    }
  }

  /** The conversation last open in the direct messages, to come back to. */
  private lastDm: { base: string; id: string } | null = null;

  /**
   * Every server's direct messages, with the conversation last open there if nothing new came
   * into it since. None is opened for you otherwise: that would mark it read before you chose to look.
   */
  openDms(): void {
    const open = this.active;
    const now = open && open.channel(open.activeChannel)?.kind === 'dm' ? open : null;
    if (!now && this.lastDm) {
      const { base, id } = this.lastDm;
      const conn = this.servers.find((s) => s.base === base);
      const dm = conn?.channel(id);
      // Not if something new is in it: that would be read before you chose to look.
      if (conn && dm?.kind === 'dm' && !conn.isUnread(dm)) {
        this.selectServer(base);
        conn.select(id);
      }
    }
    this.dmView = true;
  }

  /** The direct messages follow the conversation in view (App.svelte). */
  noteDm(conn: ServerConn, id: string): void {
    this.lastDm = { base: conn.base, id };
  }

  /** Mentions waiting in direct messages, on every server. */
  get dmMentions(): number {
    return this.servers.reduce(
      (sum, s) => sum + [...s.dmChannels, ...s.archivedDms].reduce((n, c) => n + (s.mentions[c.id] ?? 0), 0),
      0,
    );
  }

  get dmUnread(): boolean {
    return this.servers.some((s) => s.dmChannels.some((c) => s.isUnread(c)));
  }

  /** On a narrow screen the member list is a drawer; on a wide one it folds away, and stays so (the settings keep it). */
  toggleMembers(): void {
    // Beside a game, or with no room, the members lie over the channel.
    if (this.game !== null || window.matchMedia('(max-width: 1040px)').matches) {
      this.drawer = this.drawer === 'members' ? 'none' : 'members';
    } else {
      this.settings.data.membersFolded = !this.settings.data.membersFolded;
      this.settings.save();
    }
  }

  /** News of new cases that was looked at or put away, by server: the `serial` of its `caseGain`. */
  caseNewsSeen = $state<Record<string, number>>({});

  /** New cases on `conn` have been seen: the notice of them goes. */
  sawCaseNews(conn: ServerConn): void {
    const serial = conn.caseGain?.serial ?? 0;
    if (this.caseNewsSeen[conn.base] !== serial) this.caseNewsSeen[conn.base] = serial;
  }

  /** Opens what we have of cases on `conn`. */
  openCollection(conn: ServerConn): void {
    this.sawCaseNews(conn);
    this.dialog = { kind: 'collection', conn };
  }

  closeDialog(): void {
    this.dialog = null;
    this.markActiveRead();
  }

  /** Add a server by URL, host or invite link. Returns an error message or null. */
  addServer(input: string): string | null {
    const parsed = parseServerAddress(input);
    if (!parsed) return t('core.add.notAddress');
    const refused = refusedHere(parsed.base);
    if (refused) return t(refused === 'app' ? 'core.add.httpsOnlyApp' : 'core.add.httpsOnly');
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

  /** Ask before taking a server off the list. Offered whatever state its connection is in. */
  askRemove(conn: ServerConn): void {
    this.dialog = {
      kind: 'confirm',
      title: t('sidebar.confirm.removeTitle', { name: conn.name }),
      body: t('sidebar.confirm.removeBody'),
      action: t('common.remove'),
      danger: true,
      run: () => this.removeServer(conn.base),
    };
  }

  /** Off the list, and its connection ends at once: no attempt to reach it is left waiting. */
  removeServer(base: string): void {
    const conn = this.servers.find((s) => s.base === base);
    if (!conn) return;
    this.voice.onConnRemoved(conn);
    if (this.atTable?.conn === conn) this.tableGone(t('games.ended.removed'));
    conn.dispose();
    this.inbox.forgetServer(base);
    this.staged.forget(base);
    // fix-10 (R16-13): what this browser kept for it goes too; by its id only if no other entry is the same server.
    conn.forgetStorage(this.servers.some((s) => s !== conn && !!s.info && s.info.id === conn.info?.id));
    if (Object.hasOwn(this.settings.data.desktopNoticed, base)) {
      delete this.settings.data.desktopNoticed[base];
      this.settings.save();
    }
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

  /** Whether we are a guest on every server we are connected to: none of them takes a picture of us. */
  get guestEverywhere(): boolean {
    const connected = this.servers.filter((s) => s.connected);
    return connected.length > 0 && connected.every((s) => s.isGuest);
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

  /**
   * The picture behind the top of our card as a `data:` URL, as it was last chosen in this
   * browser; kept and dropped as `avatar` is.
   */
  card = $state<string | null>(loadJson<string | null>(CARD_KEY, null));
  /**
   * Whether a picture was chosen or taken away in this browser. Only then is a server made to
   * agree: a browser that never decided leaves what a server holds alone.
   */
  private cardDecided = hasStored(CARD_KEY);

  /**
   * A server that has just said who we are is brought to what was decided here: the picture
   * chosen, or none. That is how a change reaches a server that was away when it was made.
   */
  private async syncCard(conn: ServerConn): Promise<void> {
    if (!this.cardDecided || !conn.has('card')) return;
    let ours: string | undefined;
    try {
      if (this.card) ours = await sha256Hex(Uint8Array.from(atob(this.card.split(',')[1] ?? ''), (c) => c.charCodeAt(0)));
    } catch {
      return;
    }
    if (conn.connected && conn.me?.card !== ours) conn.setCard(this.card);
  }

  /** The servers that take a picture behind a card and are connected. */
  private get cardServers(): ServerConn[] {
    return this.servers.filter((s) => s.connected && s.has('card'));
  }

  /** Whether a picture behind our card can be chosen: a connected server knows such a thing. */
  get cardOffered(): boolean {
    return this.cardServers.some((s) => !s.isGuest);
  }

  /** The picture behind our card as we are shown it: what the server looked at holds, else the copy kept here. */
  get cardPicture(): string | undefined {
    const conn = this.active;
    const held = conn?.me?.id === this.identity.pub ? conn.cardOf(conn.me.id) : undefined;
    return held ?? this.card ?? undefined;
  }

  /** Set or remove the picture behind our card here and on every connected server that takes one. Throws with the reason. */
  async setCard(file: File | null): Promise<void> {
    // Prepared for the strictest of the servers, so that all of them take it.
    const limits = this.cardServers.map((s) => s.cardLimits);
    const picture = file
      ? await prepareCard(
          file,
          Math.min(256 * 1024, ...limits.map((l) => l[0])),
          Math.min(1536, ...limits.map((l) => l[1])),
          Math.min(512, ...limits.map((l) => l[2])),
        )
      : null;
    this.card = picture;
    this.cardDecided = saveJson(CARD_KEY, picture);
    for (const s of this.cardServers) s.setCard(picture);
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
    if (!saveIdentity(this.identity)) this.notStored(t('core.identity.nameUnkept'));
    if (!this.started) {
      this.start();
    } else {
      for (const s of this.servers) s.setName(name);
    }
    return true;
  }

  /** Tells something about who one is, over whatever is open, which comes back after it. */
  private tell(title: string, body: string): void {
    const back = this.dialog;
    this.dialog = { kind: 'confirm', title, body, action: t('common.close'), told: true, run: () => (this.dialog = back) };
  }

  private toldSession = false;
  /** Says that what was just done holds for this session only: `full`, or once that nothing is ever stored here. */
  private notStored(full: string): void {
    if (canStore()) this.tell(t('core.identity.unkeptTitle'), full);
    else if (!this.toldSession) {
      this.toldSession = true;
      this.tell(t('core.identity.unkeptTitle'), t('core.identity.session'));
    }
  }

  // ------------------------------------------------------------------ games

  private traceGame(line: string): void {
    this.gameTrace.push(line);
    if (this.gameTrace.length > 500) this.gameTrace.splice(0, 100);
  }

  /** Learns which games this client has, for invitations; true once it may play. */
  async loadGames(): Promise<boolean> {
    try {
      const hashes: Hashes = {};
      for (const game of GAMES) hashes[game.id] = (await loadModule(game.id)).hash;
      this.gameHashes = hashes;
      return true;
    } catch (e) {
      if (this.active) this.active.notice = (e as Error).message;
      return false;
    }
  }

  /** How many play `game` when it is started from here: what was set, held to what the game takes. */
  seatsFor(game: GameInfo): number {
    const n = this.gameSeats[game.id] ?? game.seats.min;
    return Math.min(game.seats.max, Math.max(game.seats.min, Math.trunc(n) || game.seats.min));
  }

  /** A game for `players` at this window, in place of any game there was. */
  async playHere(info: GameInfo, players = this.seatsFor(info)): Promise<void> {
    this.closeGame();
    let module;
    try {
      module = await loadModule(info.id);
    } catch (e) {
      if (this.active) this.active.notice = (e as Error).message;
      return;
    }
    const n = Math.min(info.seats.max, Math.max(info.seats.min, players));
    const seats = Array.from({ length: n }, (_, k) => createIdentity(`Player ${k + 1}`));
    const game: GameSession = new GameSession({
      where: { k: 'hot-seat', game: info.id, players: n },
      wasm: module.bytes,
      server: 'hot-seat',
      table: newTableId(),
      module: module.hash,
      seats: seats.map((s) => s.pub),
      locals: seats.map((_, k) => k),
      identities: seats,
      // Every client of this table is in this window: what one sends, all get.
      send: (self, seat, sealed) => {
        self.arrived(seats[seat].pub, sealed);
        return true;
      },
      trace: (line) => this.traceGame(line),
      sink: this.settings.data.outputDevice,
    });
    game.sound = this.gameSound;
    this.game = game;
    this.traceGame(`game started ${info.id} hot-seat`);
  }

  /** Makes a table in `channel`, sits down and invites the channel: the one who invites has the first seat. */
  async invite(conn: ServerConn, channel: string, info: GameInfo, players = this.seatsFor(info)): Promise<void> {
    if (!conn.has('table')) {
      conn.notice = t('games.off');
      return;
    }
    const hash = (await this.loadGames()) ? this.gameHashes?.[info.id] : undefined;
    if (!hash) return;
    this.closeGame();
    const id = newTableId();
    if (!conn.tableJoin(id, channel)) {
      conn.notice = t('core.conn.notConnected');
      return;
    }
    const invitation = invitationTo(info, players, id, channel, hash);
    this.atTable = { conn, id, channel, users: [], game: info, seats: invitation.seats };
    try {
      conn.sendMessage(
        channel,
        t('games.invitationText', { name: this.identity.name, game: info.name, seats: invitation.seats }),
        { game: invitation },
      );
    } catch (e) {
      conn.notice = (e as Error).message;
    }
    this.traceGame(`table invite ${id}`);
  }

  /** Sits down at the table of an invitation to `game`, which this client has. */
  joinTable(conn: ServerConn, invitation: Invitation, game: GameInfo): void {
    const { table, channel } = invitation;
    const at = this.atTable;
    if (at?.conn === conn && at.id === table) return;
    this.closeGame();
    if (!conn.tableJoin(table, channel)) {
      conn.notice = conn.has('table') ? t('core.conn.notConnected') : t('games.off');
      return;
    }
    this.atTable = { conn, id: table, channel, users: [], game, seats: invitation.seats };
    this.traceGame(`game joining ${table}`);
  }

  /** The game of the table this client waits at, and how many are there of how many it takes. */
  get waitingFor(): { game: GameInfo; here: number; seats: number } | null {
    const at = this.atTable;
    return at && this.game === null ? { game: at.game, here: at.users.length, seats: at.seats } : null;
  }

  /** Whether this client sits at a table whose game has not started: it waits for someone to join. */
  get waitingAtTable(): boolean {
    return this.atTable !== null && this.game === null;
  }

  /** Whether this client sits at `table` of `conn`, and its game is not over. */
  atTableOf(conn: ServerConn, table: string): boolean {
    return this.atTable?.conn === conn && this.atTable.id === table && !this.game?.over;
  }

  private tableSeen(conn: ServerConn, id: string, users: string[]): void {
    const at = this.atTable;
    if (!at || at.conn !== conn || at.id !== id) return;
    if (users.length === 0) {
      this.tableGone(t('games.ended.closed'));
      return;
    }
    at.users = users;
    void this.startTableGame();
  }

  /**
   * Starts the game once as many sit at the table as its invitation said
   * play: the first the server named, in the order they sat down, are the
   * seats; anyone after them watches.
   */
  private async startTableGame(): Promise<void> {
    const at = this.atTable;
    if (!at || this.gameStarting || at.users.length < at.seats) return;
    if (this.game?.where.k === 'table' && this.game.where.table === at.id) return;
    const serverId = at.conn.info?.id;
    if (!serverId) return;
    this.gameStarting = true;
    try {
      const pool = await loadModule(at.game.id);
      if (this.atTable !== at) return;
      const players = at.users.slice(0, at.seats);
      const mine = players.indexOf(this.identity.pub);
      const seat = mine >= 0 ? mine : null;
      const identities: Identity[] = [];
      if (seat !== null) identities[seat] = this.identity;
      const conn = at.conn;
      const game: GameSession = new GameSession({
        where: { k: 'table', game: at.game.id, base: conn.base, table: at.id, seat, seats: players },
        wasm: pool.bytes,
        server: serverId,
        table: at.id,
        module: pool.hash,
        seats: players,
        locals: seat === null ? [] : [seat],
        identities,
        send: (_self, _seat, sealed) => conn.tableSend(at.id, sealed),
        trace: (line) => this.traceGame(line),
        sink: this.settings.data.outputDevice,
      });
      game.sound = this.gameSound;
      this.game?.close();
      this.game = game;
      this.traceGame(`game started ${at.game.id} table seat=${seat ?? -1}`);
    } catch (e) {
      at.conn.notice = (e as Error).message;
    } finally {
      this.gameStarting = false;
    }
  }

  /** The table is over for this client, from outside: the game says why, and stays drawn. */
  private tableGone(why: string): void {
    const at = this.atTable;
    if (!at) return;
    this.atTable = null;
    if (this.game?.where.k === 'table' && this.game.where.table === at.id) this.game.end(why);
  }

  /** Ends the game on screen; one at a table is left. */
  closeGame(): void {
    const at = this.atTable;
    if (at) {
      at.conn.tableLeave(at.id);
      this.atTable = null;
    }
    if (this.game) {
      this.game.close();
      this.game = null;
      if (this.drawer === 'members') this.drawer = 'none';
      this.traceGame('game closed');
    }
  }

  toggleGameSound(): void {
    this.gameSound = !this.gameSound;
    if (this.game) this.game.sound = this.gameSound;
    this.traceGame(`game sounds ${this.gameSound ? 'on' : 'off'}`);
  }

  /**
   * An identity file met where it was not asked for (dropped on the window, attached to a message,
   * put in a channel's files): it is never sent; it is offered to be taken instead, after asking,
   * with the chance to save the one in use first.
   */
  offerIdentity(text: string): void {
    try {
      const found = readIdentity(text);
      if ('locked' in found) this.dialog = { kind: 'identity-unlock', locked: found.locked, done: (id) => this.askIdentity(id) };
      else this.askIdentity(found);
    } catch (e) {
      this.say((e as Error).message);
    }
  }

  /** Asks whether `next` is to take the place of the identity in use. */
  private askIdentity(next: Identity): void {
    if (next.pub === this.identity.pub) {
      this.say(t('settings.identity.already'));
      return;
    }
    const current = this.identity;
    const ask: Dialog = {
      kind: 'confirm',
      title: t('settings.identity.replaceTitle'),
      body: t('settings.identity.replaceBody', {
        name: next.name || t('settings.identity.unnamed'),
        key: fingerprint(next.pub),
        current: current.name || t('settings.identity.unnamed'),
      }),
      action: t('settings.identity.replace'),
      danger: true,
      other: { label: t('settings.identity.exportFirst'), run: () => (this.dialog = { kind: 'identity-export', back: ask }) },
      run: () => {
        if (!this.takeIdentity(next)) this.say(t('core.keyring.notKept'));
      },
    };
    this.dialog = ask;
  }

  /**
   * Of `files`, those that are not identities. Each identity among them is held back: the person
   * is told it is never sent, and it is offered to be taken.
   */
  async withoutIdentities<T extends Blob>(files: T[]): Promise<T[]> {
    const kept: T[] = [];
    let held: T | null = null;
    for (const f of files) {
      if (await holdsIdentity(f)) held ??= f;
      else kept.push(f);
    }
    if (held) {
      this.say(t('settings.identity.neverSent'));
      const text = await held.text().catch(() => '');
      if (text) this.offerIdentity(text);
    }
    return kept;
  }

  /** A word for the person where they are: the server in view says it, or else nothing can. */
  private say(text: string): void {
    if (this.active) this.active.notice = text;
  }

  /**
   * The newest invitation in `channel` this client can join: signed by its author, someone
   * else's, for a game it has, at a table it is not at.
   */
  joinableIn(conn: ServerConn, channel: string): { invitation: Invitation; game: GameInfo } | null {
    const hashes = this.gameHashes;
    if (!conn.has('table') || conn.isGuest || !hashes) return null;
    const items = conn.logs[channel]?.items ?? [];
    for (let i = items.length - 1; i >= 0; i--) {
      const m = items[i];
      if (m.verified !== true || m.pending) continue;
      const invitation = invitationIn(m.meta, m.channel);
      if (!invitation || m.author === conn.me?.id || this.atTableOf(conn, invitation.table)) continue;
      const game = playable(invitation, hashes);
      if (game) return { invitation, game };
    }
    return null;
  }

  // ------------------------------------------------------------------ keys

  /** The timer button of the chat in view, for its key (Chat.svelte). */
  ephKey: (() => void) | null = null;

  /**
   * A key went down in the window: one of its keys (lib/keys.ts) does what it does in the
   * native client. In a text field too, as there. The settings take the key they wait for
   * before this hears of it (SettingsDialog stops it on its way).
   */
  windowKey(e: KeyboardEvent): void {
    if (e.defaultPrevented || e.isComposing || !this.identity.name) return;
    const action = keyAction(e, !!window.schatterDesktop);
    if (!action) return;
    // Held or not, the key is the page's: a bookmark or a download does not open beside it.
    e.preventDefault();
    if (e.repeat && !REPEATS.has(action)) return;
    void this.runKey(action);
  }

  /** What a key does: what native's does, with what the buttons here do. */
  async runKey(action: KeyAction): Promise<void> {
    const v = this.voice;
    const conn = this.active?.status === 'ready' ? this.active : null;
    const view = this.inView;
    const picked = GAMES.find((g) => g.id === this.gamePick) ?? GAMES[0];
    switch (action) {
      case 'voice': {
        // The first voice channel of the server in view: to it, or out of voice from it.
        const target = conn?.voiceChannels[0];
        if (v.active && conn && target && !v.isIn(conn, target.id)) void v.join(conn, target.id);
        else if (v.active) v.leave();
        else if (conn && target) void v.join(conn, target.id);
        return;
      }
      case 'nextVoice': {
        if (!conn) return;
        const list = conn.voiceChannels;
        const here = v.active && v.conn === conn ? v.channelId : null;
        const at = list.findIndex((c) => c.id === here);
        const next = list[at < 0 ? 0 : (at + 1) % list.length];
        if (next && next.id !== here) void v.join(conn, next.id);
        return;
      }
      case 'mute':
        return v.setMuted(!v.muted);
      case 'deafen':
        return v.setDeafened(!v.deafened);
      case 'gate': {
        // Push to talk is a way of its own: the key leaves it be.
        const s = this.settings.data;
        if (s.mode === 'ptt') return;
        s.mode = s.mode === 'vad' ? 'open' : 'vad';
        this.settings.save();
        v.applyGate();
        return;
      }
      case 'eph':
        return this.ephKey?.();
      case 'share':
        // What is shared is what was chosen last (Settings → Screen sharing); a key press may
        // open the picker, as a click does.
        if (v.sharing) v.stopShare();
        else void v.startShare();
        return;
      case 'watch': {
        // The next screen shared that is not watched yet; when every one is, none.
        const on = v.conn;
        if (!on || !v.channelId || v.status !== 'connected') return;
        const next = on.occupants(v.channelId).find((o) => o.screen && o.user !== on.me?.id && !v.watching[o.user]);
        if (next) {
          v.watch(next.user, true);
          this.drawer = 'none';
        } else for (const user of Object.keys(v.watching)) v.watch(user, false);
        return;
      }
      case 'nextChannel': {
        if (!conn) return;
        const list = conn.textChannels;
        const at = list.findIndex((c) => c.id === conn.activeChannel);
        const next = list[(at + 1) % list.length];
        if (!next) return;
        this.dmView = false;
        this.selectChannel(conn, next.id);
        return;
      }
      case 'nextServer': {
        const at = this.servers.findIndex((s) => s.base === this.activeBase);
        const next = this.servers[(at + 1) % this.servers.length];
        if (next) this.openServer(next.base);
        return;
      }
      case 'settings':
        if (this.dialog?.kind !== 'settings') this.dialog = { kind: 'settings' };
        return;
      case 'game':
        // A game is drawn with the chat: without one in view none starts.
        if (this.game) this.closeGame();
        else if (view) await this.playHere(picked);
        return;
      case 'invite':
        if (this.game || this.waitingAtTable) this.closeGame();
        else if (view && view.channel.kind !== 'voice') await this.invite(view.conn, view.channel.id, picked);
        return;
      case 'joinGame': {
        if (!view || view.channel.kind === 'voice') return;
        if (this.gameHashes === null && !(await this.loadGames())) return;
        const found = this.joinableIn(view.conn, view.channel.id);
        if (found) this.joinTable(view.conn, found.invitation, found.game);
        else view.conn.notice = t('games.noGame');
        return;
      }
      case 'gameSound':
        return this.toggleGameSound();
    }
  }

  /** Replace the identity with an imported one and reconnect everywhere. False, and nothing changed, where it could not be stored. */
  takeIdentity(found: Identity): boolean {
    const next = { ...found, name: found.name || this.identity.name };
    const other = next.pub !== this.identity.pub;
    // The one that goes is kept beside it, as the native client keeps `identity.previous-<key>.json`:
    // an import does not lose a key that was never exported. Where there is no room for either, it
    // stays who it was. Where nothing can be stored at all there is nothing to lose: it is who one is
    // for this session, as whoever was here before was.
    const kept = (!other || !this.identity.name || keyring.keepPrevious(this.identity)) && saveIdentity(next);
    if (!kept && canStore()) return false;
    this.voice.leave();
    if (other) {
      // This browser was notified for the identity that goes.
      this.settings.data.push = false;
      this.settings.save();
      // The picture kept here was chosen for the identity that goes; it is not the new one's to wear.
      this.avatar = null;
      saveJson(AVATAR_KEY, null);
      // Nothing is decided for the new one: what its servers hold stays.
      this.card = null;
      this.cardDecided = false;
      try {
        localStorage.removeItem(CARD_KEY);
      } catch {
        /* storage blocked: nothing was kept anyway */
      }
    }
    this.identity = next;
    this.inbox.setUser(next.pub);
    if (this.started) {
      for (const s of this.servers) s.reconnect();
    } else if (next.name) {
      this.start();
    }
    if (!kept) this.tell(t('core.identity.unkeptTitle'), t('core.identity.session'));
    return true;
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

/** Where the desktop app's version of the last run is kept, to say once that it changed. */
const SEEN_VERSION_KEY = 'schatter.version';

function updatedTo(): string | null {
  const now = typeof window !== 'undefined' ? (window.schatterDesktop?.version ?? '') : '';
  if (!now) return null;
  const before = loadJson<string>(SEEN_VERSION_KEY, '');
  if (before === now) return null;
  saveJson(SEEN_VERSION_KEY, now);
  // The first run has nothing it changed from.
  return before ? now : null;
}
