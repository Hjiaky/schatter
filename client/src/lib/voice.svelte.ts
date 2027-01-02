import { cleanScreenTitle, type CameraSlots, type ClientMsg, type ScreenSlots, type TalkKey, type VoiceState } from './protocol';
import type { ServerConn } from './server.svelte';
import { MAX_VOLUME, type ScreenHint, type ScreenProfile, type Settings } from './settings.svelte';
import { formatNumber, t, type Key } from './i18n.svelte';
import { FLOOR_FPS, FLOOR_SCALE, nextFloor, noFloor } from './floor';
import { encodingOf, type Layer, layersOf, type Picture, sentLayers } from './layers';
import { LIFE_EVERY_MS, Lifeline, OwnCalls } from './lifeline';
import { Sizes } from './sizes.svelte';
import { Camera } from './camera.svelte';
import { Uplink } from './uplink';
import { accepted, h264Rank, narrowed, pickCodec, preferCodec, preferPayloads, setEncodings, sizesOf, type VideoName, videoOrder } from './codecs';
import { cameBack, playOn, type Device } from './devices';
import { RATE, TONE_PEAK, toneSamples, type ToneKind } from './tones';
import { isWriting } from './keys';
import { randomHex } from './util';
// The voice detector for the gate (RNNoise as WebAssembly), built into the server like every other file of the client.
import rnnoiseUrl from '@jitsi/rnnoise-wasm/dist/rnnoise.wasm?url';

export type VoiceStatus = 'idle' | 'connecting' | 'connected' | 'reconnecting' | 'failed';

interface Meter {
  source: MediaStreamAudioSourceNode;
  analyser: AnalyserNode;
  lastLoud: number;
}

interface Remote {
  stream: MediaStream;
  el: HTMLAudioElement;
  meter: Meter | null;
  /** Set while this voice is turned up past 100 %: the element is silent and this plays instead. */
  boost: GainNode | null;
}

/** The sound of a watched screen while it is turned up past 100 %. */
interface ScreenBoost {
  stream: MediaStream;
  source: MediaStreamAudioSourceNode;
  gain: GainNode;
}

/**
 * The microphone on its way out: through the voice gate when the browser can
 * run one, straight from the device otherwise.
 */
interface Mic {
  /** What is sent. Muting and push-to-talk switch this track off. */
  out: MediaStreamTrack;
  outStream: MediaStream;
  /** The gate, or null where there is none (then `out` is the device's own track). */
  node: AudioWorkletNode | null;
  /** Where the gate's output and the soundboard meet before they are sent. */
  dest: MediaStreamAudioDestinationNode | null;
  source: MediaStreamAudioSourceNode | null;
}

const SPEAK_THRESHOLD = 0.012;
const SPEAK_HOLD_MS = 280;
/** A key to talk that the desktop app last said to be held this long ago is held no more. */
const ELSEWHERE_STALE_MS = 1000;
/** Why the server ended voice on purpose; anything else is a fault and is retried once. */
const CLOSED_ON_PURPOSE: Record<string, Key | null> = {
  left: null,
  moved: 'voice.closed.moved',
  channel_deleted: 'voice.closed.channelDeleted',
  kicked: 'voice.closed.kicked',
  banned: null,
  timed_out: 'voice.closed.timedOut',
  no_access: 'voice.closed.noAccess',
};
const NO_REJOIN = new Set(Object.keys(CLOSED_ON_PURPOSE));
/**
 * The faults the server names when it ends voice without meaning to. Voice joins again by itself
 * once; this is what the person is told when that did not help. A reason this version does not
 * know gets a sentence of its own (`voice.err.ended`), never the server's word for it.
 */
const CLOSED_BY_FAULT: Record<string, Key> = {
  connection_lost: 'voice.err.lost',
  negotiation_failed: 'voice.err.setup',
  protocol_error: 'voice.err.setup',
  renegotiate: 'voice.err.afresh',
  server_error: 'voice.err.server',
};
const SCREEN_AUDIO_BITRATE = 128_000;
/**
 * What a voice is sent at: the browser's own choice for one channel. It has to be said, because
 * with stereo allowed (below) the browser would take twice as much for the same voice.
 */
const VOICE_BITRATE = 32_000;
/**
 * How long a share for games holds its resolution before it may give it up for smoothness.
 * A share starts at whatever the connection carried before, which is a voice's worth; told
 * to stay smooth, the browser answers that with a picture a quarter the size and takes some
 * twenty seconds to grow it back, long after the bitrate is there. (Measured: 1280 × 720
 * asked for, 480 × 270 sent for 16 s at up to 10 Mbit/s.) Held to its size it stutters for a
 * moment instead, and by the end of this the connection has been measured.
 */
const SHARE_SETTLE_MS = 5000;
/**
 * How much decoded sound the soundboard keeps for the next press, counted as samples: nearly six
 * minutes of one channel, or three of two. Past that the sounds played longest ago are let go and
 * decoded again when they are asked for.
 */
const SOUND_CACHE_BYTES = 64 * 1024 * 1024;

/** Add `key=1` to every Opus payload type of `sdp` that does not say otherwise. */
function opusParams(sdp: string, keys: string[]): string {
  const pts = new Set([...sdp.matchAll(/^a=rtpmap:(\d+) opus\/48000/gim)].map((m) => m[1]));
  let out = sdp;
  for (const pt of pts) {
    const fmtp = new RegExp(`^a=fmtp:${pt} ([^\\r\\n]*)`, 'gm');
    if (fmtp.test(out)) {
      out = out.replace(new RegExp(`^a=fmtp:${pt} ([^\\r\\n]*)`, 'gm'), (_all, params: string) => {
        let p = params;
        for (const key of keys) if (!new RegExp(`(^|;)\\s*${key}=`).test(p)) p += `;${key}=1`;
        return `a=fmtp:${pt} ${p}`;
      });
    } else {
      out = out.replace(
        new RegExp(`^(a=rtpmap:${pt} opus\\/48000[^\\r\\n]*)`, 'gim'),
        `$1\r\na=fmtp:${pt} ${keys.map((key) => `${key}=1`).join(';')}`,
      );
    }
  }
  return out;
}

/**
 * Ask Opus for in-band FEC, DTX and stereo. The fmtp of the *remote* description is
 * what steers our encoder, so this is applied to every SDP the server sends
 * and (harmlessly) to the copies of our own SDP that we send to the server.
 *
 * Stereo is for the sound of a shared screen, which without it arrives as one
 * channel. It cannot be asked for on that line alone: bundled m-lines that
 * share a payload type must share its parameters. A microphone stays one
 * channel either way, and `VOICE_BITRATE` keeps it from costing more.
 */
export function tuneOpus(sdp: string): string {
  return opusParams(sdp, ['useinbandfec', 'usedtx', 'stereo']);
}

/**
 * Our own description, saying that we play Opus in stereo: a browser decodes
 * both channels only if its own side of the agreement says so.
 */
async function setLocal(pc: RTCPeerConnection, desc: RTCSessionDescriptionInit): Promise<void> {
  const sdp = opusParams(desc.sdp ?? '', ['stereo']);
  if (sdp !== desc.sdp) {
    try {
      await pc.setLocalDescription({ type: desc.type, sdp });
      return;
    } catch {
      /* a browser that takes its own description only as it wrote it */
    }
  }
  await pc.setLocalDescription(desc);
}

/** What a share actually sends right now, as the browser measures it. */
export interface ShareStats {
  width: number;
  height: number;
  fps: number;
  mbit: number;
  /** `VP8`, `H.264 High` and the like. */
  codec: string;
  /** Encoded by the graphics card; null where the browser does not say. */
  hardware: boolean | null;
  /** Only the small size is sent: nobody who watches has use for more. */
  small: boolean;
  /** What keeps the picture below what was asked for, if anything does. */
  limit: 'cpu' | 'bandwidth' | null;
}

const NUMBER = (n: number, digits = 1) => formatNumber(n, { maximumFractionDigits: digits });

/** `1080p · 60 fps · 7.8 Mbit/s` */
export function shareLine(s: ShareStats): string {
  return `${s.height}p · ${NUMBER(s.fps, 0)} fps · ${NUMBER(s.mbit)} Mbit/s`;
}

/** A sentence or two with everything `ShareStats` knows. */
export function shareDetail(s: ShareStats): string {
  const params = { width: s.width, height: s.height, fps: NUMBER(s.fps, 0), mbit: NUMBER(s.mbit), codec: s.codec };
  const base =
    s.hardware === null ? t('voice.share.detail', params) : s.hardware ? t('voice.share.detailGpu', params) : t('voice.share.detailCpu', params);
  const limit = s.small ? t('voice.share.small') : s.limit === 'cpu' ? t('voice.share.limitCpu') : s.limit === 'bandwidth' ? t('voice.share.limitBandwidth') : '';
  return limit ? `${base} ${limit}` : base;
}

const isCancel = (err: unknown) => {
  const name = (err as { name?: string })?.name;
  return name === 'NotAllowedError' || name === 'AbortError';
};

/** An error whose message is already a sentence for the person, in their language. */
class Said extends Error {}

function describeMediaError(err: unknown): string {
  if (err instanceof Said) return err.message;
  const name = (err as { name?: string })?.name;
  switch (name) {
    case 'NotAllowedError':
    case 'SecurityError':
      return t('voice.media.denied');
    case 'NotFoundError':
    case 'OverconstrainedError':
      return t('voice.media.noDevice');
    case 'NotReadableError':
      return t('voice.media.inUse');
    default:
      // What the browser says of it is for whoever looks into it, not for the person.
      console.warn('[schatter] voice could not start', err);
      return t('voice.media.other');
  }
}

/** The single, app-wide voice session (at most one channel across all servers). */
export class Voice {
  conn = $state<ServerConn | null>(null);
  channelId = $state<string | null>(null);
  status = $state<VoiceStatus>('idle');
  error = $state<string | null>(null);
  muted = $state(false);
  deafened = $state(false);
  pttDown = $state(false);
  /** Desktop app: the key as it is heard while another program is in front. */
  pttElsewhere = $state<TalkKey>({ held: false, state: 'off', key: '' });
  private elsewhereTimer: ReturnType<typeof setTimeout> | null = null;
  /** Microphone level in dBFS, about twenty times a second; null without a gate. */
  micLevel = $state<number | null>(null);
  /** The gate hears speech right now. */
  micOpen = $state(false);
  /** The gate can tell a voice from noise; false where it goes by loudness alone. */
  micVoice = $state(false);
  /**
   * The gate cannot run here: the browser has no AudioWorklet, or the gate's code did not load.
   * The microphone is then sent as it is, and "When I speak" does what "Always" does. Whether
   * the code loads is only known once a microphone was opened.
   */
  noGate = $state(typeof AudioWorkletNode === 'undefined');
  /** The gate that ran last had no voice detector: it raises nothing then. */
  private noDetector = false;
  /** Whether the microphone was fetched with the browser's own gain. */
  private gainAsked = false;
  /** The microphone runs for the test in the settings, outside a call. */
  testing = $state(false);
  /** We play our own outgoing sound back to ourselves. */
  monitoring = $state(false);
  /** Key of the soundboard button that is playing, if one is. */
  playing = $state<string | null>(null);
  /** user id -> currently speaking (includes ourselves). */
  speaking = $state<Record<string, boolean>>({});
  /** Whether we are sharing our screen. */
  sharing = $state(false);
  /** user id -> we asked to watch that user's screen. */
  watching = $state<Record<string, boolean>>({});
  /** user id -> the screen stream, once its tracks have arrived. */
  screens = $state.raw<Record<string, MediaStream>>({});
  /** user id -> the watched screen carries audio. */
  screenHasAudio = $state<Record<string, boolean>>({});
  /** Watched screens whose sound was switched off here; kept while a screen moves between windows. */
  screenMuted = $state<Record<string, boolean>>({});
  /** Short, passing remark shown in the voice panel (e.g. sharing failed). */
  notice = $state<string | null>(null);
  /** What our share sends, measured every two seconds; null when not sharing or not yet known. */
  shareStats = $state<ShareStats | null>(null);
  /**
   * What our share is called for everyone who sees the channel; empty for no title. What we
   * asked for until the server says what it told the others, then that.
   */
  shareTitle = $state('');

