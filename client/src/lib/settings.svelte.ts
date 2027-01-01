import { ATTENTION_DEFAULTS, attentionPrefs, type AttentionPrefs } from './attention';
import { i18n, t, type Key } from './i18n.svelte';
import { type Accent, THEMES, cleanAccent } from './themes';
import { forgetJson, loadJson, saveJson } from './util';

const KEY = 'schatter.settings';
/** Where the member list kept whether it is open, before every fold was kept in the settings. */
const OLD_MEMBERS_KEY = 'schatter.members';

/** `vad`: only while speaking. `open`: always. `ptt`: only while the key is held. */
export type VoiceMode = 'vad' | 'open' | 'ptt';
/** Range of the gate threshold in dBFS; the level meter uses the same scale. */
export const GATE_MIN_DB = -70;
export const GATE_MAX_DB = -10;
/** A voice, and the sound of a shared screen, can be turned up to twice its level. */
export const MAX_VOLUME = 2;
export type ScreenRes = '720' | '1080' | '1440' | 'source';
export type ScreenFps = 15 | 30 | 60;
/**
 * What is shared. `detail` is text and code: the picture stays sharp and movement may stutter.
 * `motion` is games and video: movement stays smooth and the picture may get coarser.
 */
export type ScreenHint = 'detail' | 'motion';
/** Upper bitrates one can pick for a share, in Mbit/s. Coarse on purpose. */
export const SCREEN_MBIT = [2, 4, 6, 8, 12, 16] as const;
/** What a server passes on of one share where it does not say (`limits.screen_mbit`), in Mbit/s. */
export const SCREEN_MBIT_SERVER = 20;

export type CameraRes = '360' | '720' | '1080';
export type CameraFps = 15 | 30;
/** What a server passes on of one camera where it does not say (`limits.camera_kbit`). */
export const CAMERA_KBIT_SERVER = 2500;

export interface SettingsData {
  /** The microphone's device id; empty for the system's default. */
  inputDevice: string;
  /** Where everything is heard (voices, shared screens, sounds, tones), by device id; empty for the system's default. */
  outputDevice: string;
  echoCancellation: boolean;
  noiseSuppression: boolean;
  autoGainControl: boolean;
  mode: VoiceMode;
  /** Level in dBFS above which the microphone counts as speech. */
  gateThreshold: number;
  /** Milliseconds the microphone stays open after speech. */
  gateHold: number;
  /** KeyboardEvent.code of the push-to-talk key. */
  pttKey: string;
  /** Desktop app: the key talks in a call also while another program is in front. */
  pttElsewhere: boolean;
  /** Electron accelerators ("Control+Alt+M") that work outside the window in the desktop app; null = none. */
  desktopKeys: { mute: string | null; deafen: string | null };
  sounds: boolean;
  /** Loudness 0..1 of the tones for joining, leaving and a screen being shared. */
  cueVolume: number;
  /** People without a picture get a small face that talks, instead of their initials. */
  faces: boolean;
  /** Nothing moves that need not: the fire and the faces stand still, nothing fades. */
  lessMotion: boolean;
  /** The member list beside the chat is folded away (on a wide screen; a narrow one opens it as a drawer). */
  membersFolded: boolean;
  /** The server's picture above the channel list is folded away. */
  bannerFolded: boolean;
  /** The list of direct messages is folded away, and the list of archived ones. */
  dmsFolded: boolean;
  archiveFolded: boolean;
  /** The line of formats above the composer is folded away. */
  formatsFolded: boolean;
  /** Loudness 0..1 of what the soundboard plays, for us and for the others. */
  soundVolume: number;
  /** Show system notifications for new messages while the window is away. */
  notifications: boolean;
  /** Also while no Schatter is open, by Web Push, where the server this page comes from does that. */
  push: boolean;
  /** A notification shows what the message says; off, it only says who wrote and where. */
  notifyPreview: boolean;
  /** Which events make the taskbar icon (in a browser, the tab's title) blink while the window is away. */
  attention: AttentionPrefs;
  /** Also a system notification when someone reacts to a message of ours; the bell lists them either way. */
  notifyReactions: boolean;
  /** Do not disturb: no system notifications, no tones, no blinking, whatever else is switched on. */
  dnd: boolean;
  /** The microphone is muted on joining a voice channel. */
  joinMuted: boolean;
  /** Per-user playback volume 0..`MAX_VOLUME`, keyed by user id. */
  volumes: Record<string, number>;
  screenRes: ScreenRes;
  /** Frame rate for text and code. */
  screenFps: ScreenFps;
  /** Frame rate for games and video. */
  screenGameFps: ScreenFps;
  /** What was shared last, and is shared next. */
  screenHint: ScreenHint;
  /** Upper bitrate of a share in Mbit/s; 0 = from resolution and frame rate. */
  screenMbit: number;
  /**
   * Desktop app on Linux: the programs whose sound a share carries, by name; null for every
   * program, none for a silent share.
   */
  shareSound: string[] | null;
  /**
   * Desktop app: a share starts with the title of the window it shows, for everyone in the
   * channel to read. Off, it starts without a title.
   */
  sendWindowTitle: boolean;
  /** Playback volume 0..`MAX_VOLUME` of each user's screen audio. */
  screenVolumes: Record<string, number>;
  /** The camera's device id; empty for the system's default (on a phone, the side `cameraFacing` names). */
  cameraDevice: string;
  /** On a phone: towards oneself, or away. */
  cameraFacing: 'user' | 'environment';
  cameraRes: CameraRes;
  cameraFps: CameraFps;
  /** The button of the camera first shows its picture, and only a second one sends it. */
  cameraPreview: boolean;
  /** Photos lose the places they remember (GPS, camera) before they are uploaded. */
  stripLocation: boolean;
  /** Newest app version the desktop app already told about, per server address. */
  desktopNoticed: Record<string, string>;
  /** A theme's id (lib/themes.ts), or `system` to follow the system between Moss dark and light. */
  theme: string;
  /** An accent of one's own in place of the theme's; null = the theme's. */
  accent: Accent | null;
  /** A language's id (lib/i18n.svelte.ts), or `system` to follow the browser. */
  language: string;
}

