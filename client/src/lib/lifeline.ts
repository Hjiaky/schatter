// How long ago a call was last known to be up, by the clock on the wall.
//
// A call is joined again by itself when the connection comes back, and with it the microphone goes
// on. That is right after a moment in a tunnel, and wrong for a laptop that was closed in a call and
// is opened the next day. The core has the same for the other clients (`core/src/lifeline.rs`).

/** How long after the last sign of life a call is still joined again without anybody asking for it. */
export const AWAY_MS = 120_000;
/** How often it is looked at: at least twice in `AWAY_MS`, also where a page in the background is slowed down. */
export const LIFE_EVERY_MS = 5000;

/** Told every now and then whether the call is up. All times are those of `Date.now()`. */
export class Lifeline {
  private alive: number;
  private seen: number;
  /**
   * Since when what looks like a call that is up is not believed: nobody looked for longer than
   * `AWAY_MS`, so the machine slept, and the connection only has not noticed yet that it is gone.
   */
  private doubted: number | null = null;

  /** Someone joins a call. */
  constructor(now: number) {
    this.alive = this.seen = now;
  }

  /** `up`: the call and the connection to its server are there. */
  tick(now: number, up: boolean): void {
    if (now - this.seen > AWAY_MS) this.doubted = now;
    else if (now < this.seen) {
      // The clock was set back: nothing is known of before.
      this.alive = Math.min(this.alive, now);
      this.doubted = null;
    }
    this.seen = now;
    // A connection still up that long after is one: then it was the clock that jumped, not the
    // machine that slept.
    if (up && (this.doubted === null || now - this.doubted > AWAY_MS)) {
      this.alive = now;
      this.doubted = null;
    }
  }

  /** Whether the call has been away for too long to be joined again without asking. */
  gone(now: number): boolean {
    return now - this.alive > AWAY_MS;
  }
}