  /** The cameras of this call: ours and those of the others. */
  readonly camera: Camera = new Camera(this);
  /** In which size the screens and cameras we watch are sent to us. */
  readonly sizes: Sizes = new Sizes(this);

  readonly settings: Settings;
  private pc: RTCPeerConnection | null = null;
  private stream: MediaStream | null = null;
  private mic: Mic | null = null;
  private gateModule: Promise<void> | null = null;
  /** The voice detector's code, fetched once; null where it could not be had. */
  private detector: Promise<ArrayBuffer | null> | null = null;
  private monitorEl: HTMLAudioElement | null = null;
  /** `direct`: we hear it straight from the mixer (`hearSound`). */
  private sound: { source: AudioBufferSourceNode; gain: GainNode; direct: boolean } | null = null;
  /** Decoded sounds by their key, the one played longest ago first. */
  private decoded = new Map<string, AudioBuffer>();
  /** Counts the presses of soundboard buttons, to tell a load that a later press has overtaken. */
  private soundTurn = 0;
  private sender: RTCRtpSender | null = null;
  private ctx: AudioContext | null = null;
  private localMeter: Meter | null = null;
  private remotes = new Map<string, Remote>();
  private queue: Promise<void> = Promise.resolve();
  /** Counts the calls of `refreshInput`: of several under way, the last one asked for is taken. */
  private inputTurn = 0;
  /** Bumped whenever the session is torn down, to cancel stale async work. */
  private gen = 0;
  /** `gen` as the last microphone test began. */
  private testGen = -1;
  private rejoinUsed = false;
  private meterTimer: ReturnType<typeof setInterval> | null = null;
  private mutedBeforeDeafen = false;
  private announced = false;
  /** Whether the server answered the current join attempt. */
  private answered = false;
  /**
   * After we abandon a broken connection ourselves, the server may still
   * report that old connection as closed. One such report is ignored.
   */
  private staleCloses = 0;
  /** What servers were told of the calls we joined. */
  private readonly calls = new OwnCalls();
  /** What the call there is now is called (feature `call`): what is said of another is about one that is over. */
  private call: string | null = null;
  /** How long ago the call was last known to be up, and what looks at the clock while there is one. */
  private life = new Lifeline(0);
  private lifeTimer: ReturnType<typeof setInterval> | null = null;
  private watchdog: ReturnType<typeof setTimeout> | null = null;
  /** Our display capture while sharing. Our own preview reads it; that sends nothing more. */
  capture = $state.raw<MediaStream | null>(null);
  private screenVideo: RTCRtpTransceiver | null = null;
  private screenAudio: RTCRtpTransceiver | null = null;
  private screenCodec: VideoName = 'VP8';
  /**
   * Video codecs (`codecKey`) that every viewer who could not show our share so far can show;
   * null while nobody has had that trouble. Kept for the length of the call.
   */
  private screenAccepts: Set<string> | null = null;
  /** The share's sender while it is new, and when it stops being that (`SHARE_SETTLE_MS`). */
  private settling: { sender: RTCRtpSender; until: number } | null = null;
  /** The sizes our share is sent in (feature `simulcast`), none for as it is; and those anyone looks at. */
  private screenLayers: Layer[] = [];
  private screenWanted: Layer[] = ['h'];
  /** Whether our share for games is held at a size it fell below (`floor.ts`). */
  private floor = noFloor();
  /** Whether our line carries the small size of a share beside the large one. */
  private uplink = new Uplink('screen', () => ((this.settling = null), void this.applyScreenEncoding()));
  private encodingQueue: Promise<void> = Promise.resolve();
  private statsTimer: ReturnType<typeof setInterval> | null = null;
  private statsBefore: { bytes: number; at: number } | null = null;
  private sharePending = false;
  /** The server has announced our share (so a later `screen: false` means it ended). */
  private shareConfirmed = false;
  /** A capture kept through an automatic rejoin, to be shared again once back in. */
  private parked = $state.raw<MediaStream | null>(null);
  /** Asks again, after an automatic rejoin, for the screens and cameras that were watched. */
  private rewatch: (() => void)[] = [];
  /** Every screen stream the connection has delivered, watched or not. */
  private knownScreens = new Map<string, MediaStream>();
  /** Watched screens turned up past 100 %, by user: the tile's element is silent and this plays instead. */
  private screenBoosts = new Map<string, ScreenBoost>();
  /** The element each watched screen plays from (its tile's), to move it to other speakers. */
  private screenEls = new Map<string, HTMLMediaElement>();
  /** The tones that were played, made once each. */
  private tones = new Map<ToneKind, AudioBuffer>();
  /**
   * What the system listed at the last change of its devices, while the microphone runs; null
   * while nothing listens for that.
   */
  private devicesBefore: Device[] | null = null;
  /** Counts the changes of the devices: of several lists under way, the last one asked for is taken. */
  private devicesTurn = 0;
  private readonly onDevices = () => void this.devicesChanged();

  /** Someone else came into our voice channel, left it, or started to share their screen there. */
  onPeer: ((kind: 'join' | 'leave' | 'stream') => void) | null = null;

  constructor(settings: Settings) {
    this.settings = settings;
    window.addEventListener('keydown', (e) => this.onKey(e, true));
    window.addEventListener('keyup', (e) => this.onKey(e, false));
    window.addEventListener('blur', () => {
      if (this.pttDown) {
        this.pttDown = false;
        this.applyGate();
      }
    });
  }

  /**
   * Desktop app: what the key to talk does while another program is in front. A key that is held
   * is said to be held again and again; once it no longer is, whatever became of the app's main
   * process, it is held no more.
   */
  heldElsewhere(t: TalkKey): void {
    if (this.elsewhereTimer) clearTimeout(this.elsewhereTimer);
    this.elsewhereTimer = t.held ? setTimeout(() => this.heldElsewhere({ ...this.pttElsewhere, held: false }), ELSEWHERE_STALE_MS) : null;
    const turned = t.held !== this.pttElsewhere.held;
    this.pttElsewhere = t;
    if (turned) this.applyGate();
  }

  /** The key to talk is held, here or while another program is in front. */
  private get pushed(): boolean {
    return this.pttDown || this.pttElsewhere.held;
  }

  get supported(): boolean {
    return typeof navigator !== 'undefined' && !!navigator.mediaDevices?.getUserMedia && 'RTCPeerConnection' in window;
  }

  get active(): boolean {
    return this.status !== 'idle';
  }

  get joined(): boolean {
    return !!this.pc;
  }

  get connected(): boolean {
    return this.joined && this.status === 'connected';
  }

  /** Whose screens and cameras we watch. */
  get watched(): { kind: Picture; user: string }[] {
    const of = (kind: Picture, users: Record<string, boolean>) => Object.keys(users).map((user) => ({ kind, user }));
    return [...of('screen', this.watching), ...of('camera', this.camera.watching)];
  }

  watches(kind: Picture, user: string): boolean {
    return !!(kind === 'screen' ? this.watching : this.camera.watching)[user];
  }

  /** What the connection of the call measured. */
  async stats(): Promise<RTCStatsReport | null> {
    return (await this.pc?.getStats()) ?? null;
  }

  /**
   * Whether one more screen or camera can be watched, and says so where not. A server refuses what
   * is past its bound; one from before that has none.
   */
  mayWatch(): boolean {
    const most = this.conn?.info?.limits?.watched ?? 0;
    if (!most || Object.keys(this.watching).length + Object.keys(this.camera.watching).length < most) return true;
    this.notice = t('voice.camera.most', { n: most });
    return false;
  }

  /** Screen capture exists in this browser (it does not on most phones). */
  get canShare(): boolean {
    return typeof navigator !== 'undefined' && typeof navigator.mediaDevices?.getDisplayMedia === 'function';
  }

  /**
   * Why nothing we send in this call is passed on, if so. The server drops it either way; this
   * is for saying so, and for not sending it in the first place.
   */
  get silenced(): 'channel' | 'moderator' | null {
    const st = this.conn?.voice[this.conn.me?.id ?? ''];
    return this.conn && st && st.channel === this.channelId ? this.conn.silenced(st) : null;
  }

  /** The server of this call passes on what a share is called. */
  get canTitle(): boolean {
    return !!this.conn?.has('screen_title');
  }

  /** The channel lets us share a screen, and what we send is passed on. */
  get mayShare(): boolean {
    return !!this.conn && !!this.channelId && this.conn.can(this.channelId, 'share') && !this.silenced;
  }

  /** Our screen is shared, or will be again once the call that is being made anew is back. */
  get shareOn(): boolean {
    return this.sharing || !!this.parked;
  }

  isIn(conn: ServerConn, channelId: string): boolean {
    return this.conn === conn && this.channelId === channelId && this.status !== 'idle';
  }

  async join(conn: ServerConn, channelId: string): Promise<void> {
    if (this.isIn(conn, channelId) && this.status !== 'failed') return;
    this.rejoinUsed = false;
    this.calls.byHand();
    this.life = new Lifeline(Date.now());
    this.lifeTimer ??= setInterval(() => this.stillThere(), LIFE_EVERY_MS);
    this.rewatch = [];
    if (this.settings.data.joinMuted && this.status === 'idle') this.muted = true;
    await this.start(conn, channelId);
  }

  leave(): void {
    const wasConnected = this.status === 'connected';
    this.rewatch = [];
    this.release(true);
    this.conn = null;
    this.channelId = null;
    this.status = 'idle';
    this.error = null;
    if (wasConnected) this.cue('leave');
  }

  setMuted(muted: boolean): void {
    if (!muted && this.deafened) {
      // Its own tone says that we hear and are heard again.
      this.setDeafened(false);
      this.muted = false;
    } else {
      if (muted !== this.muted) this.cue(muted ? 'mute' : 'unmute');
      this.muted = muted;
    }
    this.applyGate();
    this.sendState();
  }

