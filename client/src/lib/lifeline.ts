// How long ago a call was last known to be up, by the clock on the wall.
//
// A call is joined again by itself when the connection comes back, and with it the microphone goes
// on. That is right after a moment in a tunnel, and wrong for a laptop that was closed in a call and
// is opened the next day. The core has the same for the other clients (`core/src/lifeline.rs`).

/** How long after the last sign of life a call is still joined again without anybody asking for it. */
export const AWAY_MS = 120_000;
/** How often it is looked at. */
export const LIFE_EVERY_MS = 5000;
/** Nobody looked for longer than this: the machine slept. (A page in the background is let look once a minute at times.) */
const SLEPT_MS = 75_000;

/** Told every now and then whether the call is up. All times are those of `Date.now()`. */
export class Lifeline {
  private alive: number;
  private seen: number;
  /**
   * Since when what looks like a call that is up is not believed: the machine slept, and the
   * connection may only not have noticed yet that it is gone.
   */
  private doubted: number | null = null;

  /** Someone joins a call. */
  constructor(now: number) {
    this.alive = this.seen = now;
  }

  /** `up`: the call and the connection to its server are there. */
  tick(now: number, up: boolean): void {
    if (now - this.seen > SLEPT_MS) this.doubted = now;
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

/** How many of its own calls a client knows by name: the server may still hold one from before the last few joins. */
const KNOWN = 8;

/** What the server said of our own calls as it let us in: `ready.call`, and the channel it lists us in. */
export interface HeldCall {
  /** The server gives calls names (feature `call`). */
  named: boolean;
  call: string | null;
  channel: string | null;
}

/**
 * What we told servers of the calls we joined, to tell a call of our own the server still holds from
 * one on another device. The core has the same (`OwnCalls`).
 */
export class OwnCalls {
  /**
   * What they were called, the newest first, over every join there was: a way that is gone unnoticed
   * takes a leaving along with it, and the server holds the call from before.
   */
  private names: string[] = [];
  /** How many of those are of the stay there is now: joined since a person last pressed something. */
  private stay = 0;
  /** The channels they were for, the newest last, from the last join that a server is known to have taken on. */
  private channels: string[] = [];
  /** A person wants to be in a call, and no join was sent for it yet. */
  private asked = false;

  /** A person joins: whatever call they are in is to end for this one. */
  byHand(): void {
    this.stay = 0;
    this.asked = true;
  }

  /** A join called `name` (null: without one) for `channel` is sent. */
  sent(name: string | null, channel: string): void {
    this.asked = false;
    this.stay = Math.min(this.stay + 1, KNOWN);
    this.names = [name ?? '', ...this.names].slice(0, KNOWN);
    this.channels = [...this.channels, channel].slice(-KNOWN);
  }

  /** The server took the last join: it holds none from before it. */
  taken(): void {
    this.channels = this.channels.slice(-1);
  }

  /** Whether `name` is a call of the stay there is now, made anew or not. */
  ofThisStay(name: string): boolean {
    return name !== '' && this.names.slice(0, this.stay).includes(name);
  }

  /**
   * Whether we are in a call on another device, which coming back here would end. What is left of our
   * own calls, until the server notices, is none. A server that does not give calls names cannot tell
   * the two apart; there it is one if it is in a channel we were not in here. Nor does it matter once a
   * person asked to be in the call here.
   */
  elsewhere(held: HeldCall): boolean {
    if (this.asked) return false;
    if (!held.named) return held.channel !== null && !this.channels.includes(held.channel);
    return held.call === null ? held.channel !== null : held.call === '' || !this.names.includes(held.call);
  }
}
