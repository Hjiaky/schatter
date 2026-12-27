import type { CameraSlots, ClientMsg, VoiceState } from './protocol';
import type { ServerConn } from './server.svelte';
import type { CameraProfile, Settings } from './settings.svelte';
import { accepted, narrowed, pickCodec, preferCodec, preferPayloads, setEncodings, sizesOf, type VideoName, videoOrder } from './codecs';
import { t } from './i18n.svelte';
import { encodingOf, type Layer, layersOf, sentLayers } from './layers';
import type { Sizes } from './sizes.svelte';
import { readStill, takeStill } from './still';
import { Uplink } from './uplink';

/** How often everyone in the call is shown a new still of a camera that is on. */
const STILL_EVERY_MS = 30_000;
/** The first one waits for the camera to have got used to the light. */
const FIRST_STILL_MS = 1200;

/**
 * For how long a camera sent in several sizes holds its size as it begins. A browser starts on a
 * guess of what the line carries, makes the picture smaller for it, and with several sizes at hand
 * is slow to undo that. (Chromium 159: 268 of 720 lines, still so after half a minute; held for this
 * long it stays at 720.)
 */
const SETTLE_MS = 6000;

/** What the camera needs of the call it is in (`Voice`). */
export interface CameraCall {
  readonly conn: ServerConn | null;
  readonly channelId: string | null;
  /** There is a connection, and whether media flows over it. */
  readonly joined: boolean;
  readonly connected: boolean;
  /** The channel lets us show something, and what we send is passed on. */
  readonly mayShare: boolean;
  readonly settings: Settings;
  /** In which size the cameras of the others are sent to us. */
  readonly sizes: Sizes;
  /** A passing remark in the voice panel. */
  notice: string | null;
  /** Whether one more screen or camera can be watched; says so where not. */
  mayWatch(): boolean;
}

/** Whether a stream shows someone's face, and is to be mirrored for themselves. */
export function facesUs(stream: MediaStream | null): boolean {
  return stream?.getVideoTracks()[0]?.getSettings().facingMode !== 'environment';
}

/**
 * The cameras of the call: ours, which is looked at before it is sent, and those of the others,
 * which are stills until one is asked for live.
 */
export class Camera {
  /** What we send. It is only ever set by a press of ours (`go`). */
  capture = $state.raw<MediaStream | null>(null);
  /** What the camera shows us before anything is sent, or in the settings. */
  preview = $state.raw<MediaStream | null>(null);
  /** The question whether to send it is open. */
  asking = $state(false);
  /** Why there is no picture to look at. */
  error = $state<string | null>(null);
  /** The system has a second camera to turn to. */
  two = $state(false);
  /** user id -> we asked to see that camera live. */
  watching = $state<Record<string, boolean>>({});
  /** user id -> its stream, while we watch it and once it is there. */
  streams = $state.raw<Record<string, MediaStream>>({});
  /** user id -> its latest still, as an address only this page can read. */
  stills = $state.raw<Record<string, string>>({});

  private call: CameraCall;
  private sender: RTCRtpTransceiver | null = null;
  private codec: VideoName = 'VP8';
  private accepts: Set<string> | null = null;
  /** The sizes it is sent in (feature `simulcast`), none for as it is; and those anyone looks at. */
  private layers: Layer[] = [];
  private wanted: Layer[] = ['h'];
  /** The server has announced our camera (so a later state without it means it ended). */
  private confirmed = false;
  /** Every camera the connection has delivered, watched or not. */
  private known = new Map<string, MediaStream>();
  /** A capture kept through an automatic rejoin. */
  parked = $state.raw<MediaStream | null>(null);
  /** The picture that was looked at, on its way to be sent (`go`). */
  private going: MediaStream | null = null;
  /**
   * What `refresh` let go of to open another camera in its place. Where that is what waits for its
   * call, it is opened anew once the call is back (`resume`). It never runs again, so that what is
   * kept here of long ago means nothing.
   */
  private exchanged: MediaStream | null = null;
  /** The question or the settings show our camera, or why they cannot. */
  private looking = false;
  /** Another camera or size was chosen while the one to send was still being fetched. */
  private chosen = false;
  /** The camera being opened now: a phone opens one at a time, and so do most systems. */
  private opening: Promise<unknown> = Promise.resolve();
  /** The sender whose large picture is new, and until when it holds its size; whether one is sent. */
  private settling: { sender: RTCRtpSender; until: number; large: boolean } | null = null;
  /** Whether our line carries small sizes beside the large one. */
  private uplink = new Uplink('camera', () => ((this.settling = null), void this.encode()));
  private encoding: Promise<void> = Promise.resolve();
  private timers: ReturnType<typeof setTimeout>[] = [];
  /** Counts the times the camera was fetched or let go of: of several under way, the last is taken. */
  private turn = 0;