  setDeafened(deafened: boolean): void {
    if (deafened === this.deafened) return;
    if (deafened) {
      this.mutedBeforeDeafen = this.muted;
      this.muted = true;
    } else {
      this.muted = this.mutedBeforeDeafen;
    }
    this.deafened = deafened;
    this.cue(deafened ? 'deafen' : 'undeafen');
    for (const [user, r] of this.remotes) this.applyVolume(user, r);
    this.applyGate();
    this.sendState();
  }

  setUserVolume(user: string, volume: number): void {
    this.settings.data.volumes[user] = Math.min(MAX_VOLUME, Math.max(0, volume));
    this.settings.save();
    const r = this.remotes.get(user);
    if (r) this.applyVolume(user, r);
  }

  /**
   * An audio element cannot play louder than its source, so past 100 % the voice goes through a
   * gain node instead. The element stays attached and muted: without it the browser does not
   * decode the stream.
   */
  private applyVolume(user: string, r: Remote): void {
    const v = this.settings.volumeOf(user);
    const ctx = this.ctx;
    if (v > 1 && r.meter && ctx) {
      if (!r.boost) {
        r.boost = ctx.createGain();
        r.meter.source.connect(r.boost);
        r.boost.connect(ctx.destination);
      }
      // ponytail: no limiter, a loud voice at 200 % clips; add a DynamicsCompressorNode if that is heard.
      r.boost.gain.value = this.deafened ? 0 : v;
      r.el.muted = true;
      return;
    }
    if (r.boost) {
      r.boost.disconnect();
      r.meter?.source.disconnect(r.boost);
      r.boost = null;
    }
    r.el.volume = Math.min(1, v);
    r.el.muted = this.deafened;
  }

  /** How our screen is captured and sent, within what the server of this call passes on. */
  get screenProfile(): ScreenProfile {
    return this.settings.screenProfile(this.conn?.info?.limits?.screen_mbit);
  }

  /**
   * Pick a screen or window and offer it to the channel. Must run in a click.
   * `kind` says what is shared (text, or a game) and is remembered for next time.
   */
  async startShare(kind?: ScreenHint): Promise<void> {
    const conn = this.conn;
    if (!conn || !this.pc || this.status !== 'connected') return;
    if (this.shareOn || this.sharePending || !this.canShare || !this.mayShare) return;
    if (kind && kind !== this.settings.data.screenHint) {
      this.settings.data.screenHint = kind;
      this.settings.save();
    }
    const gen = this.gen;
    this.sharePending = true;
    this.notice = null;
    // The capture, once the picker gave one. Until it is this.capture, every way out stops it
    // and the desktop app's share sound (on Linux a virtual device and a sweep every 2 s) that
    // captureDisplay may have set up for it.
    let stream: MediaStream | null = null;
    try {
      // The capture prompt has to be opened synchronously inside the click.
      const capturing = this.captureDisplay().then((s) => (stream = s));
      const [, codec] = await Promise.all([capturing, this.screenPick()]);
      const title = await this.windowTitle(conn);
      const video = stream!.getVideoTracks()[0];
      if (gen !== this.gen || !this.pc || this.status !== 'connected' || !video) return;
      stream = stream!;
      video.contentHint = this.screenProfile.hint;
      const audio = stream.getAudioTracks()[0];
      if (audio) audio.contentHint = 'music';
      // The browser's own "stop sharing" control ends the track.
      video.addEventListener('ended', () => {
        if (this.capture === stream) this.stopShare();
      });
      this.capture = stream;
      this.screenCodec = codec;
      this.shareConfirmed = false;
      this.sharing = true;
      this.shareTitle = title;
      this.statsBefore = null;
      this.statsTimer = setInterval(() => void this.measureShare(), 2000);
      if (!conn.send(this.screenStart(conn, stream))) this.stopShare(false);
    } catch (err) {
      if (!isCancel(err)) this.notice = t('voice.share.failed');
    } finally {
      this.sharePending = false;
      const dropped: MediaStream | null = stream;
      if (dropped && this.capture !== dropped) {
        dropped.getTracks().forEach((t) => t.stop());
        // Only when no other share of ours still uses the share sound.
        if (!this.capture && !this.parked) void window.schatterDesktop?.shareAudio(false);
      }
    }
  }

  stopShare(notify = true): void {
    const stream = this.capture;
    // One that waits for its call ends with the same press, and nobody is to be told.
    if (this.parked) this.dropParked();
    if (!stream && !this.sharing) return;
    this.capture = null;
    this.sharing = false;
    this.shareConfirmed = false;
    this.shareTitle = '';
    this.endStats();
    // Who could not show this share may not watch the next.
    this.screenAccepts = null;
    stream?.getTracks().forEach((t) => t.stop());
    void window.schatterDesktop?.shareAudio(false);
    for (const tr of [this.screenVideo, this.screenAudio]) {
      if (!tr) continue;
      void tr.sender.replaceTrack(null).catch(() => {});
      try {
        // Back to what a transceiver created by a remote offer starts with.
        if (tr.currentDirection !== 'stopped') tr.direction = 'recvonly';
      } catch {
        /* already stopped */
      }
    }
    this.screenVideo = null;
    this.screenAudio = null;
    this.settling = null;
    this.uplink.stop();
    this.floor = noFloor();
    if (notify && this.pc) this.conn?.send({ t: 'screen_stop' });
  }

  /**
   * Takes the capture out of a connection that is being replaced, without ending it: the person
   * chose what to share once and should not be asked again because the connection had to be
   * made anew.
   */
  private parkShare(): void {
    // Set aside already, by the step before this one.
    if (this.parked && !this.capture) return;
    const stream = this.capture;
    if (!stream || !this.sharing || !this.shareConfirmed) {
      this.stopShare(false);
      return;
    }
    this.capture = null;
    this.sharing = false;
    this.shareConfirmed = false;
    this.screenVideo = null;
    this.screenAudio = null;
    this.uplink.stop();
    this.parked = stream;
    stream.getVideoTracks()[0]?.addEventListener('ended', () => {
      if (this.parked === stream) this.dropParked();
    });
  }

  private dropParked(): void {
    this.parked?.getTracks().forEach((t) => t.stop());
    if (this.parked) void window.schatterDesktop?.shareAudio(false);
    this.parked = null;
    if (this.sharing) return;
    this.shareTitle = '';
    this.endStats();
  }

  /** What our share sends is not measured any more, nor shown. */
  private endStats(): void {
    if (this.statsTimer) clearInterval(this.statsTimer);
    this.statsTimer = null;
    this.shareStats = null;
  }

  /** Back in voice after an automatic rejoin: the share that was running goes on. */
  private resumeShare(conn: ServerConn): void {
    const stream = this.parked;
    this.parked = null;
    if (!stream) return;
    // Ended meanwhile, by the browser's own "stop sharing".
    if (stream.getVideoTracks()[0]?.readyState !== 'live') {
      stream.getTracks().forEach((t) => t.stop());
      this.shareTitle = '';
      this.endStats();
      return;
    }
    this.capture = stream;
    this.shareConfirmed = false;
    this.sharing = true;
    // The title it had: to the server this is a new share.
    if (!conn.send(this.screenStart(conn, stream))) this.stopShare(false);
  }

  /**
   * The request that starts our share, or starts it again. It carries what the share is called
   * only for a server that lists titles; one that does not is sent what it was always sent.
   */
  private screenStart(conn: ServerConn, capture: MediaStream): ClientMsg {
    const { width, height } = capture.getVideoTracks()[0]?.getSettings() ?? {};
    this.screenLayers = conn.has('simulcast') ? layersOf('screen', width && height ? Math.min(width, height) : 1080) : [];
    this.screenWanted = ['h'];
    const start: ClientMsg = { t: 'screen_start', audio: capture.getAudioTracks().length > 0 };
    if (conn.has('screen_title') && this.shareTitle) start.title = this.shareTitle;
    if (this.screenLayers.length) start.layers = this.screenLayers;
    return start;
  }

  /**
   * The desktop app: what the window just picked is called, as a title a server takes; empty
   * for a whole screen, in a browser, where the system names none, and where the setting or the
   * server says no. The app is asked either way: it forgets the name once it has told it.
   */
  private async windowTitle(conn: ServerConn): Promise<string> {
    const named = await window.schatterDesktop?.shareTitle?.().catch(() => null);
    return this.settings.data.sendWindowTitle && conn.has('screen_title') ? cleanScreenTitle(named) : '';
  }

  /**
   * Says what our running share shows, or with nothing left of `raw` takes the title away. It
   * goes to everyone who sees the channel at once.
   */
  setShareTitle(raw: string): void {
    const conn = this.conn;
    if (!conn || !this.sharing || !conn.has('screen_title')) return;
    const title = cleanScreenTitle(raw);
    if (title === this.shareTitle) return;
    // Not sent, it is not what the others read, and nothing would come back to say so.
    if (conn.send({ t: 'screen_title', title })) this.shareTitle = title;
  }

  /** Start or stop watching someone's screen. Nothing is received unasked. */
  watch(user: string, on: boolean): void {
    const conn = this.conn;
    if (!conn || !this.pc) return;
    if (on) {
      const st = conn.voice[user];
      if (user === conn.me?.id || !st?.screen || st.channel !== this.channelId) return;
      if (this.watching[user] || !this.mayWatch()) return;
      this.watching[user] = true;
      // If its tracks are still flowing from a moment ago, show them at once.
      this.showScreen(user);
    } else {
      if (!this.watching[user]) return;
      this.unwatchLocal(user);
    }
    const layer = on ? this.sizes.first('screen', user) : undefined;
    conn.send(layer ? { t: 'watch', user, kind: 'screen', on, layer } : { t: 'screen_watch', user, watch: on });
  }

  setScreenVolume(user: string, volume: number): void {
    this.settings.data.screenVolumes[user] = Math.min(MAX_VOLUME, Math.max(0, volume));
    this.settings.save();
  }

  /**
   * Plays the sound of a watched screen through `el`, its tile's element, as loud as was set for
   * it; `muted` is the tile's own switch. As with a voice (`applyVolume`), past 100 % the sound
   * goes through a gain node, and the element stays attached and muted.
   */
  playScreen(user: string, el: HTMLMediaElement, muted: boolean): void {
    const v = this.settings.screenVolumeOf(user);
    this.screenEls.set(user, el);
    void playOn(el, this.settings.data.outputDevice);
    // Deafening silences shared sound as well as voices.
    const silent = muted || this.deafened;
    const stream = this.screens[user];
    let boost = this.screenBoosts.get(user);
    if (boost && (v <= 1 || boost.stream !== stream)) {
      this.dropScreenBoost(user);
      boost = undefined;
    }
    if (!boost && v > 1 && stream && this.screenHasAudio[user]) {
      const ctx = this.ensureContext();
      try {
        if (ctx) {
          boost = { stream, source: ctx.createMediaStreamSource(stream), gain: ctx.createGain() };
          boost.source.connect(boost.gain).connect(ctx.destination);
          this.screenBoosts.set(user, boost);
        }
      } catch {
        // No way to turn it up here: it plays at 100 %.
        boost = undefined;
      }
    }
    if (boost) {
      // ponytail: no limiter, as for a voice: loud sound at 200 % clips; add a DynamicsCompressorNode if that is heard.
      boost.gain.gain.value = silent ? 0 : v;
      el.muted = true;
      return;
    }
    el.volume = Math.min(1, v);
    el.muted = silent;
  }

