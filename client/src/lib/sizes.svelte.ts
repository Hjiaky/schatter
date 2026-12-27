import type { ServerConn } from './server.svelte';
import { type Choice, type Layer, type Line, layerFor, layerToAsk, newLine, nextRefused, type Picture, readLine, type Refused, type Why, whyNot } from './layers';

/** How often is measured what the line carries, and looked at why a picture is small: as often as the server says what it lost. */
const MEASURE_EVERY_MS = 1000;
/** A tile that changes its size is waited for until it stands. */
const STANDS_MS = 400;

/** What this needs of the call it is in (`Voice`). */
export interface SizesCall {
  readonly conn: ServerConn | null;
  /** Whether we watch that picture of theirs, and how many we watch of each kind. */
  watches(kind: Picture, user: string): boolean;
  readonly watched: { kind: Picture; user: string }[];
  /** What the connection measured, where there is one. */
  stats(): Promise<RTCStatsReport | null>;
}

const keyOf = (kind: Picture, user: string) => `${kind}:${user}`;

/**
 * In which size each picture we watch is sent to us (feature `simulcast`): as large as its place
 * has use for, as small as our line needs, or as was chosen; and what the server says came of it.
 */
export class Sizes {
  /** key -> the size we are sent, and those there are. Nothing for a picture that comes in one. */
  shown = $state<Record<string, { layer: Layer; layers: Layer[] }>>({});
  /** key -> what was chosen, kept while the page is open. */
  choices = $state<Record<string, Choice>>({});
  /** key -> why a picture is not in the size that was wished for. */
  why = $state<Record<string, Why>>({});

  private call: SizesCall;
  private line: Line = newLine();
  private fits = new Map<string, Layer>();
  private asked = new Map<string, { layer: Layer; at: number }>();
  /**
   * Another size was refused, and is asked for again after a while (`pending`). Until then it is not
   * known which one the server holds to, as it does not say which of several requests it refused.
   */
  private refusals = new Map<string, Refused & { pending: boolean }>();
  private waits = new Map<string, ReturnType<typeof setTimeout>>();
  private timer: ReturnType<typeof setInterval> | null = null;
  /** Of the packets sent to us, which part the server says was lost; and the least and the most it said since we last looked. */
  private lost = 0;
  private lostLeast = 0;
  private lostMost = 0;

  constructor(call: SizesCall) {
    this.call = call;
  }

  private get on(): boolean {
    return !!this.call.conn?.has('simulcast');
  }

  choice(kind: Picture, user: string): Choice {
    return this.choices[keyOf(kind, user)] ?? 'auto';
  }

  /** Whether there is anything to choose. */
  several(kind: Picture, user: string): boolean {
    return (this.shown[keyOf(kind, user)]?.layers.length ?? 0) > 1;
  }

  choose(kind: Picture, user: string, choice: Choice): void {
    const key = keyOf(kind, user);
    if (choice === 'auto') delete this.choices[key];
    else this.choices[key] = choice;
    this.ask(kind, user);
    this.explain();
  }

  /** The size to ask for as we begin to watch; undefined for a server that knows of none. */
  first(kind: Picture, user: string): Layer | undefined {
    if (!this.on) return undefined;
    const key = keyOf(kind, user);
    // Its tile is laid out only after this: guessed until then, as the stage will lay it out.
    if (!this.fits.has(key)) this.fits.set(key, kind === 'screen' ? 'h' : this.guess());
    const layer = this.wish(kind, key);
    this.asked.set(key, { layer, at: Date.now() });
    this.timer ??= setInterval(() => void this.measure(), MEASURE_EVERY_MS);
    return layer;
  }

  private guess(): Layer {
    const { watched } = this.call;
    if (watched.some((w) => w.kind === 'screen')) return 'l';
    return watched.length <= 1 ? 'h' : watched.length <= 4 ? 'm' : 'l';
  }

  /** The tile of a picture is `height` pixels of the screen high. */
  placed(kind: Picture, user: string, height: number): void {
    const key = keyOf(kind, user);
    if (!(height > 0) || !this.call.watches(kind, user)) return;
    const fits = layerFor(kind, height, this.fits.get(key));
    if (fits === this.fits.get(key)) return;
    this.fits.set(key, fits);
    clearTimeout(this.waits.get(key));
    this.waits.set(
      key,
      setTimeout(() => {
        this.waits.delete(key);
        this.ask(kind, user);
        this.explain();
      }, STANDS_MS),
    );
  }

  /** The server says what we are sent now. */
  onShown(kind: Picture, user: string, layer: Layer, layers: Layer[]): void {
    if (!this.call.watches(kind, user)) return;
    this.shown[keyOf(kind, user)] = { layer, layers };
    this.explain();
  }