const defaults: SettingsData = {
  inputDevice: '',
  outputDevice: '',
  echoCancellation: true,
  noiseSuppression: true,
  autoGainControl: true,
  mode: 'vad',
  gateThreshold: -45,
  gateHold: 300,
  pttKey: 'Backquote',
  pttElsewhere: false,
  desktopKeys: { mute: null, deafen: null },
  sounds: true,
  cueVolume: 0.6,
  faces: true,
  lessMotion: false,
  membersFolded: false,
  bannerFolded: false,
  dmsFolded: false,
  archiveFolded: true,
  formatsFolded: true,
  soundVolume: 0.6,
  notifications: false,
  push: false,
  notifyPreview: true,
  attention: { ...ATTENTION_DEFAULTS },
  notifyReactions: false,
  dnd: false,
  joinMuted: false,
  volumes: {},
  screenRes: '1080',
  screenFps: 30,
  screenGameFps: 60,
  screenHint: 'detail',
  screenMbit: 0,
  shareSound: null,
  sendWindowTitle: true,
  screenVolumes: {},
  cameraDevice: '',
  cameraFacing: 'user',
  cameraRes: '720',
  cameraFps: 30,
  cameraPreview: true,
  stripLocation: true,
  desktopNoticed: {},
  theme: 'system',
  accent: null,
  language: 'system',
};

const RES: Record<ScreenRes, { width: number; height: number } | null> = {
  '720': { width: 1280, height: 720 },
  '1080': { width: 1920, height: 1080 },
  '1440': { width: 2560, height: 1440 },
  source: null,
};

/** Upper bitrate in Mbit/s by resolution and frame rate, for text and code. */
const MBIT: Record<ScreenRes, Record<ScreenFps, number>> = {
  '720': { 15: 1.5, 30: 2.5, 60: 4 },
  '1080': { 15: 2.5, 30: 4, 60: 8 },
  '1440': { 15: 4, 30: 7, 60: 12 },
  source: { 15: 5, 30: 10, 60: 16 },
};
/** A game changes the whole picture with every frame; it gets half as much again. */
const MOTION_FACTOR = 1.5;
/** Kept free below what the server passes on: an encoder overshoots, and lost packets are sent twice. */
const SERVER_HEADROOM = 0.9;