  constructor(call: CameraCall) {
    this.call = call;
  }

  /**
   * Our camera is on: others see it, or will again as soon as the call that is being made anew is
   * back. It runs in both, so it is said to be on in both, and can be turned off.
   */
  get on(): boolean {
    return !!this.own;
  }

  /** What our camera shows, whether it reaches anyone just now or not. */
  get own(): MediaStream | null {
    return this.capture ?? this.parked;
  }

  get profile(): CameraProfile {
    return this.call.settings.cameraProfile(this.call.conn?.info?.limits?.camera_kbit);
  }

  /** The server of this call has cameras, and this browser can open one. */
  get canShow(): boolean {
    return !!this.call.conn?.has('camera') && typeof navigator !== 'undefined' && !!navigator.mediaDevices?.getUserMedia;
  }

  /** Whose cameras are on in our call, ourselves first. */
  get users(): string[] {
    const { conn, channelId } = this.call;
    if (!conn || !channelId) return [];
    const me = conn.me?.id;
    const all = conn.occupants(channelId).filter((o) => o.camera && o.user !== me);
    const others = all.map((o) => o.user);
    return this.on && me ? [me, ...others] : others;
  }

  /** The button: off when it is on; else its picture first, or at once where that was switched off. */
  press(): void {
    if (this.on) return this.stop();
    if (!this.canShow || !this.call.connected || !this.call.mayShare) return;
    if (this.call.settings.data.cameraPreview) {
      this.asking = true;
      void this.look();
    } else void this.go();
  }

  /** Shows us our own camera; nothing is sent. */
  async look(): Promise<void> {
    this.error = null;
    this.looking = true;
    const turn = ++this.turn;
    this.hold({ preview: null });
    let stream: MediaStream | null = null;
    try {
      const got = (stream = await this.acquire(turn));
      if (turn !== this.turn) return;
      this.hold({ preview: got });
      // Unplugged while it was looked at: there is nothing to send.
      got.getVideoTracks()[0]?.addEventListener('ended', () => {
        if (this.preview !== got) return;
        this.hold({ preview: null });
        this.error = t('voice.camera.lost');
      });
    } catch (err) {
      if (turn === this.turn) this.error = describe(err);
    } finally {
      this.unlessHeld(stream);
    }
  }

  /** Lets go of the picture that was only looked at. */
  lookAway(): void {
    this.asking = false;
    this.looking = false;
    this.error = null;
    if (!this.preview) {
      // One that is still being fetched is not wanted any more.
      if (!this.on) this.turn++;
      return;
    }
    this.turn++;
    this.hold({ preview: null });
  }

  /**
   * The window is out of sight, in the tray say: nobody looks at a picture there that only its owner
   * sees, and the question under it goes with it. One that is on for others stays on.
   */
  outOfSight(): void {
    if (this.looking) this.lookAway();
  }

