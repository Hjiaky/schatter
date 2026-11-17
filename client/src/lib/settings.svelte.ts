import { type Accent, THEMES } from './themes';
import { loadJson, saveJson } from './util';

const KEY = 'schatter.settings';

/** `vad`: only while speaking. `open`: always. `ptt`: only while the key is held. */
export type VoiceMode = 'vad' | 'open' | 'ptt';
/** Range of the gate threshold in dBFS; the level meter uses the same scale. */
export const GATE_MIN_DB = -70;
export const GATE_MAX_DB = -10;
/** A voice can be turned up to twice its level. */
export const MAX_VOLUME = 2;
export type ScreenRes = '720' | '1080' | '1440' | 'source';
export type ScreenFps = 15 | 30 | 60;
/** `detail` keeps text sharp, `motion` keeps movement smooth. */
export type ScreenHint = 'detail' | 'motion';

export interface SettingsData {
  inputDevice: string;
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
  /** Electron accelerators ("Control+Alt+M") that work outside the window in the desktop app; null = none. */
  desktopKeys: { mute: string | null; deafen: string | null };
  sounds: boolean;
  /** People without a picture get a small face that talks, instead of their initials. */
  faces: boolean;
  /** The server's picture above the channel list is folded away. */
  bannerFolded: boolean;
  /** Loudness 0..1 of what the soundboard plays, for us and for the others. */
  soundVolume: number;
  /** Show system notifications for new messages while the window is away. */
  notifications: boolean;
  /** Per-user playback volume 0..1, keyed by user id. */
  volumes: Record<string, number>;
  screenRes: ScreenRes;
  screenFps: ScreenFps;
  screenHint: ScreenHint;
  /** Playback volume 0..1 of each user's screen audio. */
  screenVolumes: Record<string, number>;
  /** Photos lose the places they remember (GPS, camera) before they are uploaded. */
  stripLocation: boolean;
  /** Newest app version the desktop app already told about, per server address. */
  desktopNoticed: Record<string, string>;
  /** A theme's id (lib/themes.ts), or `system` to follow the system between Moss dark and light. */
  theme: string;
  /** An accent of one's own in place of the theme's; null = the theme's. */
  accent: Accent | null;
}

const defaults: SettingsData = {
  inputDevice: '',
  echoCancellation: true,
  noiseSuppression: true,
  autoGainControl: true,
  mode: 'vad',
  gateThreshold: -45,
  gateHold: 300,
  pttKey: 'Backquote',
  desktopKeys: { mute: null, deafen: null },
  sounds: true,
  faces: true,
  bannerFolded: false,
  soundVolume: 0.6,
  notifications: false,
  volumes: {},
  screenRes: '1080',
  screenFps: 30,
  screenHint: 'detail',
  screenVolumes: {},
  stripLocation: true,
  desktopNoticed: {},
  theme: 'system',
  accent: null,
};

const RES: Record<ScreenRes, { width: number; height: number } | null> = {
  '720': { width: 1280, height: 720 },
  '1080': { width: 1920, height: 1080 },
  '1440': { width: 2560, height: 1440 },
  source: null,
};

/** Upper bitrate in Mbit/s by resolution and frame rate. */
const MBIT: Record<ScreenRes, Record<ScreenFps, number>> = {
  '720': { 15: 1.5, 30: 2.5, 60: 4 },
  '1080': { 15: 2.5, 30: 4, 60: 8 },
  '1440': { 15: 4, 30: 7, 60: 12 },
  source: { 15: 5, 30: 10, 60: 16 },
};

export interface ScreenProfile {
  /** Target size, or null to send the source resolution. */
  size: { width: number; height: number } | null;
  fps: ScreenFps;
  maxBitrate: number;
  hint: ScreenHint;
}

function load(): SettingsData {
  const data = { ...defaults, ...loadJson<Partial<SettingsData>>(KEY, {}) };
  const k = data.desktopKeys as Partial<SettingsData['desktopKeys']> | null;
  const key = (v: unknown) => (typeof v === 'string' && v ? v : null);
  data.desktopKeys = { mute: key(k?.mute), deafen: key(k?.deafen) };
  const noticed = data.desktopNoticed as Record<string, unknown> | null;
  data.desktopNoticed = Object.fromEntries(
    Object.entries(typeof noticed === 'object' && noticed ? noticed : {}).filter(
      ([, v]) => typeof v === 'string' && /^\d+\.\d+\.\d+$/.test(v),
    ),
  ) as Record<string, string>;
  // A theme this version does not have (a newer one was here before): the system decides.
  if (!THEMES.some((t) => t.id === data.theme)) data.theme = 'system';
  const a = data.accent as Partial<Accent> | null;
  data.accent =
    a && typeof a === 'object' && Number.isFinite(a.hue) && Number.isFinite(a.chroma)
      ? { hue: Number(a.hue), chroma: Number(a.chroma) }
      : null;
  return data;
}

export class Settings {
  data = $state<SettingsData>(load());

  save(): void {
    saveJson(KEY, $state.snapshot(this.data));
  }

  volumeOf(user: string): number {
    const v = this.data.volumes[user];
    return typeof v === 'number' ? Math.min(MAX_VOLUME, Math.max(0, v)) : 1;
  }

  screenVolumeOf(user: string): number {
    const v = this.data.screenVolumes[user];
    return typeof v === 'number' ? Math.min(1, Math.max(0, v)) : 1;
  }

  get screenProfile(): ScreenProfile {
    const res = this.data.screenRes in RES ? this.data.screenRes : '1080';
    const fps: ScreenFps = this.data.screenFps === 15 || this.data.screenFps === 60 ? this.data.screenFps : 30;
    return {
      size: RES[res],
      fps,
      maxBitrate: Math.round(MBIT[res][fps] * 1_000_000),
      hint: this.data.screenHint === 'motion' ? 'motion' : 'detail',
    };
  }
}

export function keyLabel(code: string): string {
  if (code.startsWith('Key')) return code.slice(3);
  if (code.startsWith('Digit')) return code.slice(5);
  const map: Record<string, string> = {
    Backquote: '`',
    Space: 'Space',
    ControlLeft: 'Left Ctrl',
    ControlRight: 'Right Ctrl',
    ShiftLeft: 'Left Shift',
    ShiftRight: 'Right Shift',
    AltLeft: 'Left Alt',
    AltRight: 'Right Alt',
    CapsLock: 'Caps Lock',
  };
  return map[code] ?? code;
}
