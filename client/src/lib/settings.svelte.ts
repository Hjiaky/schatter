import { loadJson, saveJson } from './util';

const KEY = 'schatter.settings';

export type VoiceMode = 'vad' | 'ptt';

export interface SettingsData {
  inputDevice: string;
  echoCancellation: boolean;
  noiseSuppression: boolean;
  autoGainControl: boolean;
  mode: VoiceMode;
  /** KeyboardEvent.code of the push-to-talk key. */
  pttKey: string;
  sounds: boolean;
  /** Per-user playback volume 0..1, keyed by user id. */
  volumes: Record<string, number>;
}

const defaults: SettingsData = {
  inputDevice: '',
  echoCancellation: true,
  noiseSuppression: true,
  autoGainControl: true,
  mode: 'vad',
  pttKey: 'Backquote',
  sounds: true,
  volumes: {},
};

export class Settings {
  data = $state<SettingsData>({ ...defaults, ...loadJson<Partial<SettingsData>>(KEY, {}) });

  save(): void {
    saveJson(KEY, $state.snapshot(this.data));
  }

  volumeOf(user: string): number {
    const v = this.data.volumes[user];
    return typeof v === 'number' ? Math.min(1, Math.max(0, v)) : 1;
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