  private dropScreenBoost(user: string): void {
    const boost = this.screenBoosts.get(user);
    if (!boost) return;
    this.screenBoosts.delete(user);
    boost.source.disconnect();
    boost.gain.disconnect();
  }

  /**
   * Desktop app on Linux: which programs a share carries the sound of, by the names the app
   * gave; null for every program. Kept for next time, and heard at once in a running share.
   */
  setShareSound(pick: string[] | null): void {
    // The desktop app takes 64 names at most.
    this.settings.data.shareSound = pick && pick.slice(-64);
    this.settings.save();
    if (this.capture) void window.schatterDesktop?.sharePick?.($state.snapshot(this.settings.data.shareSound)).catch(() => false);
  }

  /** Apply changed resolution / frame rate / sharpness to a running share. */
  async applyScreenSettings(): Promise<void> {
    const video = this.capture?.getVideoTracks()[0];
    if (!video) return;
    try {
      await video.applyConstraints(this.displayVideoConstraints());
    } catch {
      /* the capture keeps its current size */
    }
    await this.applyScreenEncoding();
  }

  /** Re-acquire the microphone after device / processing settings changed. */
  async refreshInput(): Promise<void> {
    // Without a microphone nothing is asked for: one being fetched for a call is still without this.
    if (!this.stream) return;
    // Before the gate, which fetches the microphone itself where this is not what it finds.
    this.gainAsked = this.browserGain;
    this.applyGate();
    const gen = this.gen;
    // Two changes in a row each fetch the microphone, and the fetches may come back in either
    // order. Each reads the settings when it starts, so only the last one started is taken:
    // the microphone then runs as the settings say.
    const turn = ++this.inputTurn;
    const wanted = () => gen === this.gen && turn === this.inputTurn;
    // What this fetch got. Whatever of it is not taken into the call is stopped on every path
    // (left, overtaken, or a step that threw), or the microphone stays on after the call.
    let stream: MediaStream | null = null;
    let mic: Mic | null = null;
    try {
      stream = await this.acquire();
      mic = wanted() ? await this.buildMic(stream) : null;
      if (!mic || !wanted()) return;
      await this.sender?.replaceTrack(mic.out);
      // The call ended while the track was being replaced: nothing to take it into.
      const old = this.stream;
      if (gen !== this.gen || !old) return;
      old.getTracks().forEach((t) => t.stop());
      this.closeMic(this.mic);
      this.stream = stream;
      this.mic = mic;
      this.watchMic(stream);
      this.attachLocalMeter(stream);
      this.applyGate();
      this.syncMonitor();
    } catch (err) {
      // A fetch that was overtaken has nothing to report: the later one speaks for the microphone.
      if (wanted()) this.error = describeMediaError(err);
    } finally {
      if (stream && this.stream !== stream) stream.getTracks().forEach((t) => t.stop());
      if (mic && this.mic !== mic) this.closeMic(mic);
    }
  }

  /**
   * A microphone that goes away during a call (unplugged, taken by the system) ends its track,
   * and the call would go on sending silence. Fetch it again (the default one, if the chosen
   * one is gone) and say so.
   */
  private watchMic(stream: MediaStream): void {
    for (const track of stream.getAudioTracks()) {
      const ended = () => {
        if (this.stream !== stream) return;
        this.notice = t('voice.mic.lost');
        void this.refreshInput();
      };
      track.addEventListener('ended', ended);
      // Gone already while it was being put in: that was said to nobody.
      if (track.readyState === 'ended') ended();
    }
  }

  /** The microphone test in the settings: runs the microphone without a call. */
  async startTest(): Promise<void> {
    if (this.stream || this.active) return;
    this.release(false);
    const gen = this.gen;
    this.testGen = gen;
    let stream: MediaStream | null = null;
    let mic: Mic | null = null;
    try {
      this.ensureContext();
      stream = await this.acquire();
      mic = gen === this.gen ? await this.buildMic(stream) : null;
      if (!mic || gen !== this.gen) return;
      this.stream = stream;
      this.mic = mic;
      this.testing = true;
      this.followDevices();
      this.error = null;
      this.applyGate();
      this.syncMonitor();
    } catch (err) {
      this.error = describeMediaError(err);
    } finally {
      // Fetched and not kept (stopped meanwhile, or the mixer failed): let it go.
      if (stream && this.stream !== stream) stream.getTracks().forEach((t) => t.stop());
      if (mic && this.mic !== mic) this.closeMic(mic);
    }
  }

  /** Also a test whose microphone is still being asked for, but no call begun since. */
  stopTest(): void {
    if (this.testing || this.testGen === this.gen) this.release(false);
  }

  /** The soundboard can play: we are in a call, heard, and our sound runs through the mixer. */
  get canPlay(): boolean {
    return this.status === 'connected' && !!this.mic?.dest && !this.silenced;
  }

  /**
   * Plays a sound into what we send, and to ourselves. A second call with the
   * key of the sound that is playing stops it; another key replaces it.
   * `load` fetches the file when it has not been decoded before.
   */
  async playSound(key: string, load: () => Promise<ArrayBuffer>): Promise<void> {
    const same = this.playing === key;
    this.stopSound();
    if (same) return;
    const ctx = this.ctx;
    if (!ctx || !this.canPlay) return;
    this.playing = key; // at once, so a quick second click cancels
    const turn = ++this.soundTurn;
    try {
      // ponytail: a sound is decoded whole. An own sound may be 5 MB, which can be ten minutes
      // and some hundred MB of samples; limit its length where it is added if that is met.
      const buffer = this.decoded.get(key) ?? (await ctx.decodeAudioData(await load()));
      this.keepSound(key, buffer);
      // Stopped while it loaded (by a press, or by voice ending), or pressed again after that:
      // then it is the later press that plays it.
      if (this.playing !== key || turn !== this.soundTurn) return;
      const dest = this.mic?.dest;
      if (!dest) {
        // The mixer went while the sound loaded: nothing plays, so nothing is shown as playing.
        this.playing = null;
        return;
      }
      const source = ctx.createBufferSource();
      const gain = ctx.createGain();
      gain.gain.value = this.settings.data.soundVolume;
      source.buffer = buffer;
      source.connect(gain).connect(dest);
      source.onended = () => {
        if (this.sound?.source === source) this.stopSound();
      };
      this.sound = { source, gain, direct: false };
      this.hearSound();
      this.applyGate();
      source.start();
    } catch {
      if (this.playing === key && turn === this.soundTurn) this.playing = null;
      this.notice = t('voice.soundboard.failed');
    }
  }

  /** Keeps a decoded sound for the next press, within `SOUND_CACHE_BYTES`. */
  private keepSound(key: string, buffer: AudioBuffer): void {
    const bytes = (b: AudioBuffer) => b.length * b.numberOfChannels * 4;
    // A map hands out its entries in the order they were put in: taken out and put back, this
    // sound is the newest.
    this.decoded.delete(key);
    this.decoded.set(key, buffer);
    let total = 0;
    for (const b of this.decoded.values()) total += bytes(b);
    for (const [old, b] of this.decoded) {
      // The sound that was just asked for stays, however long it is.
      if (total <= SOUND_CACHE_BYTES || old === key) break;
      this.decoded.delete(old);
      total -= bytes(b);
    }
  }

  /**
   * Lets us hear the soundboard ourselves, straight from the mixer. Not while we listen to what
   * we send: the sound is in that too, and would be heard twice, a moment apart.
   */
  private hearSound(): void {
    const sound = this.sound;
    const ctx = this.ctx;
    if (!sound || !ctx) return;
    const direct = !this.deafened && !this.monitorEl?.srcObject;
    if (direct === sound.direct) return;
    sound.direct = direct;
    if (direct) sound.gain.connect(ctx.destination);
    else sound.gain.disconnect(ctx.destination);
  }

  stopSound(): void {
    const sound = this.sound;
    this.sound = null;
    this.playing = null;
    if (sound) {
      sound.source.onended = null;
      try {
        sound.source.stop();
      } catch {
        /* not started */
      }
      sound.gain.disconnect();
    }
    this.applyGate();
  }

  /** A sound was changed or removed: decode it anew next time. */
  forgetSound(key: string): void {
    if (this.playing === key) this.stopSound();
    this.decoded.delete(key);
  }

  setSoundVolume(volume: number): void {
    this.settings.data.soundVolume = Math.min(1, Math.max(0, volume));
    this.settings.save();
    if (this.sound) this.sound.gain.gain.value = this.settings.data.soundVolume;
  }

  /** Hear what the others would hear from us. */
  setMonitoring(on: boolean): void {
    this.monitoring = on;
    this.syncMonitor();
  }

  /**
   * Sets the microphone's track and the gate to what holds now. Called after anything that
   * decides it: muting, the way of talking and its key, being silenced, a sound that plays,
   * a microphone that was fetched anew.
   */
  applyGate(): void {
    const mic = this.mic;
    if (!mic) return;
    if (this.gainAsked !== this.browserGain) void this.refreshInput();
    const s = this.settings.data;
    // Mute and push-to-talk switch the track itself off: that holds whatever the gate does.
    // While the soundboard plays the track has to stay on, so then the gate is shut instead.
    const talking = !this.muted && !this.silenced && (s.mode !== 'ptt' || this.pushed);
    mic.out.enabled = talking || !!this.sound;
    mic.node?.port.postMessage({
      mode: !talking ? 'closed' : s.mode === 'vad' ? 'gate' : 'open',
      threshold: s.gateThreshold,
      hold: s.gateHold / 1000,
      // Not both: until a microphone without the browser's gain is there, that one goes on.
      level: s.autoGainControl && !this.stream?.getAudioTracks()[0]?.getSettings().autoGainControl,
    });
  }

  /** The microphones and speakers the system has; their names only once the microphone was allowed. */
  async listDevices(): Promise<MediaDeviceInfo[]> {
    if (!navigator.mediaDevices?.enumerateDevices) return [];
    try {
      return await navigator.mediaDevices.enumerateDevices();
    } catch {
      return [];
    }
  }

  /**
   * Moves everything this call plays to the speakers chosen in the settings, at once. `again`
   * when they were plugged in again: a browser does not go back to them by itself.
   */
  applyOutput(again = false): void {
    const id = this.settings.data.outputDevice;
    const all: object[] = [...[...this.remotes.values()].map((r) => r.el), ...this.screenEls.values()];
    if (this.ctx) all.push(this.ctx);
    if (this.monitorEl) all.push(this.monitorEl);
    for (const sink of all) void playOn(sink, id, again);
  }

  /** While the microphone runs: a chosen microphone or speakers plugged in again are taken up again. */
  private followDevices(): void {
    const devices = navigator.mediaDevices;
    if (this.devicesBefore || typeof devices?.addEventListener !== 'function') return;
    this.devicesBefore = [];
    devices.addEventListener('devicechange', this.onDevices);
    const turn = ++this.devicesTurn;
    void this.listDevices().then((list) => {
      if (turn === this.devicesTurn && this.devicesBefore) this.devicesBefore = list;
    });
  }

