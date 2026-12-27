// The one place a scene of the collection gets its loudspeaker from (CaseOpening.svelte,
// Crucible.svelte). A browser lets a page make a sound only from a press, so it is asked for
// from there, before there is anything to hear.
import { app } from './app.svelte';
import { playOn } from './devices';

/** Longer than anything a scene plays: after so long without a press the loudspeaker is put to rest. */
const REST_MS = 20_000;

export class Speaker {
  private ctx: AudioContext | undefined;
  private rest: ReturnType<typeof setTimeout> | undefined;

  /** How loud, by the person's own settings; 0 for not at all. */
  get volume(): number {
    return app.settings.data.sounds ? app.settings.data.cueVolume : 0;
  }

  /** Called from a press. */
  prime(): void {
    if (this.volume <= 0) return;
    try {
      this.ctx ??= new AudioContext();
      // On the speakers chosen now, which may not be those of the last time.
      void playOn(this.ctx, app.settings.data.outputDevice);
      void this.ctx.resume();
      clearTimeout(this.rest);
      this.rest = setTimeout(() => void this.ctx?.suspend().catch(() => {}), REST_MS);
    } catch {
      // No sound here; the picture is the whole of it.
    }
  }

  /** Lays a sound onto it, where there is one to be heard; a sound that cannot be made is left out. */
  play<T>(lay: (ctx: AudioContext, volume: number) => T): T | undefined {
    if (!this.ctx || this.volume <= 0) return undefined;
    try {
      return lay(this.ctx, this.volume);
    } catch {
      return undefined;
    }
  }

  close(): void {
    clearTimeout(this.rest);
    void this.ctx?.close().catch(() => {});
    this.ctx = undefined;
  }
}
