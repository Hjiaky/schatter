// The voice gate. It runs on the audio thread (an AudioWorklet), not on a
// timer: timers of a background tab fire once a second, and a gate that opens
// a second late cuts off every first word.
//
// Plain JavaScript in `public/` on purpose: the browser loads it by URL as a
// module of its own, and `scripts/gate.check.mjs` imports the same file.

/** Decibels below the opening threshold at which an open gate still stays open. */
const HYSTERESIS_DB = 6;
/** The sound is delayed by this much, so the gate is open before the word arrives. */
const LOOKAHEAD_S = 0.01;
const ATTACK_S = 0.005;
const RELEASE_S = 0.05;
const SILENT_DB = -100;

export class Gate {
  constructor(rate) {
    this.rate = rate;
    /** Level in dBFS at which the gate opens. */
    this.threshold = -45;
    /** Seconds the gate stays open after the level fell. */
    this.hold = 0.3;
    /** `gate`: pass sound only while speech is detected. `open`: pass everything. `closed`: pass nothing. */
    this.mode = 'gate';
    /** Speech is detected right now (in either mode). */
    this.open = false;
    this.db = SILENT_DB;
    this.quiet = 0;
    this.gain = 0;
    this.delay = new Float32Array(Math.max(1, Math.round(rate * LOOKAHEAD_S)));
    this.pos = 0;
  }

  /** One block of mono samples from `input` (may be missing) into `output`. */
  process(input, output) {
    const n = output.length;
    let sum = 0;
    if (input) for (let i = 0; i < n; i++) sum += input[i] * input[i];
    const db = sum > 0 ? Math.max(SILENT_DB, 10 * Math.log10(sum / n)) : SILENT_DB;
    this.db = db;

    if (db >= this.threshold) {
      this.open = true;
      this.quiet = 0;
    } else if (this.open) {
      if (db >= this.threshold - HYSTERESIS_DB) this.quiet = 0;
      else this.quiet += n / this.rate;
      if (this.quiet > this.hold) this.open = false;
    }

    const target = this.mode !== 'closed' && (this.mode === 'open' || this.open) ? 1 : 0;
    const up = 1 / (ATTACK_S * this.rate);
    const down = 1 / (RELEASE_S * this.rate);
    const delay = this.delay;
    let gain = this.gain;
    let pos = this.pos;
    for (let i = 0; i < n; i++) {
      if (gain < target) gain = Math.min(target, gain + up);
      else if (gain > target) gain = Math.max(target, gain - down);
      const delayed = delay[pos];
      delay[pos] = input ? input[i] : 0;
      pos = (pos + 1) % delay.length;
      output[i] = delayed * gain;
    }
    this.gain = gain;
    this.pos = pos;
  }
}

if (typeof registerProcessor === 'function') {
  /** Blocks between two level reports to the page (128 samples each, about 50 ms). */
  const REPORT_EVERY = 18;

  class GateProcessor extends AudioWorkletProcessor {
    constructor() {
      super();
      this.gate = new Gate(sampleRate);
      this.blocks = 0;
      this.peak = SILENT_DB;
      this.port.onmessage = (e) => {
        const { threshold, hold, mode } = e.data;
        if (Number.isFinite(threshold)) this.gate.threshold = threshold;
        if (Number.isFinite(hold)) this.gate.hold = hold;
        if (mode === 'gate' || mode === 'open' || mode === 'closed') this.gate.mode = mode;
      };
    }

    process(inputs, outputs) {
      const output = outputs[0][0];
      if (!output) return true;
      this.gate.process(inputs[0][0], output);
      if (this.gate.db > this.peak) this.peak = this.gate.db;
      if (++this.blocks >= REPORT_EVERY) {
        this.port.postMessage({ db: this.peak, open: this.gate.open });
        this.blocks = 0;
        this.peak = SILENT_DB;
      }
      return true;
    }
  }

  registerProcessor('schatter-gate', GateProcessor);
}
