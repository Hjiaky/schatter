import type { ServerConn } from './server.svelte';
import { type Choice, type Layer, LAYERS, type Line, layerFor, layerToAsk, newLine, type Picture, readLine } from './layers';

/** How often is measured what the line carries, and looked at why a picture is small. */
const MEASURE_EVERY_MS = 2000;
/** A tile that changes its size is waited for until it stands. */
const STANDS_MS = 400;
/** For how long a size that was asked for may be on its way before we say that it does not come. */
const COMES_WITHIN_MS = 5000;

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
  /** key -> why a picture is smaller than its place: our line, or that of who sends it. */
  why = $state<Record<string, 'line' | 'sender'>>({});

  private call: SizesCall;
  private line: Line = newLine();
  private fits = new Map<string, Layer>();
  private asked = new Map<string, { layer: Layer; at: number }>();
  private waits = new Map<string, ReturnType<typeof setTimeout>>();
  private timer: ReturnType<typeof setInterval> | null = null;
  private before: { lost: number; got: number } | null = null;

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

  /** The server would not hear of another size just now: it is asked for again a little later. */
  refused(kind: Picture, user: string): void {
    const asked = this.asked.get(keyOf(kind, user));
    const shown = this.shown[keyOf(kind, user)];
    if (asked && shown) this.asked.set(keyOf(kind, user), { layer: shown.layer, at: asked.at });
  }

  /** Not watched any more. What was chosen for it stays. */
  forget(kind: Picture, user: string): void {
    const key = keyOf(kind, user);
    clearTimeout(this.waits.get(key));
    this.waits.delete(key);
    this.fits.delete(key);
    this.asked.delete(key);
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
    this.shown = {};
    this.why = {};
    this.line = newLine();
    this.rest();
  }

  private rest(): void {
    if (this.timer) clearInterval(this.timer);
    this.timer = null;
    this.before = null;
  }

  private wish(kind: Picture, key: string): Layer {
    return layerToAsk(kind, this.choices[key] ?? 'auto', this.fits.get(key) ?? 'h', this.line.most);
  }

  private ask(kind: Picture, user: string): void {
    const { conn } = this.call;
    const key = keyOf(kind, user);
    if (!conn || !this.on || !this.call.watches(kind, user)) return;
    const layer = this.wish(kind, key);
    if (this.asked.get(key)?.layer === layer) return;
    if (conn.send({ t: 'watch', user, kind, on: true, layer })) this.asked.set(key, { layer, at: Date.now() });
  }

  private async measure(): Promise<void> {
    const report = await this.call.stats().catch(() => null);
    // Left meanwhile.
    if (!report || !this.timer) return;
    let [lost, got] = [0, 0];
    let rtt: number | null = null;
    report.forEach((s) => {
      if (s.type === 'inbound-rtp') {
        lost += Math.max(0, Number(s.packetsLost) || 0);
        got += Number(s.packetsReceived) || 0;
      } else if (s.type === 'candidate-pair' && s.nominated && typeof s.currentRoundTripTime === 'number') {
        rtt = s.currentRoundTripTime * 1000;
      }
    });
    const { before } = this;
    this.before = { lost, got };
    const [missed, came] = before ? [lost - before.lost, got - before.got] : [0, 0];
    // Of a few packets one that is missing says nothing.
    const part = came + missed >= 20 && missed >= 0 && came >= 0 ? missed / (came + missed) : null;
    this.line = readLine(this.line, performance.now(), part, rtt);
    for (const { kind, user } of this.call.watched) this.ask(kind, user);
    this.explain();
  }

  /** Where a picture is smaller than its place has use for, says whose doing that is. */
  private explain(): void {
    for (const { kind, user } of this.call.watched) {
      const key = keyOf(kind, user);
      const why = this.reason(kind, key);
      if (why) this.why[key] = why;
      else delete this.why[key];
    }
  }

  private reason(kind: Picture, key: string): 'line' | 'sender' | null {
    const shown = this.shown[key];
    const choice = this.choices[key] ?? 'auto';
    if (!shown || shown.layers.length < 2 || choice === 'small') return null;
    const rank = (l: Layer) => LAYERS.indexOf(l);
    const fits = choice === 'large' ? 'h' : (this.fits.get(key) ?? 'h');
    // What there is of that size: it, or the next larger.
    const due = shown.layers.find((l) => rank(l) >= rank(fits)) ?? shown.layer;
    if (rank(shown.layer) >= rank(due)) return null;
    const asked = this.asked.get(key);
    if (choice === 'auto' && asked && rank(asked.layer) < rank(fits)) return 'line';
    return asked && Date.now() - asked.at >= COMES_WITHIN_MS ? 'sender' : null;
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