  /** Sends our camera: what was looked at, or a picture fetched now. Must run in a press. */
  async go(): Promise<void> {
    const { conn } = this.call;
    if (!conn || this.on || !this.canShow || !this.call.connected) return;
    // Not allowed any more since it was asked: nothing to say yes to.
    if (!this.call.mayShare) return this.lookAway();
    let stream = this.preview;
    this.hold({ preview: null, going: stream });
    this.asking = false;
    this.looking = false;
    this.chosen = false;
    this.call.notice = null;
    const turn = ++this.turn;
    try {
      stream ??= await this.acquire(turn);
      const p = this.profile;
      const codec = await pickCodec(Math.round((p.height * 16) / 9), p.height, p.maxBitrate, p.fps);
      // Left, or pressed again, while it was fetched.
      if (turn !== this.turn || conn !== this.call.conn || !this.call.connected) return;
      this.codec = codec;
      this.confirmed = false;
      if (!this.take(stream)) return;
      if (!conn.send(this.starts())) this.stop(false);
      else if (this.chosen) void this.refresh();
    } catch (err) {
      if (turn === this.turn) this.call.notice = describe(err);
    } finally {
      if (this.going === stream) this.hold({ going: null });
      this.unlessHeld(stream);
    }
  }

  stop(notify = true): void {
    if (!this.on) return;
    this.turn++;
    const sent = !!this.capture;
    this.hold({ capture: null, parked: null });
    if (!sent) return;
    this.confirmed = false;
    this.accepts = null;
    this.settling = null;
    this.uplink.stop();
    this.clearTimers();
    const tr = this.sender;
    this.sender = null;
    if (tr) {
      void tr.sender.replaceTrack(null).catch(() => {});
      try {
        // Back to what a transceiver created by a remote offer starts with.
        if (tr.currentDirection !== 'stopped') tr.direction = 'recvonly';
      } catch {
        /* already stopped */
      }
    }
    if (notify) this.call.conn?.send({ t: 'camera_stop' });
  }

  /** Another camera, size or rate was chosen: what is looked at and what is sent follow. */
  async refresh(): Promise<void> {
    if (!this.capture) {
      if (this.looking) await this.look();
      // One that is being fetched, or waits for its call, follows once it is sent.
      else this.chosen = true;
      return;
    }
    const turn = ++this.turn;
    this.chosen = false;
    // A phone opens one camera at a time: the one that runs goes first.
    this.exchanged = this.capture;
    this.drop(this.capture);
    let stream: MediaStream | null = null;
    try {
      stream = await this.acquire(turn);
      if (turn !== this.turn || !this.capture || !this.take(stream)) return;
      this.stillSoon();
      // Another resolution may be worth other sizes: those are in what the server offers, so it is
      // started again and goes into the slot that comes with that.
      if (this.layers.join() !== this.sizesOf(stream).join()) {
        this.call.conn?.send(this.starts());
        return;
      }
      await this.sender?.sender.replaceTrack(stream.getVideoTracks()[0]);
      await this.encode();
    } catch (err) {
      if (turn !== this.turn) return;
      this.stop();
      this.call.notice = describe(err);
    } finally {
      this.unlessHeld(stream);
    }
  }

  /** On a phone: the camera on the other side. */
  async flip(): Promise<void> {
    const s = this.call.settings;
    s.data.cameraFacing = s.data.cameraFacing === 'user' ? 'environment' : 'user';
    s.data.cameraDevice = '';
    s.save();
    await this.refresh();
  }

  /** Watches a camera live, or goes back to its still. Nothing is received unasked. */
  watch(user: string, on: boolean): void {
    const { conn, channelId } = this.call;
    if (!conn || !this.call.joined) return;
    if (on) {
      const st = conn.voice[user];
      if (this.watching[user] || user === conn.me?.id || !st?.camera || st.channel !== channelId) return;
      if (!this.call.mayWatch()) return;
      this.watching[user] = true;
      // Watched a moment ago: its track is still there.
      this.show(user);
    } else {
      if (!this.watching[user]) return;
      this.unwatch(user);
    }
    const layer = on ? this.call.sizes.first('camera', user) : undefined;
    conn.send(layer ? { t: 'watch', user, kind: 'camera', on, layer } : { t: 'watch', user, kind: 'camera', on });
  }

  /** The request that turns our camera on, or starts it again, in the sizes it is worth now. */
  private starts(): ClientMsg {
    this.layers = this.capture ? this.sizesOf(this.capture) : [];
    this.wanted = ['h'];
    return this.layers.length ? { t: 'camera_start', layers: this.layers } : { t: 'camera_start' };
  }