/** How a camera is captured and sent. */
export interface CameraProfile {
  height: number;
  fps: CameraFps;
  maxBitrate: number;
}
/** Upper bitrate in Mbit/s of a camera, by resolution and frame rate: a face before a wall that stands still. */
const CAMERA_MBIT: Record<CameraRes, Record<CameraFps, number>> = {
  '360': { 15: 0.35, 30: 0.5 },
  '720': { 15: 1, 30: 1.5 },
  '1080': { 15: 1.7, 30: 2.5 },
};

export interface ScreenProfile {
  /** Target size, or null to send the source resolution. */
  size: { width: number; height: number } | null;
  fps: ScreenFps;
  maxBitrate: number;
  hint: ScreenHint;
}

function load(): SettingsData {
  const stored = loadJson<Partial<SettingsData>>(KEY, {});
  const data = { ...defaults, ...stored };
  // Whoever folded the member list while that was kept under its own key keeps it folded. The
  // old key goes once the settings are stored with what it said (`save`).
  if (stored.membersFolded === undefined && loadJson<unknown>(OLD_MEMBERS_KEY, true) === false) data.membersFolded = true;
  // The folded direct messages were stored as `dmFolded` before.
  if (stored.dmsFolded === undefined && (stored as { dmFolded?: unknown }).dmFolded === true) data.dmsFolded = true;
  // Before games had a frame rate of their own, a share that stays smooth used the one there was:
  // whoever picked it keeps it.
  if (stored.screenGameFps === undefined && stored.screenHint === 'motion' && stored.screenFps) {
    data.screenGameFps = stored.screenFps;
  }
  // A device id is handed to the browser as it is: anything else is the default.
  if (typeof data.inputDevice !== 'string') data.inputDevice = '';
  if (typeof data.outputDevice !== 'string') data.outputDevice = '';
  if (typeof data.cameraDevice !== 'string') data.cameraDevice = '';
  if (data.cameraFacing !== 'environment') data.cameraFacing = 'user';
  // Only a clear no lets the camera start unseen.
  data.cameraPreview = (stored.cameraPreview as unknown) !== false;
  const k = data.desktopKeys as Partial<SettingsData['desktopKeys']> | null;
  const key = (v: unknown) => (typeof v === 'string' && v ? v : null);
  data.desktopKeys = { mute: key(k?.mute), deafen: key(k?.deafen) };
  const noticed = data.desktopNoticed as Record<string, unknown> | null;
  data.desktopNoticed = Object.fromEntries(
    Object.entries(typeof noticed === 'object' && noticed ? noticed : {}).filter(
      ([, v]) => typeof v === 'string' && /^\d+\.\d+\.\d+$/.test(v),
    ),
  ) as Record<string, string>;
  data.attention = attentionPrefs(stored.attention);
  data.dnd = data.dnd === true;
  // Only a clear yes: it goes through someone else's service.
  data.push = data.push === true;
  // Only a clear yes: the key is then looked at while other programs are in front.
  data.pttElsewhere = data.pttElsewhere === true;
  const sound = data.shareSound as unknown;
  data.shareSound = Array.isArray(sound) ? sound.filter((n): n is string => typeof n === 'string').slice(0, 64) : null;
  // Only a clear no switches it off.
  data.sendWindowTitle = (stored.sendWindowTitle as unknown) !== false;
  // A theme this version does not have (a newer one was here before): the system decides.
  if (!THEMES.some((t) => t.id === data.theme)) data.theme = 'system';
  // An accent written by hand or by another version: brought onto the circle and into range, or none.
  data.accent = cleanAccent(data.accent);
  // The words are there before anything is drawn. A language this version does not have follows the system.
  i18n.use(data.language);
  data.language = i18n.choice;
  return data;
}

export class Settings {
  data = $state<SettingsData>(load());