  /**
   * The server says how many of a hundred packets it sent us were lost on the way (`line`). A browser
   * says that only of each stream, where what was lost on the way from someone else to the server is
   * missing just the same: that would make their line ours.
   */
  onLine(lost: number): void {
    this.lost = lost / 100;
    this.lostLeast = Math.min(this.lostLeast, this.lost);
    this.lostMost = Math.max(this.lostMost, this.lost);
  }

  /**
   * The server would not hear of another size just now: it is asked for again a little later, whether
   * it already said what we are sent or not.
   */
  refused(kind: Picture, user: string): void {
    const key = keyOf(kind, user);
    const last = this.refusals.get(key);
    // Asked for before the last refusal came, and refused with it.
    if (!this.asked.has(key) || last?.pending) return;
    this.refusals.set(key, { ...nextRefused(last, Date.now()), pending: true });
    this.explain();
  }

  /** Not watched any more. What was chosen for it stays. */
  forget(kind: Picture, user: string): void {
    const key = keyOf(kind, user);
    clearTimeout(this.waits.get(key));
    this.waits.delete(key);
    this.fits.delete(key);
    this.asked.delete(key);
    this.refusals.delete(key);
    delete this.shown[key];
    delete this.why[key];
    if (!this.asked.size) this.rest();
  }

  /** The connection is over. */
  release(): void {
    for (const wait of this.waits.values()) clearTimeout(wait);
    this.waits.clear();
    this.fits.clear();
    this.asked.clear();
    this.refusals.clear();
    this.shown = {};
    this.why = {};
    this.line = newLine();
    this.rest();
  }

  private rest(): void {
    if (this.timer) clearInterval(this.timer);
    this.timer = null;
    this.lost = this.lostLeast = this.lostMost = 0;
  }

  private wish(kind: Picture, key: string): Layer {
    return layerToAsk(kind, this.choices[key] ?? 'auto', this.fits.get(key) ?? 'h', this.line.most);
  }

  private ask(kind: Picture, user: string): void {
    const { conn } = this.call;
    const key = keyOf(kind, user);
    if (!conn || !this.on || !this.call.watches(kind, user)) return;
    const layer = this.wish(kind, key);
    const refused = this.refusals.get(key);
    if (refused?.pending ? Date.now() - refused.at < refused.wait : this.asked.get(key)?.layer === layer) return;
    if (!conn.send({ t: 'watch', user, kind, on: true, layer })) return;
    this.asked.set(key, { layer, at: Date.now() });
    if (refused) refused.pending = false;
  }

  private async measure(): Promise<void> {
    const report = await this.call.stats().catch(() => null);
    // Left meanwhile.
    if (!report || !this.timer) return;
    let rtt: number | null = null;
    report.forEach((s) => {
      if (s.type === 'candidate-pair' && s.nominated && typeof s.currentRoundTripTime === 'number') rtt = s.currentRoundTripTime * 1000;
    });
    // One bad second is no line that is short, and one good one between two bad ones no line that is
    // fine: either has to be so for all of the time.
    this.line = readLine(this.line, performance.now(), this.lostLeast, rtt, this.lostMost);
    this.lostLeast = this.lostMost = this.lost;
    for (const { kind, user } of this.call.watched) this.ask(kind, user);
    this.explain();
  }

  /** Where a picture is not in the size that was wished for, says whose doing that is. */
  private explain(): void {
    for (const { kind, user } of this.call.watched) {
      const key = keyOf(kind, user);
      const why = this.reason(kind, key);
      if (why) this.why[key] = why;
      else delete this.why[key];
    }
  }

  private reason(kind: Picture, key: string): Why | null {
    const shown = this.shown[key];
    // Of what the server would not hear of nobody's line is to blame.
    if (!shown || this.refusals.get(key)?.pending) return null;
    const asked = this.asked.get(key);
    const fits = this.fits.get(key) ?? 'h';
    return whyNot({ shown: shown.layer, layers: shown.layers, choice: this.choice(kind, key.slice(kind.length + 1)), fits, asked: asked?.layer ?? fits, since: asked ? Date.now() - asked.at : 0 });
  }
}

/** Says how high the picture in a video element is drawn, as long as it is there. */
export function measured(el: HTMLVideoElement, of: { sizes: Sizes; kind: Picture; user: string }): { destroy: () => void } {
  const look = () => {
    const { clientWidth: w, clientHeight: h, videoWidth, videoHeight } = el;
    // Before the first picture there is no telling its shape; and it may be drawn smaller than its element.
    const wide = videoWidth ? (w * videoHeight) / videoWidth : (w * 9) / 16;
    of.sizes.placed(of.kind, of.user, (videoWidth ? Math.min(h, wide) : wide) * (el.ownerDocument.defaultView?.devicePixelRatio ?? 1));
  };
  const watch = new ResizeObserver(look);
  watch.observe(el);
  el.addEventListener('resize', look);
  return {
    destroy: () => {
      watch.disconnect();
      el.removeEventListener('resize', look);
    },
  };
}