  private unfollowDevices(): void {
    if (!this.devicesBefore) return;
    this.devicesBefore = null;
    this.devicesTurn++;
    navigator.mediaDevices.removeEventListener('devicechange', this.onDevices);
  }

  private async devicesChanged(): Promise<void> {
    const turn = ++this.devicesTurn;
    const now = await this.listDevices();
    const before = this.devicesBefore;
    if (turn !== this.devicesTurn || !before) return;
    this.devicesBefore = now;
    const s = this.settings.data;
    const track = this.stream?.getAudioTracks()[0];
    const running = track?.getSettings().deviceId ?? '';
    if (track && cameBack(s.inputDevice, running, before, now, 'audioinput')) {
      const stream = this.stream;
      await this.refreshInput();
      if (this.stream !== stream && this.stream?.getAudioTracks()[0]?.getSettings().deviceId === s.inputDevice) {
        this.notice = t('voice.mic.back');
      }
    }
    if (cameBack(s.outputDevice, '', before, now, 'audiooutput')) this.applyOutput(true);
  }

  // From here to `onConnRemoved`: what a server connection tells about voice. The app passes
  // it on (`ConnHooks` in server.svelte.ts), for every server; all but the one of this call is dropped.
  onAnswer(conn: ServerConn, sdp: string, call?: string): void {
    if (conn !== this.conn || !this.pc || this.isOther(call) || !isSdp(sdp)) return;
    const pc = this.pc;
    this.enqueue(async () => {
      await pc.setRemoteDescription({ type: 'answer', sdp: tuneOpus(sdp) });
      this.answered = true;
      this.calls.taken();
      this.staleCloses = 0;
      if (this.muted || this.deafened) this.sendState();
      this.resumeShare(conn);
      this.camera.resume();
      // After an automatic rejoin, pick up what we were watching.
      const again = this.rewatch;
      this.rewatch = [];
      for (const what of again) what();
    });
  }

  onOffer(conn: ServerConn, sdp: string, screen?: ScreenSlots, camera?: CameraSlots, call?: string): void {
    if (conn !== this.conn || !this.pc || this.isOther(call) || !isSdp(sdp) || !isSlots(screen) || !isSlots(camera)) return;
    const pc = this.pc;
    this.enqueue(async () => {
      // Of the call before this one, on its way when that was left: this one was not answered yet.
      if (!this.answered) return;
      // The slots only matter while we hold a capture to put into them.
      const slots = screen && this.capture ? screen : null;
      let remote = tuneOpus(sdp);
      // On every offer while we share, or the next one would change the codec back.
      if (slots && conn.has('codecs')) remote = preferPayloads(remote, slots.video, videoOrder(this.screenCodec, this.screenAccepts));
      const lens = camera && this.camera.capture ? camera : null;
      if (lens) remote = this.camera.prefer(remote, lens, conn.has('codecs'));
      await pc.setRemoteDescription({ type: 'offer', sdp: remote });
      if (slots) await this.attachCapture(pc, slots, sdp);
      if (lens) await this.camera.attach(pc, lens, sdp, conn.has('codecs'));
      const answer = await pc.createAnswer();
      await setLocal(pc, answer);
      const local = pc.localDescription?.sdp ?? answer.sdp ?? '';
      conn.send({ t: 'voice_sdp', sdp: tuneOpus(local) });
      if (slots) await this.applyScreenEncoding();
      if (lens) await this.camera.encode();
    });
  }

  onCameraCodecs(conn: ServerConn, accepts: string[]): void {
    if (conn === this.conn && this.pc) this.camera.onCodecs(accepts);
  }

  /** Which sizes of our screen or camera anyone looks at: the others are not made. */
  onLayersWanted(conn: ServerConn, kind: Picture, layers: Layer[]): void {
    if (conn !== this.conn || !this.pc) return;
    if (kind === 'camera') return this.camera.onWanted(layers);
    // The large one begins anew: it holds its size as a new share does.
    const sizes = sizesOf(this.screenVideo?.sender, this.screenLayers);
    const large = (wanted: Layer[]) => sentLayers(sizes, wanted).includes('h');
    if (large(layers) && !large(this.screenWanted)) this.settling = null;
    this.screenWanted = layers;
    void this.applyScreenEncoding();
  }

  onCameraStill(conn: ServerConn, user: string, data: string): void {
    if (conn === this.conn) this.camera.onStill(user, data);
  }

  /**
   * Someone watching cannot show the codec our share is sent in; `accepts` is what they can
   * show. Keep to what all such viewers can show and start the share again in that.
   */
  onScreenCodecs(conn: ServerConn, accepts: string[]): void {
    const capture = this.capture;
    if (conn !== this.conn || !this.pc || !this.sharing || !capture) return;
    const now = narrowed(this.screenCodec, this.screenAccepts, accepted(accepts));
    if (!now) return;
    this.screenAccepts = now;
    conn.send(this.screenStart(conn, capture));
  }

  onClosed(conn: ServerConn, reason: string, call?: string): void {
    if (conn !== this.conn || this.status === 'idle') return;
    // Someone ended the call that is just being made anew: it is not made anew then.
    const before = this.isOther(call) && NO_REJOIN.has(reason) && this.calls.ofThisStay(call ?? '');
    if (this.isOther(call) && !before) return;
    if (call === undefined && !this.answered && this.staleCloses > 0 && !NO_REJOIN.has(reason)) {
      this.staleCloses--;
      return;
    }
    if (NO_REJOIN.has(reason)) {
      this.rewatch = [];
      // The join that is on its way for it is taken back.
      this.release(before);
      this.conn = null;
      this.channelId = null;
      this.status = 'idle';
      const why = CLOSED_ON_PURPOSE[reason];
      this.error = why ? t(why) : null;
      this.cue('leave');
      return;
    }
    void this.recover(false, t(Object.hasOwn(CLOSED_BY_FAULT, reason) ? CLOSED_BY_FAULT[reason] : 'voice.err.ended'));
  }

  /**
   * The server said no: to joining (timed out, the channel is full, joined
   * too often) or to sharing (not allowed here, too often). Said at once
   * and in the server's words.
   */
  onRefused(conn: ServerConn, what: 'join' | 'share' | 'title' | 'camera', message: string, call?: string): void {
    if (conn !== this.conn || this.isOther(call)) return;
    if (what === 'camera') return this.camera.onRefused(message);
    if (what === 'title') {
      // The others still read what the server last told them: so do we.
      const st = conn.voice[conn.me?.id ?? ''];
      if (this.sharing) this.shareTitle = (st?.screen && st.title) || '';
      this.notice = message;
      return;
    }
    if (what === 'share') {
      // A share the server never announced reaches nobody: end the capture.
      if (this.sharing && !this.shareConfirmed) this.stopShare(false);
      this.notice = message;
      return;
    }
    if (this.status === 'idle' || this.status === 'connected') return;
    this.rewatch = [];
    this.release(false);
    this.conn = null;
    this.channelId = null;
    this.status = 'idle';
    this.error = message;
  }

  /**
   * The server refused a `watch` of ours: whether that was asked for here. Where it lists us as
   * watching all the same, it was another size that it would not hear of just now.
   */
  onWatchRefused(conn: ServerConn, user: string, message: string): boolean {
    if (conn !== this.conn) return false;
    const st = conn.voice[user];
    const me = conn.me?.id ?? '';
    const asked = [
      { kind: 'camera' as const, on: this.camera.watching[user], known: st?.camera_viewers },
      { kind: 'screen' as const, on: conn.has('simulcast') && this.watching[user], known: st?.viewers },
    ].filter((a) => a.on);
    if (!asked.length) return false;
    for (const { kind, known } of asked) {
      if (known?.includes(me)) this.sizes.refused(kind, user);
      else {
        if (kind === 'camera') this.camera.unwatch(user);
        else this.unwatchLocal(user);
        this.notice = message;
      }
    }
    return true;
  }

  onState(conn: ServerConn, state: VoiceState, prev: VoiceState | undefined): void {
    if (conn !== this.conn || !this.channelId) return;
    this.camera.onState(state);
    const me = conn.me?.id;
    const here = state.channel === this.channelId;
    if (state.user === me) {
      // The server ended our share (it only counts once it had announced it).
      if (here && state.screen) {
        this.shareConfirmed = true;
        // What the others were told our share is called is what we show ourselves.
        if (this.sharing) this.shareTitle = state.title ?? '';
      } else if (this.sharing && this.shareConfirmed) this.stopShare(false);
      // Silenced, or heard again: the microphone follows, and a sound nobody hears ends.
      if (this.silenced) this.stopSound();
      else this.applyGate();
      return;
    }
    const wasHere = prev?.channel === this.channelId;
    if (here && !wasHere) {
      this.cue('join');
      this.onPeer?.('join');
    }
    if (!here && wasHere) {
      this.cue('leave');
      this.onPeer?.('leave');
      this.removeRemote(state.user);
    }
    if (here && wasHere && state.screen && !prev?.screen) {
      this.cue('stream');
      this.onPeer?.('stream');
    }
    // A watched screen that ended, or whose owner left, closes by itself.
    if (this.watching[state.user] && (!here || !state.screen)) this.unwatchLocal(state.user);
  }

  onConnDisconnected(conn: ServerConn): void {
    if (conn !== this.conn) return;
    if (this.status === 'idle' || this.status === 'failed') return;
    // The connection has given up (banned or removed meanwhile, a server that is not the one
    // remembered): it will not be ready again by itself, and waiting for it would never end.
    if (conn.status === 'error' || conn.status === 'needs_invite') {
      this.rewatch = [];
      this.release(false);
      this.conn = null;
      this.channelId = null;
      this.status = 'idle';
      this.error = t('voice.closed.gaveUp', { server: conn.name });
      return;
    }
    this.rewatch = this.toWatchAgain();
    this.lost(false);
    this.status = 'reconnecting';
  }

  /**
   * The way to the server is gone, and nobody knows for how long: our camera and our screen do not
   * run meanwhile, and are not turned on by the way coming back. Who had one on is told.
   */
  private lost(sendLeave: boolean): void {
    const said = [this.camera.on && t('voice.camera.away'), this.shareOn && t('voice.share.away')].filter(Boolean);
    this.release(sendLeave);
    if (said.length) this.notice = said.join(' ');
  }

  onConnReady(conn: ServerConn): void {
    if (conn !== this.conn || this.status !== 'reconnecting' || this.pc) return;
    this.stillThere();
    const channel = this.channelId;
    if (!channel) return;
    const there = conn.voice[conn.me?.id ?? '']?.channel ?? null;
    if (this.calls.elsewhere({ named: conn.has('call'), call: conn.heldCall, channel: there })) this.stayOut('voice.closed.elsewhere');
    else if (conn.channel(channel)) {
      const said = this.notice;
      void this.start(conn, channel);
      this.notice = said;
    } else {
      this.conn = null;
      this.channelId = null;
      this.status = 'idle';
    }
  }

  /** Whether what the server says is about a call of ours before this one. */
  private isOther(call: string | undefined): boolean {
    return call !== undefined && call !== this.call;
  }