  private sizesOf(stream: MediaStream): Layer[] {
    return this.call.conn?.has('simulcast') ? layersOf('camera', this.side(stream)) : [];
  }

  /** How many lines our picture has, whichever way the camera is held. */
  private side(stream: MediaStream | null): number {
    const { width, height } = stream?.getVideoTracks()[0]?.getSettings() ?? {};
    return width && height ? Math.min(width, height) : this.profile.height;
  }

  /** Which sizes of our camera anyone looks at: the others are not made. */
  onWanted(layers: Layer[]): void {
    this.wanted = layers;
    void this.encode();
  }

  // What the call hears of the server and of its connection, passed on by `Voice`.

  /** Our slot in an offer, before it is applied: the codec we would send goes first. */
  prefer(sdp: string, slots: CameraSlots, ranked: boolean): string {
    return this.capture && ranked ? preferPayloads(sdp, slots.video, videoOrder(this.codec, this.accepts)) : sdp;
  }

  /** Puts our camera into the m-line the server reserved for it. */
  async attach(pc: RTCPeerConnection, slots: CameraSlots, sdp: string, ranked: boolean): Promise<void> {
    const track = this.capture?.getVideoTracks()[0];
    const tr = pc.getTransceivers().find((x) => x.mid === slots.video);
    if (!track || !tr) return;
    if (tr.sender.track !== track) await tr.sender.replaceTrack(track);
    if (tr.direction !== 'sendonly') tr.direction = 'sendonly';
    this.sender = tr;
    preferCodec(tr, sdp, slots.video, this.codec, this.accepts, ranked);
  }

  /** Bitrate and frame rate of what is sent, and which sizes. One at a time, as for a screen. */
  encode(): Promise<void> {
    this.encoding = this.encoding.then(() => this.setEncoding()).catch(() => {});
    return this.encoding;
  }

  private async setEncoding(): Promise<void> {
    const sender = this.sender?.sender;
    if (!sender?.track) return;
    const { maxBitrate, fps } = this.profile;
    const of = { side: this.side(this.capture), most: maxBitrate, fps, room: this.call.settings.cameraRoom(this.call.conn?.info?.limits?.camera_kbit) };
    const layers = sizesOf(sender, this.layers);
    const wanted = await this.uplink.carried(sender, { layers, wanted: this.wanted, of });
    if (sender !== this.sender?.sender) return;
    // The large one begins, or begins again after only smaller ones were looked at.
    const large = sentLayers(layers, this.wanted).includes('h');
    if (layers.length && large && (this.settling?.sender !== sender || !this.settling.large)) {
      this.settling = { sender, until: Date.now() + SETTLE_MS, large };
      setTimeout(() => this.settling?.sender === sender && void this.encode(), SETTLE_MS + 50);
    } else if (this.settling) this.settling.large = large;
    const settled = Date.now() >= (this.settling?.until ?? 0);
    try {
      await setEncodings(
        sender,
        (rid) => encodingOf('camera', rid, layers, wanted, of),
        (params) => {
          if (layers.length) params.degradationPreference = settled ? 'balanced' : 'maintain-resolution';
        },
      );
    } catch (err) {
      console.warn('[schatter] could not set camera encoding', err);
    }
  }

  /** Someone watching cannot show the codec of our camera: start again in one they can. */
  onCodecs(accepts: string[]): void {
    if (!this.capture) return;
    const now = narrowed(this.codec, this.accepts, accepted(accepts));
    if (!now) return;
    this.accepts = now;
    this.call.conn?.send(this.starts());
  }

  onRefused(message: string): void {
    // One the server never announced reaches nobody: it goes off.
    if (this.capture && !this.confirmed) this.stop(false);
    this.call.notice = message;
  }

  /** The state of someone in voice changed, on the server of this call. */
  onState(state: VoiceState): void {
    const there = state.channel === this.call.channelId && !!state.camera;
    if (state.user === this.call.conn?.me?.id) {
      if (there && this.capture) {
        if (!this.confirmed) this.stillSoon(FIRST_STILL_MS);
        this.confirmed = true;
      } else if (this.confirmed) this.stop(false);
      return;
    }
    if (there) return;
    this.unwatch(state.user);
    this.setStill(state.user, null);
  }

