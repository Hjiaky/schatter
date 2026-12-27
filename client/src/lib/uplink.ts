// Whether our line carries the small sizes of a picture beside the large one (feature `simulcast`).
// The rule is in layers.ts; here is what the browser says of the line, read every other second for
// as long as anyone looks at more than one size.
import { type Layer, needed, newRoom, nextRoom, type Picture, sentLayers } from './layers';

const LOOK_EVERY_MS = 2000;

interface Sent {
  layers: readonly Layer[];
  wanted: readonly Layer[];
  of: { side: number; most: number; room: number };
}

export class Uplink {
  private room = newRoom();
  private sender: RTCRtpSender | null = null;
  private sent: Sent = { layers: [], wanted: [], of: { side: 0, most: 0, room: 0 } };
  private timer: ReturnType<typeof setInterval> | null = null;
  /** Pictures made so far, by size, when it was last looked at. */
  private made: Map<string, number> | null = null;

  constructor(
    private kind: Picture,
    /** The answer is another one now: what is sent has to follow. */
    private changed: () => void,
  ) {}

  /** Of the sizes anyone looks at, those to make now. */
  async carried(sender: RTCRtpSender, sent: Sent): Promise<readonly Layer[]> {
    const sizes = sentLayers(sent.layers, sent.wanted);
    const several = sizes.length > 1 && sizes.includes('h');
    const was = this.sender === sender && this.timer !== null;
    if (this.sender !== sender) this.room = newRoom();
    this.sender = sender;
    this.sent = sent;
    if (!several) {
      this.rest();
      return sent.wanted;
    }
    // Looked at before the small one starts, which is what would push the large one out.
    if (!was) await this.look();
    if (this.sender === sender) this.timer ??= setInterval(() => void this.watch(), LOOK_EVERY_MS);
    return this.room.small ? sent.wanted : ['h'];
  }

  /** Nothing is sent any more. */
  stop(): void {
    this.rest();
    this.sender = null;
  }

  private rest(): void {
    if (this.timer) clearInterval(this.timer);
    this.timer = null;
    this.made = null;
  }

  private async watch(): Promise<void> {
    const before = this.room.small;
    await this.look();
    if (this.timer && this.room.small !== before) this.changed();
  }

  private async look(): Promise<void> {
    const { sender } = this;
    const report = await sender?.getStats().catch(() => null);
    if (!report || sender !== this.sender) return;
    let estimate: number | null = null;
    const made = new Map<string, number>();
    report.forEach((s) => {
      if (s.type === 'candidate-pair' && typeof s.availableOutgoingBitrate === 'number') estimate = Math.max(estimate ?? 0, s.availableOutgoingBitrate);
      else if (s.type === 'outbound-rtp' && typeof s.rid === 'string') made.set(s.rid, Number(s.framesEncoded) || 0);
    });
    const { layers, wanted, of } = this.sent;
    const sent = sentLayers(layers, wanted);
    const { made: before } = this;
    const more = (l: Layer) => (made.get(l) ?? 0) - (before?.get(l) ?? made.get(l) ?? 0);
    // Several pictures of a small one, and none of the large one.
    const starved = this.room.small && sent.includes('h') && more('h') === 0 && sent.some((l) => l !== 'h' && more(l) >= 5);
    this.made = made;
    this.room = nextRoom(this.room, performance.now(), { need: needed(this.kind, sent, of), estimate, starved });
  }
}