  /** The call is over although nobody ended it, and not joined again by itself. */
  private stayOut(why: 'voice.closed.away' | 'voice.closed.elsewhere', sendLeave = false): void {
    this.rewatch = [];
    this.release(sendLeave);
    this.conn = null;
    this.channelId = null;
    this.status = 'idle';
    this.error = t(why);
  }

  /** Looks at the clock: a call that has been away for too long is given up on (`lifeline.ts`). */
  private stillThere(): void {
    if (this.status === 'idle' || this.status === 'failed') {
      if (this.lifeTimer) clearInterval(this.lifeTimer);
      this.lifeTimer = null;
      return;
    }
    this.life.tick(Date.now(), this.connected && !!this.conn?.connected);
    if (this.status === 'reconnecting' && !this.pc && this.life.gone(Date.now())) this.stayOut('voice.closed.away');
  }

  /** The active server was removed from the list. */
  onConnRemoved(conn: ServerConn): void {
    if (conn === this.conn) this.leave();
  }

  /**
   * Enters `channelId`. Only `recover` says `again`: the call we are in is made anew at once, and
   * what we were sending waits for that. Whoever comes here any other way, the person to another
   * channel or a server that is back, sends nothing but the microphone.
   */
  private async start(conn: ServerConn, channelId: string, again = false, staleCloses = 0): Promise<void> {
    if (!this.supported) {
      this.conn = conn;
      this.channelId = channelId;
      this.status = 'failed';
      this.error = window.isSecureContext
        ? t('voice.unsupported.browser')
        : t('voice.unsupported.secure');
      return;
    }
    this.release(true, again && conn === this.conn && channelId === this.channelId);
    this.staleCloses = staleCloses;
    const gen = this.gen;
    this.conn = conn;
    this.channelId = channelId;
    this.status = 'connecting';
    this.error = null;
    this.announced = false;
    this.answered = false;

    let stream: MediaStream | null = null;
    let mic: Mic | null = null;
    try {
      this.ensureContext();
      stream = await this.acquire();
      if (gen !== this.gen) {
        stream.getTracks().forEach((t) => t.stop());
        return;
      }
      mic = await this.buildMic(stream);
      if (gen !== this.gen) {
        stream.getTracks().forEach((t) => t.stop());
        this.closeMic(mic);
        return;
      }
      this.stream = stream;
      this.mic = mic;
      this.watchMic(stream);
      this.followDevices();
      const pc = new RTCPeerConnection({ bundlePolicy: 'max-bundle' });
      this.pc = pc;
      const transceiver = pc.addTransceiver(mic.out, {
        direction: 'sendonly',
        streams: [mic.outStream],
        sendEncodings: [{ maxBitrate: VOICE_BITRATE }],
      });
      this.sender = transceiver.sender;
      pc.ontrack = (e) => this.onTrack(e);
      pc.onconnectionstatechange = () => this.onPcState(pc);
      this.attachLocalMeter(stream);
      this.applyGate();

      const offer = await pc.createOffer();
      await setLocal(pc, offer);
      if (gen !== this.gen) return;
      const sdp = tuneOpus(pc.localDescription?.sdp ?? offer.sdp ?? '');
      this.call = conn.has('call') ? randomHex(16) : null;
      if (!conn.send(this.call ? { t: 'voice_join', channel: channelId, sdp, call: this.call } : { t: 'voice_join', channel: channelId, sdp })) {
        throw new Said(t('voice.err.notConnected'));
      }
      this.calls.sent(this.call, channelId);
      this.startMeter();
      this.watchdog = setTimeout(() => {
        if (gen !== this.gen || this.status === 'connected') return;
        void this.recover(true, t('voice.err.connectFailed'));
      }, 20000);
    } catch (err) {
      // A microphone fetched before the mixer failed is not the call's: stop it whatever else.
      if (stream && this.stream !== stream) stream.getTracks().forEach((t) => t.stop());
      if (mic && this.mic !== mic) this.closeMic(mic);
      if (gen !== this.gen) return;
      this.release(false);
      this.status = 'failed';
      this.error = describeMediaError(err);
    }
  }

  /**
   * Whether the browser is to raise a quiet voice. Not where the gate decides who is heard: it has
   * to judge how loud a voice is, and the browser would raise one in the next room before it can.
   * The gate raises what it lets through itself (gate-worklet.js), if it has a voice detector.
   */
  private get browserGain(): boolean {
    const s = this.settings.data;
    return s.autoGainControl && (s.mode !== 'vad' || this.noGate || this.noDetector);
  }

  private async acquire(): Promise<MediaStream> {
    const s = this.settings.data;
    this.gainAsked = this.browserGain;
    // While a microphone runs, Chromium hands out the same one again with the processing it has,
    // whatever is asked for, unless it is told that nothing else will do.
    const processed = (must: boolean): MediaTrackConstraints => {
      const as = (on: boolean) => (must ? { exact: on } : on);
      return {
        echoCancellation: as(s.echoCancellation),
        noiseSuppression: as(s.noiseSuppression),
        autoGainControl: as(this.gainAsked),
        channelCount: 1,
      };
    };
    const ways = this.stream ? [processed(true), processed(false)] : [processed(false)];
    // The saved device may be gone: then the default one.
    const tries = s.inputDevice ? [...ways.map((way) => ({ ...way, deviceId: { exact: s.inputDevice } })), ...ways] : ways;
    for (let n = 0; ; n++) {
      try {
        return await navigator.mediaDevices.getUserMedia({ audio: tries[n] });
      } catch (err) {
        const name = (err as { name?: string })?.name;
        if ((name !== 'OverconstrainedError' && name !== 'NotFoundError') || n === tries.length - 1) throw err;
      }
    }
  }

  /** What asks again for all that is watched now. */
  private toWatchAgain(): (() => void)[] {
    return [
      ...Object.keys(this.watching).map((user) => () => this.watch(user, true)),
      ...Object.keys(this.camera.watching).map((user) => () => this.camera.watch(user, true)),
    ];
  }

  /** Recover from a dead media connection, at most once per successful connect. */
  private async recover(sendLeave: boolean, why: string): Promise<void> {
    const conn = this.conn;
    const channel = this.channelId;
    if (!conn || !channel) return;
    const watched = this.toWatchAgain();
    if (watched.length > 0) this.rewatch = watched;
    if (this.rejoinUsed || !conn.connected) {
      if (!conn.connected) {
        this.lost(sendLeave);
        this.status = 'reconnecting'; // rejoined once the server is back
        return;
      }
      this.release(sendLeave);
      this.rewatch = [];
      this.status = 'failed';
      this.error = why;
      return;
    }
    // Awake again after a long sleep, on a connection that has not noticed.
    this.life.tick(Date.now(), false);
    if (this.life.gone(Date.now())) {
      this.stayOut('voice.closed.away', sendLeave);
      return;
    }
    this.rejoinUsed = true;
    const stale = sendLeave && this.pc ? 1 : 0;
    this.release(sendLeave, true);
    this.status = 'reconnecting';
    await this.start(conn, channel, true, stale);
  }

  /**
   * Free all media resources. Keeps `conn` / `channelId` for the caller to decide. Every end of a
   * call comes through here, and here alone is decided whether our camera and our screen go on:
   * they end, unless `keep` says that this very call is made anew at once (`start`, `recover`).
   */
  private release(sendLeave: boolean, keep = false): void {
    this.gen++;
    this.queue = Promise.resolve();
    this.staleCloses = 0;
    this.call = null;
    if (this.watchdog) clearTimeout(this.watchdog);
    this.watchdog = null;
    if (sendLeave && this.pc && this.conn) this.conn.send({ t: 'voice_leave' });
    // Leaving voice ends our share and every watch. A connection that is only being made
    // anew keeps the share for when it is back.
    if (keep) this.parkShare();
    else {
      this.stopShare(false);
      this.dropParked();
      // Also of a share that was only set aside.
      this.shareTitle = '';
    }
    this.camera.release(keep);
    this.sizes.release();
    this.sharePending = false;
    this.watching = {};
    this.screens = {};
    this.screenHasAudio = {};
    this.screenMuted = {};
    this.knownScreens.clear();
    for (const user of [...this.screenBoosts.keys()]) this.dropScreenBoost(user);
    this.screenEls.clear();
    this.screenAccepts = null;
    this.notice = null;
    this.unfollowDevices();
    if (this.pc) {
      this.pc.ontrack = null;
      this.pc.onconnectionstatechange = null;
      try {
        this.pc.close();
      } catch {
        /* ignore */
      }
    }
    this.pc = null;
    this.sender = null;
    this.stream?.getTracks().forEach((t) => t.stop());
    this.stream = null;
    this.closeMic(this.mic);
    this.mic = null;
    // A sound that was still loading has nowhere to play any more.
    this.playing = null;
    this.micLevel = null;
    this.micOpen = false;
    this.micVoice = false;
    this.testing = false;
    this.syncMonitor();
    this.detachMeter(this.localMeter);
    this.localMeter = null;
    for (const user of [...this.remotes.keys()]) this.removeRemote(user);
    if (this.meterTimer) clearInterval(this.meterTimer);
    this.meterTimer = null;
    this.speaking = {};
  }

  private enqueue(job: () => Promise<void>): void {
    const gen = this.gen;
    this.queue = this.queue
      .then(async () => {
        if (gen !== this.gen) return;
        await job();
      })
      .catch((err) => {
        if (gen !== this.gen) return;
        console.warn('[schatter] voice negotiation failed', err);
        void this.recover(true, t('voice.err.setup'));
      });
  }

  private onPcState(pc: RTCPeerConnection): void {
    if (pc !== this.pc) return;
    switch (pc.connectionState) {
      case 'connected':
        this.status = 'connected';
        this.error = null;
        this.rejoinUsed = false;
        if (!this.announced) {
          this.announced = true;
          this.cue('join');
        }
        break;
      case 'disconnected':
        this.status = 'reconnecting';
        break;
      case 'failed':
        void this.recover(true, t('voice.err.lost'));
        break;
      default:
        break;
    }
  }

  private onTrack(e: RTCTrackEvent): void {
    const stream = e.streams[0];
    if (!stream) return;
    // The server names each stream after its member. Only a member of the server it is (not
    // anything it makes up), and no more of them than a call can hold: what the server sends
    // decides how many players and meters are built.
    const lens = streamOwner('cam-', stream.id);
    if (lens) {
      if (this.mayHold(this.camera.held, lens)) this.camera.onStream(lens, stream);
      return;
    }
    const owner = streamOwner('screen-', stream.id);
    if (owner) {
      // A screen: shown by the stage, never treated as a voice.
      if (!this.mayHold(this.knownScreens, owner)) return;
      this.knownScreens.set(owner, stream);
      if (this.watching[owner]) this.showScreen(owner);
      return;
    }
    const user = stream.id;
    if (!this.mayHold(this.remotes, user)) return;
    this.removeRemote(user);
    const el = new Audio();
    el.autoplay = true;
    void playOn(el, this.settings.data.outputDevice);
    el.srcObject = stream;
    void el.play().catch(() => {
      /* autoplay is allowed after the join click; ignore otherwise */
    });
    const remote: Remote = { stream, el, meter: this.makeMeter(stream), boost: null };
    this.applyVolume(user, remote);
    this.remotes.set(user, remote);
    e.track.addEventListener('ended', () => {
      if (this.remotes.get(user) === remote) this.removeRemote(user);
    });
  }