  /** A still of someone else's camera, if it is one and their camera is on in our call. */
  onStill(user: string, data: string): void {
    const { conn, channelId } = this.call;
    const st = conn?.voice[user];
    if (!channelId || !st?.camera || st.channel !== channelId || user === conn?.me?.id) return;
    const bytes = readStill(data);
    if (bytes) this.setStill(user, bytes);
  }

  /** A stream labelled as the camera of `user`, whom the call has looked at (`Voice.mayHold`). */
  onStream(user: string, stream: MediaStream): void {
    this.known.set(user, stream);
    if (this.watching[user]) this.show(user);
  }

  get held(): ReadonlyMap<string, unknown> {
    return this.known;
  }

  /**
   * The connection is over, and with it our camera. `keep`: the same call is made anew at once, and
   * the camera waits for that. Who says so is `Voice.release`, and nobody else.
   */
  release(keep: boolean): void {
    if (keep) {
      const running = this.confirmed ? this.capture : null;
      if (running) {
        this.hold({ parked: running, capture: null });
        this.chosen = false;
        this.sender = null;
        this.confirmed = false;
        this.accepts = null;
        this.uplink.stop();
        this.clearTimers();
      }
      // Whatever is being opened for the call that is over: what waits is opened anew for the next.
      this.turn++;
    } else this.stop(false);
    if (this.capture) this.stop(false);
    this.lookAway();
    this.watching = {};
    this.streams = {};
    this.known.clear();
    for (const user of Object.keys(this.stills)) this.setStill(user, null);
  }

  /** Back in the call after it was made anew: the camera that ran goes on. */
  resume(): void {
    const stream = this.parked;
    if (!stream) return;
    if (stream === this.exchanged) return void this.reopen();
    if (!this.take(stream)) return;
    if (!this.call.conn?.send(this.starts())) this.stop(false);
    else if (this.chosen) void this.refresh();
  }

  /** The camera that was being exchanged as the call broke: on again with the one chosen last. */
  private async reopen(): Promise<void> {
    const turn = ++this.turn;
    this.chosen = false;
    let stream: MediaStream | null = null;
    try {
      stream = await this.acquire(turn);
      // Turned off, or the call broke once more.
      if (turn !== this.turn || !this.take(stream)) return;
      if (!this.call.conn?.send(this.starts())) this.stop(false);
      else if (this.chosen) void this.refresh();
    } catch (err) {
      if (turn !== this.turn) return;
      this.stop();
      this.call.notice = describe(err);
    } finally {
      this.unlessHeld(stream);
    }
  }

  // ------------------------------------------------------------------------------------------

  /** Sends `stream` from here on, unless its camera is gone already: then ours is off, and says so. */
  private take(stream: MediaStream): boolean {
    if (stream.getVideoTracks()[0]?.readyState !== 'live') {
      this.stop();
      this.drop(stream);
      this.call.notice = t('voice.camera.lost');
      return false;
    }
    this.hold({ capture: this.heard(stream), parked: null });
    return true;
  }

  /**
   * The only place that says what is kept of the cameras that were opened: what was in one of these
   * places and is in none afterwards is stopped. So nothing is let out of sight that still runs.
   */
  private hold(next: { preview?: MediaStream | null; going?: MediaStream | null; capture?: MediaStream | null; parked?: MediaStream | null }): void {
    const before = [this.preview, this.going, this.capture, this.parked];
    if (next.preview !== undefined) this.preview = next.preview;
    if (next.going !== undefined) this.going = next.going;
    if (next.capture !== undefined) this.capture = next.capture;
    if (next.parked !== undefined) this.parked = next.parked;
    for (const stream of before) this.unlessHeld(stream);
  }

  /** Stops `stream` unless it is in one of the places of `hold`: also one just opened that nobody took. */
  private unlessHeld(stream: MediaStream | null): void {
    if (stream && ![this.preview, this.going, this.capture, this.parked].includes(stream)) this.drop(stream);
  }