  constructor() {
    // The push subscription is the browser's, not a tab's: switched off in one tab, another that
    // still had it on would subscribe again (lib/push.ts).
    globalThis.addEventListener?.('storage', (e) => {
      if (e.key !== KEY) return;
      const { push, notifications, dnd } = load();
      Object.assign(this.data, { push, notifications, dnd });
    });
  }

  save(): void {
    i18n.use(this.data.language);
    if (saveJson(KEY, $state.snapshot(this.data))) forgetJson(OLD_MEMBERS_KEY);
  }

  volumeOf(user: string): number {
    const v = this.data.volumes[user];
    return typeof v === 'number' ? Math.min(MAX_VOLUME, Math.max(0, v)) : 1;
  }

  screenVolumeOf(user: string): number {
    const v = this.data.screenVolumes[user];
    return typeof v === 'number' ? Math.min(MAX_VOLUME, Math.max(0, v)) : 1;
  }

  /** How our camera is captured and sent, below what the server passes on of one (`limits.camera_kbit`). */
  cameraProfile(serverKbit = CAMERA_KBIT_SERVER): CameraProfile {
    const d = this.data;
    const res: CameraRes = d.cameraRes in CAMERA_MBIT ? d.cameraRes : '720';
    const fps: CameraFps = d.cameraFps === 15 ? 15 : 30;
    const ceiling = (serverKbit > 0 ? serverKbit : CAMERA_KBIT_SERVER) * SERVER_HEADROOM * 1000;
    return { height: Number(res), fps, maxBitrate: Math.round(Math.min(CAMERA_MBIT[res][fps] * 1_000_000, ceiling)) };
  }

  /** What the server passes on of all sizes of one camera together, in bits a second. */
  cameraRoom(serverKbit = CAMERA_KBIT_SERVER): number {
    return Math.round((serverKbit > 0 ? serverKbit : CAMERA_KBIT_SERVER) * SERVER_HEADROOM * 1000);
  }

  /** The same of one share. */
  screenRoom(serverMbit = SCREEN_MBIT_SERVER): number {
    return Math.round((serverMbit > 0 ? serverMbit : SCREEN_MBIT_SERVER) * SERVER_HEADROOM * 1_000_000);
  }

  /**
   * How a screen is captured and sent. `serverMbit` is what the server passes on of one share;
   * the bitrate stays below it whatever was picked.
   */
  screenProfile(serverMbit = SCREEN_MBIT_SERVER): ScreenProfile {
    const d = this.data;
    const res = d.screenRes in RES ? d.screenRes : '1080';
    const hint: ScreenHint = d.screenHint === 'motion' ? 'motion' : 'detail';
    const asked = hint === 'motion' ? d.screenGameFps : d.screenFps;
    const fps: ScreenFps = asked === 15 || asked === 60 ? asked : 30;
    const picked = (SCREEN_MBIT as readonly number[]).includes(d.screenMbit) ? d.screenMbit : 0;
    const mbit = picked || MBIT[res][fps] * (hint === 'motion' ? MOTION_FACTOR : 1);
    const ceiling = (serverMbit > 0 ? serverMbit : SCREEN_MBIT_SERVER) * SERVER_HEADROOM;
    return { size: RES[res], fps, maxBitrate: Math.round(Math.min(mbit, ceiling) * 1_000_000), hint };
  }
}

export function keyLabel(code: string): string {
  if (code.startsWith('Key')) return code.slice(3);
  if (code.startsWith('Digit')) return code.slice(5);
  const map: Record<string, Key | '`'> = {
    Backquote: '`',
    Space: 'settings.keyName.space',
    ControlLeft: 'settings.keyName.leftCtrl',
    ControlRight: 'settings.keyName.rightCtrl',
    ShiftLeft: 'settings.keyName.leftShift',
    ShiftRight: 'settings.keyName.rightShift',
    AltLeft: 'settings.keyName.leftAlt',
    AltRight: 'settings.keyName.rightAlt',
    CapsLock: 'settings.keyName.capsLock',
  };
  const name = map[code];
  if (name === undefined) return code;
  return name === '`' ? name : t(name);
}