  /** Whether a stream of `user` may be kept in `held`: a member of this server, within the bound. */
  private mayHold(held: ReadonlyMap<string, unknown>, user: string): boolean {
    if (!/^[0-9a-f]{64}$/.test(user) || !this.conn?.members[user]) return false;
    return held.has(user) || held.size < MAX_REMOTES;
  }

  private removeRemote(user: string): void {
    const r = this.remotes.get(user);
    if (!r) return;
    this.remotes.delete(user);
    r.boost?.disconnect();
    this.detachMeter(r.meter);
    r.el.pause();
    r.el.srcObject = null;
    if (this.speaking[user]) delete this.speaking[user];
  }

  private showScreen(user: string): void {
    const stream = this.knownScreens.get(user);
    if (!stream || !stream.getTracks().some((t) => t.readyState === 'live')) return;
    if (this.screens[user] !== stream) this.screens = { ...this.screens, [user]: stream };
    if (stream.getAudioTracks().length > 0) this.screenHasAudio[user] = true;
  }

  private unwatchLocal(user: string): void {
    delete this.watching[user];
    this.sizes.forget('screen', user);
    this.screenEls.delete(user);
    delete this.screenHasAudio[user];
    delete this.screenMuted[user];
    this.dropScreenBoost(user);
    if (user in this.screens) {
      const { [user]: _gone, ...rest } = this.screens;
      this.screens = rest;
    }
  }

  private displayVideoConstraints(): MediaTrackConstraints {
    const p = this.screenProfile;
    const video: MediaTrackConstraints = { frameRate: { ideal: p.fps, max: p.fps } };
    if (p.size) {
      video.width = { ideal: p.size.width, max: p.size.width };
      video.height = { ideal: p.size.height, max: p.size.height };
    }
    return video;
  }

  private async captureDisplay(): Promise<MediaStream> {
    const video = this.displayVideoConstraints();
    // Shared audio is passed through untouched; where the browser can, it
    // leaves this tab's own sound (the voices) out of a system capture.
    const audio = {
      echoCancellation: false,
      noiseSuppression: false,
      autoGainControl: false,
      restrictOwnAudio: true,
    } as MediaTrackConstraints;
    // A shared window brings its own program's sound where the browser can tell that apart
    // (`windowAudio`, Chrome on Windows); a shared screen brings the system's.
    const hints = { selfBrowserSurface: 'exclude', systemAudio: 'include', windowAudio: 'window' } as DisplayMediaStreamOptions;
    let stream: MediaStream;
    try {
      stream = await navigator.mediaDevices.getDisplayMedia({ ...hints, video, audio });
    } catch (err) {
      if (isCancel(err)) throw err;
      // Some browsers refuse audio capture outright: share the picture alone.
      stream = await navigator.mediaDevices.getDisplayMedia({ video });
    }
    // The desktop app on Windows hands over the sound of the whole system, the call included.
    // Unless the browser says it keeps ours out of it, the people watching would hear
    // themselves: then rather no sound. Saying nothing counts as not keeping it out.
    const sound = stream.getAudioTracks()[0];
    if (sound && window.schatterDesktop && (sound.getSettings() as { restrictOwnAudio?: boolean }).restrictOwnAudio !== true) {
      sound.stop();
      stream.removeTrack(sound);
      this.notice = t('voice.share.noSound');
    }
    if (!stream.getAudioTracks().length) await this.addDesktopAudio(stream, audio);
    return stream;
  }

  /** The desktop app on Linux: the other programs' sound arrives as a microphone the app sets up. */
  private async addDesktopAudio(stream: MediaStream, audio: MediaTrackConstraints): Promise<void> {
    const desktop = window.schatterDesktop;
    const label = await desktop?.shareAudio(true, $state.snapshot(this.settings.data.shareSound)).catch(() => null);
    if (!desktop || !label) return;
    try {
      // The new device takes a moment to show up.
      for (let i = 0; i < 10; i++) {
        const devices = await navigator.mediaDevices.enumerateDevices();
        const d = devices.find((x) => x.kind === 'audioinput' && x.label.includes(label));
        if (d) {
          const mic = await navigator.mediaDevices.getUserMedia({
            audio: { ...audio, channelCount: 2, deviceId: { exact: d.deviceId } },
          });
          stream.addTrack(mic.getAudioTracks()[0]);
          return;
        }
        await new Promise((r) => setTimeout(r, 200));
      }
    } catch {
      /* fall through: no sound */
    }
    void desktop.shareAudio(false);
  }

  private screenPick(): Promise<VideoName> {
    const p = this.screenProfile;
    return pickCodec(p.size?.width ?? 1920, p.size?.height ?? 1080, p.maxBitrate, p.fps);
  }

  /** Put our capture into the m-lines the server reserved for it. Idempotent. */
  private async attachCapture(pc: RTCPeerConnection, slots: ScreenSlots, offerSdp: string): Promise<void> {
    const capture = this.capture;
    if (!capture) return;
    const find = (mid: string) => pc.getTransceivers().find((t) => t.mid === mid);
    const attach = async (tr: RTCRtpTransceiver | undefined, track: MediaStreamTrack | undefined) => {
      if (!tr || !track) return null;
      if (tr.sender.track !== track) await tr.sender.replaceTrack(track);
      if (tr.direction !== 'sendonly') tr.direction = 'sendonly';
      return tr;
    };
    const video = await attach(find(slots.video), capture.getVideoTracks()[0]);
    if (video) {
      this.screenVideo = video;
      preferCodec(video, offerSdp, slots.video, this.screenCodec, this.screenAccepts, this.conn?.has('codecs') ?? false);
    }
    if (slots.audio) {
      const audio = await attach(find(slots.audio), capture.getAudioTracks()[0]);
      if (audio) this.screenAudio = audio;
    }
  }

  /** Read from the browser what the share sends right now. */
  private async measureShare(): Promise<void> {
    const sender = this.screenVideo?.sender;
    if (!sender?.track || typeof sender.getStats !== 'function') return;
    const gen = this.gen;
    try {
      const report = await sender.getStats();
      if (gen !== this.gen || sender !== this.screenVideo?.sender) return;
      // The fields beyond the standard ones are Chromium's; they are simply absent elsewhere.
      type Out = RTCOutboundRtpStreamStats & {
        frameWidth?: number;
        frameHeight?: number;
        framesPerSecond?: number;
        qualityLimitationReason?: string;
        powerEfficientEncoder?: boolean;
      };
      let out: Out | null = null;
      // Of a share in several sizes: what all of them take, and of those that are sent the largest.
      let bytes = 0;
      let estimate: number | null = null;
      const codecs = new Map<string, { mimeType?: string; sdpFmtpLine?: string }>();
      report.forEach((s) => {
        if (s.type === 'outbound-rtp' && s.kind === 'video') {
          bytes += Number(s.bytesSent) || 0;
          const lines = (x: (Out & { active?: boolean }) | null) => (x && x.active !== false ? (x.frameHeight ?? 0) : -1);
          if (!out || lines(s as Out) > lines(out)) out = s as Out;
        } else if (s.type === 'codec') codecs.set(s.id, s);
        else if (s.type === 'candidate-pair' && typeof s.availableOutgoingBitrate === 'number') {
          estimate = Math.max(estimate ?? 0, s.availableOutgoingBitrate);
        }
      });
      const o = out as Out | null;
      if (!o || typeof o.bytesSent !== 'number') return;
      const before = this.statsBefore;
      this.statsBefore = { bytes, at: o.timestamp };
      // A rate needs two readings; a share that was started again counts from zero.
      if (!before || o.timestamp <= before.at || bytes < before.bytes || !o.frameHeight) return;
      const small = !sentLayers(sizesOf(sender, this.screenLayers), this.screenWanted).includes('h');
      const codec = codecs.get(o.codecId ?? '');
      const name = codec?.mimeType?.split('/')[1] ?? '';
      const profile = { 3: ' High', 2: ' Main' }[h264Rank(codec?.sdpFmtpLine)] ?? '';
      this.shareStats = {
        width: o.frameWidth ?? 0,
        height: o.frameHeight,
        fps: o.framesPerSecond ?? 0,
        mbit: ((bytes - before.bytes) * 8) / (o.timestamp - before.at) / 1000,
        codec: name.toUpperCase() === 'H264' ? `H.264${profile}` : name,
        hardware: typeof o.powerEfficientEncoder === 'boolean' ? o.powerEfficientEncoder : null,
        small,
        limit: o.qualityLimitationReason === 'cpu' || o.qualityLimitationReason === 'bandwidth' ? o.qualityLimitationReason : null,
      };
      // A share for games that got too small is held at a size (`floor.ts`). While it is new it
      // holds its size anyway, and what it sends then says nothing yet.
      const p = this.screenProfile;
      if (p.hint !== 'motion') {
        // Text is never held; a share that becomes a game again starts as a new one would.
        this.floor = noFloor();
        return;
      }
      // The small one alone is small because nobody needs more.
      if (small || this.settling?.sender !== sender || Date.now() < this.settling.until) return;
      const floor = nextFloor(
        this.floor,
        { asked: sender.track.getSettings().height ?? 0, sent: o.frameHeight, estimate: estimate as number | null, ceiling: p.maxBitrate },
        Date.now(),
      );
      const changed = floor.held !== this.floor.held;
      this.floor = floor;
      if (changed) await this.applyScreenEncoding();
    } catch {
      /* nothing to show this time */
    }
  }

  /**
   * Bitrate, frame rate and what to give up first under pressure. One at a time: a browser
   * refuses parameters that were read before another change of them went through, and what was
   * decided here (a share held at the floor, say) would then never reach the encoder.
   */
  private applyScreenEncoding(): Promise<void> {
    this.encodingQueue = this.encodingQueue.then(() => this.setScreenEncoding()).catch(() => {});
    return this.encodingQueue;
  }