  /** Unplugged, or taken away by the system: off for everyone, not a picture that stands. */
  private heard(stream: MediaStream): MediaStream {
    const track = stream.getVideoTracks()[0];
    if (track) {
      track.onended = () => {
        if (this.own !== stream) return;
        this.stop();
        this.call.notice = t('voice.camera.lost');
      };
    }
    return stream;
  }

  private drop(stream: MediaStream | null): void {
    stream?.getTracks().forEach((track) => track.stop());
  }

  /** Opens the camera, once the one before is open or was refused; for nobody if that is over by then. */
  private async acquire(turn: number): Promise<MediaStream> {
    const before = this.opening;
    const got = (async () => {
      await before;
      if (turn !== this.turn) throw new DOMException('no longer wanted', 'AbortError');
      const stream = await this.open();
      if (turn === this.turn) return stream;
      this.drop(stream);
      throw new DOMException('no longer wanted', 'AbortError');
    })();
    this.opening = got.catch(() => {});
    return got;
  }

  private async open(): Promise<MediaStream> {
    // The desktop app opens a camera only for a press, and only once for each.
    await window.schatterDesktop?.allowCamera?.();
    const s = this.call.settings.data;
    const { height, fps } = this.profile;
    const base: MediaTrackConstraints = {
      width: { ideal: Math.round((height * 16) / 9) },
      height: { ideal: height },
      frameRate: { ideal: fps, max: fps },
    };
    const open = (which: MediaTrackConstraints) => navigator.mediaDevices.getUserMedia({ audio: false, video: { ...base, ...which } });
    let stream: MediaStream;
    try {
      stream = await open(s.cameraDevice ? { deviceId: { exact: s.cameraDevice } } : { facingMode: { ideal: s.cameraFacing } });
    } catch (err) {
      const name = (err as { name?: string })?.name;
      if (!s.cameraDevice || (name !== 'OverconstrainedError' && name !== 'NotFoundError')) throw err;
      // The chosen camera is gone: the system's own.
      await window.schatterDesktop?.allowCamera?.();
      stream = await open({});
    }
    const devices = await navigator.mediaDevices.enumerateDevices().catch(() => []);
    this.two = devices.filter((d) => d.kind === 'videoinput').length > 1;
    return stream;
  }

  private show(user: string): void {
    const stream = this.known.get(user);
    if (!stream || !stream.getTracks().some((track) => track.readyState === 'live')) return;
    if (this.streams[user] !== stream) this.streams = { ...this.streams, [user]: stream };
  }

  /** Not watched any more, whoever said so. */
  unwatch(user: string): void {
    delete this.watching[user];
    this.call.sizes.forget('camera', user);
    if (user in this.streams) {
      const { [user]: _gone, ...rest } = this.streams;
      this.streams = rest;
    }
  }

  private setStill(user: string, bytes: Uint8Array<ArrayBuffer> | null): void {
    const { [user]: old, ...rest } = this.stills;
    if (old) URL.revokeObjectURL(old);
    if (!bytes && !old) return;
    this.stills = bytes ? { ...rest, [user]: URL.createObjectURL(new Blob([bytes], { type: 'image/jpeg' })) } : rest;
  }

  private clearTimers(): void {
    for (const timer of this.timers) clearTimeout(timer);
    this.timers = [];
  }

  /** A still for the others, soon, and from then on one every half minute. */
  private stillSoon(ms = 400): void {
    this.clearTimers();
    const next = (wait: number) => {
      this.timers = [
        setTimeout(async () => {
          next(STILL_EVERY_MS);
          const from = this.capture;
          const data = from && (await takeStill(from));
          if (data && this.capture === from && this.confirmed) this.call.conn?.send({ t: 'camera_snap', data });
        }, wait),
      ];
    };
    next(ms);
  }
}

function describe(err: unknown): string {
  switch ((err as { name?: string })?.name) {
    case 'NotAllowedError':
    case 'SecurityError':
      return t('voice.camera.denied');
    case 'NotFoundError':
    case 'OverconstrainedError':
      return t('voice.camera.none');
    case 'NotReadableError':
      return t('voice.camera.inUse');
    default:
      console.warn('[schatter] the camera could not start', err);
      return t('voice.camera.failed');
  }
}
