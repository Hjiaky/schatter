// What the browser measured of the pictures we send and watch, kept in memory as lines of text, for
// whoever looks into a stream that runs badly: saved to a file by hand (settings, screen sharing),
// told to nobody by itself. The native client keeps the same (`native/src/streamlog.rs`).

/** About an hour with one picture; the oldest go first. */
const MOST_LINES = 2000;
const MOST_CHARS = 400;

type Stat = Record<string, unknown> & { id: string; type: string; timestamp: number };

/** Counted from the start of a stream: what was added since the last look is written. */
const IN_ADDED = { received: 'framesReceived', decoded: 'framesDecoded', dropped: 'framesDropped', key: 'keyFramesDecoded', freezes: 'freezeCount', frozen_s: 'totalFreezesDuration', packets: 'packetsReceived', lost: 'packetsLost', nack: 'nackCount', pli: 'pliCount' };
const OUT_ADDED = { encoded: 'framesEncoded', key: 'keyFramesEncoded', packets: 'packetsSent', resent: 'retransmittedPacketsSent', nack: 'nackCount', pli: 'pliCount' };
const num = (v: unknown): number | null => (typeof v === 'number' && Number.isFinite(v) ? v : null);
const short = (n: number) => String(Math.round(n * 100) / 100);

export class StreamLog {
  private lines: string[] = [];
  private before = new Map<string, Stat>();

  /** `names`: whose picture a track shows, by the track's id; `line`: what else is known of the call. */
  look(report: Iterable<Stat>, names: ReadonlyMap<string, string>, line: string, now = new Date()): void {
    const stats = new Map<string, Stat>();
    for (const s of report) stats.set(s.id, s);
    const at = now.toISOString().slice(0, 19) + 'Z';
    const write = (what: string, parts: (string | null)[]) => {
      this.lines.push(`${at} ${what} ${parts.filter(Boolean).join(' ')}`.replace(/[\p{Cc}\u2028\u2029]/gu, ' ').slice(0, MOST_CHARS));
    };
    const value = (name: string, v: unknown) => {
      const n = num(v);
      return n !== null ? `${name}=${short(n)}` : typeof v === 'string' || typeof v === 'boolean' ? `${name}=${v}` : null;
    };
    const added = (s: Stat, field: string): number | null => {
      const n = num(s[field]);
      return n === null ? null : n - (num(this.before.get(s.id)?.[field]) ?? 0);
    };
    const each = (s: Stat, sum: string, count: string, name: string) => {
      const n = added(s, count);
      return n ? value(name, ((added(s, sum) ?? NaN) * 1000) / n) : null;
    };
    const kbit = (s: Stat, field: string) => {
      const was = this.before.get(s.id);
      return was && s.timestamp > was.timestamp ? value('kbit', ((added(s, field) ?? NaN) * 8) / (s.timestamp - was.timestamp)) : null;
    };
    const counts = (s: Stat, of: Record<string, string>) => Object.entries(of).map(([name, field]) => value(name, added(s, field)));
    const common = (s: Stat) => [num(s.frameWidth) ? `${Number(s.frameWidth)}x${Number(s.frameHeight)}` : null, value('fps', s.framesPerSecond), value('codec', stats.get(String(s.codecId))?.mimeType)];

    for (const s of stats.values()) {
      if (s.type === 'candidate-pair' && s.nominated && s.state === 'succeeded') {
        write('line', [line, value('rtt_s', s.currentRoundTripTime), value('may_send', s.availableOutgoingBitrate)]);
      } else if (s.type === 'inbound-rtp' && s.kind === 'video') {
        // What is not watched now still has its line in the connection.
        const who = names.get(String(s.trackIdentifier));
        if (!who) continue;
        write(`watch ${who}`, [
          ...common(s),
          kbit(s, 'bytesReceived'),
          ...counts(s, IN_ADDED),
          each(s, 'totalDecodeTime', 'framesDecoded', 'decode_ms'),
          each(s, 'jitterBufferDelay', 'jitterBufferEmittedCount', 'waits_ms'),
          value('decoder', s.decoderImplementation),
          value('hardware', s.powerEfficientDecoder),
        ]);
      } else if (s.type === 'outbound-rtp' && s.kind === 'video' && s.active !== false && num(s.bytesSent)) {
        const source = stats.get(String(s.mediaSourceId));
        const remote = stats.get(String(s.remoteId));
        const who = names.get(String(source?.trackIdentifier));
        if (!who) continue;
        write(`send ${who}`, [
          value('size', s.rid),
          ...common(s),
          value('source_fps', source?.framesPerSecond),
          kbit(s, 'bytesSent'),
          value('target', s.targetBitrate),
          ...counts(s, OUT_ADDED),
          value('lost_part', remote?.fractionLost),
          value('held_by', s.qualityLimitationReason),
          each(s, 'totalEncodeTime', 'framesEncoded', 'encode_ms'),
          value('encoder', s.encoderImplementation),
          value('hardware', s.powerEfficientEncoder),
        ]);
      }
    }
    this.before = stats;
    if (this.lines.length > MOST_LINES) this.lines.splice(0, this.lines.length - MOST_LINES);
  }

  get empty(): boolean {
    return !this.lines.length;
  }

  text(head: string): string {
    return [head, ...this.lines, ''].join('\n');
  }
}