  private async setScreenEncoding(): Promise<void> {
    const p = this.screenProfile;
    const video = this.capture?.getVideoTracks()[0];
    const sender = this.screenVideo?.sender;
    if (!video || !sender || sender.track !== video) return;
    video.contentHint = p.hint;
    if (this.settling?.sender !== sender) {
      this.settling = { sender, until: Date.now() + SHARE_SETTLE_MS };
      const gen = this.gen;
      setTimeout(() => {
        if (gen !== this.gen || this.settling?.sender !== sender) return;
        this.settling.until = 0;
        void this.applyScreenEncoding();
      }, SHARE_SETTLE_MS);
    }
    const settled = Date.now() >= this.settling.until;
    try {
      // A share for games that fell below the floor is held there: smaller and with fewer
      // pictures than asked for, and from then on it gives up pictures, not sharpness.
      const held = p.hint === 'motion' && this.floor.held;
      const of = {
        side: video.getSettings().height ?? 1080,
        most: p.maxBitrate,
        fps: held ? Math.min(p.fps, FLOOR_FPS) : p.fps,
        room: this.settings.screenRoom(this.conn?.info?.limits?.screen_mbit),
        scale: held ? FLOOR_SCALE : 1,
      };
      const layers = sizesOf(sender, this.screenLayers);
      const wanted = await this.uplink.carried(sender, { layers, wanted: this.screenWanted, of });
      if (sender !== this.screenVideo?.sender) return;
      await setEncodings(
        sender,
        (layer) => encodingOf('screen', layer, layers, wanted, of),
        (params) => {
          params.degradationPreference = p.hint === 'detail' || !settled || held ? 'maintain-resolution' : 'maintain-framerate';
        },
      );
    } catch (err) {
      console.warn('[schatter] could not set screen encoding', err);
    }
    // Shared sound is music and games rather than speech: give it more room.
    // (Per-line Opus settings in the SDP are not an option: bundled m-lines
    // that share a payload type must also share its parameters.)
    const audio = this.screenAudio?.sender;
    if (!audio?.track) return;
    try {
      const params = audio.getParameters();
      if (!params.encodings?.length) return;
      params.encodings[0].maxBitrate = SCREEN_AUDIO_BITRATE;
      await audio.setParameters(params);
    } catch {
      /* the default bitrate is fine */
    }
  }

  private sendState(): void {
    if (!this.conn || !this.pc) return;
    this.conn.send({ t: 'voice_state', muted: this.muted, deafened: this.deafened });
  }

  private onKey(e: KeyboardEvent, down: boolean): void {
    if (this.settings.data.mode !== 'ptt' || e.code !== this.settings.data.pttKey) return;
    // Let go of anywhere it ends; pressed to write it does not begin.
    if (down && (e.repeat || isWriting(e, e.target))) return;
    if (this.pttDown === down) return;
    this.pttDown = down;
    this.applyGate();
  }

  private ensureContext(): AudioContext | null {
    if (!this.ctx) {
      const Ctor = window.AudioContext ?? (window as unknown as { webkitAudioContext?: typeof AudioContext }).webkitAudioContext;
      if (!Ctor) return null;
      try {
        const ctx = new Ctor();
        this.ctx = ctx;
        // Its tones, the soundboard and the voices past 100 % come out of it.
        void playOn(ctx, this.settings.data.outputDevice);
        // What we send runs through this context: a phone call or a sleeping
        // tab may suspend it, and then it has to be woken again.
        ctx.onstatechange = () => {
          if (ctx.state !== 'running' && ctx.state !== 'closed' && this.mic) void ctx.resume().catch(() => {});
        };
      } catch {
        return null;
      }
    }
    if (this.ctx.state === 'suspended') void this.ctx.resume().catch(() => {});
    return this.ctx;
  }

  /**
   * Puts the gate between the microphone and what is sent. Without
   * AudioWorklet (or if it fails to load) the microphone is sent as it is.
   */
  private async buildMic(stream: MediaStream): Promise<Mic> {
    const plain: Mic = { out: stream.getAudioTracks()[0], outStream: stream, node: null, source: null, dest: null };
    const ctx = this.ensureContext();
    if (!ctx?.audioWorklet || typeof AudioWorkletNode === 'undefined') {
      this.noGate = true;
      return plain;
    }
    try {
      this.gateModule ??= ctx.audioWorklet.addModule(new URL('gate-worklet.js', document.baseURI));
      await this.gateModule;
      // Without the detector the gate still works, by loudness alone.
      this.detector ??= fetch(rnnoiseUrl)
        .then((r) => (r.ok ? r.arrayBuffer() : null))
        .catch(() => null);
      const rnnoise = await this.detector;
      if (!rnnoise) this.detector = null;
      const source = ctx.createMediaStreamSource(stream);
      const node = new AudioWorkletNode(ctx, 'schatter-gate', {
        numberOfInputs: 1,
        numberOfOutputs: 1,
        outputChannelCount: [1],
        channelCount: 1,
        channelCountMode: 'explicit',
        processorOptions: { rnnoise },
      });
      const dest = ctx.createMediaStreamDestination();
      source.connect(node).connect(dest);
      node.port.onmessage = (e: MessageEvent<{ db: number; open: boolean; voice: boolean }>) => {
        if (this.mic?.node !== node) return;
        this.micLevel = e.data.db;
        this.micOpen = e.data.open;
        this.micVoice = e.data.voice;
        if (this.noDetector === !e.data.voice) return;
        this.noDetector = !e.data.voice;
        this.applyGate();
      };
      this.noGate = false;
      return { out: dest.stream.getAudioTracks()[0], outStream: dest.stream, node, source, dest };
    } catch (err) {
      console.warn('[schatter] no voice gate, sending the microphone as it is', err);
      this.gateModule = null;
      this.noGate = true;
      return plain;
    }
  }

  private closeMic(mic: Mic | null): void {
    if (!mic?.node) return;
    if (mic === this.mic && this.sound) this.stopSound();
    mic.node.port.onmessage = null;
    try {
      mic.source?.disconnect();
      mic.node.disconnect();
    } catch {
      /* ignore */
    }
    mic.out.stop();
  }

  private syncMonitor(): void {
    const stream = this.monitoring ? (this.mic?.outStream ?? null) : null;
    if (!stream) {
      if (this.monitorEl) this.monitorEl.srcObject = null;
      if (!this.mic) this.monitoring = false;
      this.hearSound();
      return;
    }
    if (!this.monitorEl) {
      this.monitorEl = new Audio();
      void playOn(this.monitorEl, this.settings.data.outputDevice);
    }
    if (this.monitorEl.srcObject !== stream) this.monitorEl.srcObject = stream;
    void this.monitorEl.play().catch(() => {});
    this.hearSound();
  }

  private makeMeter(stream: MediaStream): Meter | null {
    const ctx = this.ensureContext();
    if (!ctx) return null;
    try {
      const source = ctx.createMediaStreamSource(stream);
      const analyser = ctx.createAnalyser();
      analyser.fftSize = 512;
      source.connect(analyser);
      return { source, analyser, lastLoud: 0 };
    } catch {
      return null;
    }
  }

  private detachMeter(m: Meter | null): void {
    if (!m) return;
    try {
      m.source.disconnect();
    } catch {
      /* ignore */
    }
  }

  private attachLocalMeter(stream: MediaStream): void {
    this.detachMeter(this.localMeter);
    this.localMeter = this.makeMeter(stream);
  }

  private startMeter(): void {
    if (this.meterTimer) clearInterval(this.meterTimer);
    const buf = new Float32Array(512);
    const level = (m: Meter): number => {
      m.analyser.getFloatTimeDomainData(buf);
      let sum = 0;
      for (let i = 0; i < buf.length; i++) sum += buf[i] * buf[i];
      return Math.sqrt(sum / buf.length);
    };
    const update = (user: string, m: Meter | null, allowed: boolean, now: number) => {
      if (!m) return;
      if (allowed && level(m) > SPEAK_THRESHOLD) m.lastLoud = now;
      const speaking = allowed && now - m.lastLoud < SPEAK_HOLD_MS;
      if (!!this.speaking[user] !== speaking) {
        if (speaking) this.speaking[user] = true;
        else delete this.speaking[user];
      }
    };
    this.meterTimer = setInterval(() => {
      const now = performance.now();
      const me = this.conn?.me?.id;
      const talking = !this.muted && !this.silenced && (this.settings.data.mode !== 'ptt' || this.pushed);
      const sending = (talking || !!this.sound) && this.status === 'connected';
      if (me && this.mic?.node) {
        // The gate already knows, and it holds the gate open itself.
        const speaking = this.status === 'connected' && ((talking && this.micOpen) || !!this.sound);
        if (!!this.speaking[me] !== speaking) {
          if (speaking) this.speaking[me] = true;
          else delete this.speaking[me];
        }
      } else if (me) update(me, this.localMeter, sending, now);
      for (const [user, r] of this.remotes) {
        const st = this.conn?.voice[user];
        update(user, r.meter, !st?.muted, now);
      }
    }, 50);
  }

  /**
   * Short tone (`tones.ts`) for someone joining, leaving, starting to share their screen or poking
   * us, and for our own microphone and headphones going off and on again, so that a key pressed
   * without looking is answered. Heard here only: it is not part of what we send. Do not disturb
   * silences them all.
   */
  cue(kind: ToneKind): void {
    if (!this.settings.data.sounds || this.settings.data.dnd) return;
    const ctx = this.ensureContext();
    if (!ctx) return;
    // Browsers wake it only after someone used the page: a knock that waits for that is late, and dropped.
    if (ctx.state === 'suspended' && kind === 'poke') {
      const asked = Date.now();
      void ctx
        .resume()
        .then(() => ctx.state === 'running' && Date.now() - asked < 1000 && this.cue(kind))
        .catch(() => {});
      return;
    }
    if (ctx.state !== 'running') return;
    try {
      let tone = this.tones.get(kind);
      if (!tone) {
        const samples = toneSamples(kind);
        tone = new AudioBuffer({ length: samples.length, sampleRate: RATE });
        tone.copyToChannel(samples, 0);
        this.tones.set(kind, tone);
      }
      const source = ctx.createBufferSource();
      const gain = ctx.createGain();
      // Not part of any voice or screen level: the tones have their own.
      gain.gain.value = TONE_PEAK * Math.min(1, Math.max(0, this.settings.data.cueVolume));
      source.buffer = tone;
      source.connect(gain).connect(ctx.destination);
      source.start();
    } catch {
      /* sounds are best effort */
    }
  }
}

/**
 * Whose screen (or camera) a stream is, or null if it is not one. Such streams are
 * labelled `screen-` or `cam-` plus the user id as unpadded base64url (a stream id is
 * limited to 64 characters, which rules out a prefix plus the hex id).
 */
/** The most voices (and screens) of others a call keeps: the server's MAX_VOICE_MEMBERS (50), and room. */
const MAX_REMOTES = 64;
/** The longest description a server's offer or answer may be (the core's MAX_SDP). */
const MAX_SDP = 512 * 1024;

/** A session description, as far as its type and size go; the browser reads the rest. */
function isSdp(sdp: unknown): sdp is string {
  return typeof sdp === 'string' && sdp.length > 0 && sdp.length <= MAX_SDP;
}

/** The screen slots of an offer: none, or a video mid and maybe an audio mid, each a short string. */
function isSlots(screen: unknown): screen is ScreenSlots | undefined {
  if (screen === undefined || screen === null) return true;
  if (typeof screen !== 'object') return false;
  const { video, audio } = screen as Record<string, unknown>;
  const mid = (v: unknown) => typeof v === 'string' && v.length > 0 && v.length <= 32;
  return mid(video) && (audio === undefined || audio === null || mid(audio));
}

function streamOwner(prefix: 'screen-' | 'cam-', streamId: string): string | null {
  if (!streamId.startsWith(prefix)) return null;
  try {
    const raw = atob(streamId.slice(prefix.length).replace(/-/g, '+').replace(/_/g, '/'));
    return Array.from(raw, (c) => c.charCodeAt(0).toString(16).padStart(2, '0')).join('');
  } catch {
    return null;
  }
}
