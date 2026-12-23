/**
 * The microphone and the speakers chosen in the settings, against what the system lists.
 * The empty id is the system's default, which needs no choosing and is always there.
 */

/** What `enumerateDevices` says of a device, as far as it matters here. */
export interface Device {
  kind: string;
  deviceId: string;
  label: string;
}

/**
 * The devices of `kind` one can pick. Without an id the browser hides them until the microphone
 * is allowed; its own `default` entry is what "system default" already stands for.
 */
export function choosable<D extends Device>(list: readonly D[], kind: MediaDeviceKind): D[] {
  return list.filter((d) => d.kind === kind && d.deviceId !== '' && d.deviceId !== 'default');
}

/** Whether the chosen device is plugged in (the default always is). */
export function listed(chosen: string, list: readonly Device[], kind: MediaDeviceKind): boolean {
  return !chosen || list.some((d) => d.kind === kind && d.deviceId === chosen);
}

/**
 * Whether the chosen device was plugged in again: missing from the list before, there now, and
 * not what runs. Only that change counts, so that a device the browser lists and will not open
 * is tried once and not at every later change of the list.
 */
export function cameBack(
  chosen: string,
  running: string,
  before: readonly Device[],
  now: readonly Device[],
  kind: MediaDeviceKind,
): boolean {
  return !!chosen && chosen !== running && !listed(chosen, before, kind) && listed(chosen, now, kind);
}

/** An element or an audio context that can be told where to play. */
interface Sink {
  sinkId?: unknown;
  setSinkId?: (id: string) => Promise<void>;
}

/**
 * The browser can send what a page plays to a chosen device: Chromium and the desktop app can,
 * Firefox only with a pref, Safari not at all.
 */
export function canChooseOutput(): boolean {
  return typeof HTMLMediaElement !== 'undefined' && typeof (HTMLMediaElement.prototype as Sink).setSinkId === 'function';
}

/**
 * Plays `target` on the device `id`. A device that is gone, or one the page may not use, plays
 * on the default instead; no error is shown and nothing is retried until asked again.
 * `again` asks even where the target is set to it already: a device that was unplugged and
 * comes back is not taken up again by itself.
 */
export async function playOn(target: object, id: string, again = false): Promise<void> {
  const sink = target as Sink;
  if (typeof sink.setSinkId !== 'function') return;
  // An audio context names its default `''` like an element does; another sort of sink (an
  // object for "none") is not ours, and is set over.
  if (sink.sinkId === id && !(again && id)) return;
  try {
    if (again && id && sink.sinkId === id) await sink.setSinkId('');
    await sink.setSinkId(id);
  } catch {
    try {
      if (sink.sinkId !== '') await sink.setSinkId('');
    } catch {
      /* it keeps playing where it did */
    }
  }
}

/** For an `<audio>` or `<video>` (`use:speakers={id}`): it plays on the chosen speakers, and follows a change of them. */
export function speakers(el: HTMLMediaElement, id: string): { update: (next: string) => void } {
  void playOn(el, id);
  return { update: (next) => void playOn(el, next) };
}
