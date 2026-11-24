// The voice gate. It runs on the audio thread (an AudioWorklet), not on a
// timer: timers of a background tab fire once a second, and a gate that opens
// a second late cuts off every first word.
//
// Loudness alone cannot tell a voice from a keyboard: a key click is as loud
// as speech and the browser's noise suppression leaves it in. So the gate asks
// a small voice detector (RNNoise, a neural network made for exactly this) how
// likely each 10 ms of sound is a voice, and opens only for a voice that is
// also above the threshold. The sound itself passes through untouched.
//
// ponytail: the detector hears what the browser made of the microphone, and
// Chromium's noise suppression makes typing look more like a voice than it is
// (measured: typing holds the gate open two to five times as long as on the
// unprocessed sound). The constants below are set for that. The way up is a second, unprocessed
// capture of the same microphone for the detector alone, once that is known
// to work in Firefox and Safari.
//
// Plain JavaScript in `public/` on purpose: the browser loads it by URL as a
// module of its own, and `scripts/gate.check.mjs` imports the same file.

/** Decibels below the opening threshold at which an open gate still stays open. */
const HYSTERESIS_DB = 6;
/**
 * The sound is delayed by this much, so the gate is open before the word
 * arrives. Without the detector the level is known at once and 10 ms are
 * enough. With it, a verdict comes only when its 10 ms frame is complete, and
 * it takes two or three frames to open: 30 ms cover most of that.
 */
const LOOKAHEAD_S = 0.01;
const LOOKAHEAD_VOICE_S = 0.03;
const ATTACK_S = 0.005;
const RELEASE_S = 0.05;
const SILENT_DB = -100;
/** The detector was trained on 48 kHz and takes 10 ms at a time. */
const DETECTOR_RATE = 48000;
const FRAME = 480;
/**
 * Voice probability of a frame that is a voice, and the lower one of a frame
 * that may be one. A closed gate opens on two frames in a row that may be a
 * voice if one of them is one: a key click now and then looks like a voice
 * for a single frame. An open gate stays open only for frames that are a
 * voice. Measured on recordings of typing and of speech as Chromium delivers
 * them; its noise suppression makes typing look more like a voice than it is.
 */
const VOICE_SURE = 0.6;
const VOICE_MAYBE = 0.25;
/**
 * The first sound of a word is often a hiss ("s", "f", "h"), which is no voice
 * to the detector, and by the time the vowel convinces it the hiss has passed
 * the look-ahead. So a sound that starts out of 200 ms of quiet and holds its
 * level for 30 ms opens the gate on trial: within 150 ms a voice has to
 * follow, or the gate shuts again without the hold time. A key click does not
 * hold its level, and typing that goes on does not start out of quiet.
 */
const TRIAL_QUIET_FRAMES = 20;
const TRIAL_STEADY_FRAMES = 3;
const TRIAL_FALL_DB = 6;
const TRIAL_FRAMES = 15;
/**
 * The detector hears everything 12 dB quieter than it is. It recognises
 * speech at any level, but takes loud clicks for a voice more readily than
 * quiet ones.
 */
const DETECTOR_GAIN = 0.25;

/**
 * RNNoise, used only for its verdict "how likely is this a voice". `bytes` is
 * `rnnoise.wasm` from the package @jitsi/rnnoise-wasm, whose exports carry
 * minified names: c memory, d constructors, f create, g malloc, j process.
 * Throws where WebAssembly is missing or forbidden; the gate then works by
 * level alone.
 */
export class VoiceDetector {
  constructor(bytes) {
    let wasm;
    // Kept, like `heap` below: nothing may be allocated on the audio thread.
    // Growing the memory detaches the view (its length becomes 0).
    let bytes8;
    const env = {
      // memcpy for large blocks.
      b: (to, from, n) => {
        if (!bytes8?.length) bytes8 = new Uint8Array(wasm.c.buffer);
        bytes8.copyWithin(to, from, from + n);
      },
      // Grow the memory to at least `size` bytes.
      a: (size) => {
        try {
          wasm.c.grow((size - wasm.c.buffer.byteLength + 65535) >>> 16);
          return 1;
        } catch {
          return 0;
        }
      },
    };
    wasm = new WebAssembly.Instance(new WebAssembly.Module(bytes), { a: env }).exports;
    wasm.d();
    this.wasm = wasm;
    this.state = wasm.f(0);
    this.buffer = wasm.g(FRAME * 4);
    if (!this.state || !this.buffer) throw new Error('rnnoise: out of memory');
  }

  /** The probability (0..1) that these 480 samples in -1..1 are a voice. */
  probability(frame) {
    // The view is kept (nothing may be allocated per frame on the audio
    // thread) and made anew only when the memory grew, which detaches it.
    if (!this.heap?.length) this.heap = new Float32Array(this.wasm.c.buffer, this.buffer, FRAME);
    const heap = this.heap;
    // RNNoise expects the range of 16-bit samples. The tiny alternating value
    // (130 dB under full scale) keeps pure silence, as from a microphone muted
    // by its switch, from being all zeros: on those its arithmetic runs into
    // denormal numbers and takes ten times as long, a whole audio block.
    for (let i = 0; i < FRAME; i++) heap[i] = frame[i] * 32768 * DETECTOR_GAIN + (i & 1 ? 0.01 : -0.01);
    // It writes the denoised frame over the input; we only want the verdict.
    return this.wasm.j(this.state, this.buffer, this.buffer);
  }
}

export class Gate {
  /** `detector` is a VoiceDetector, or null for a gate that goes by level alone. */
  constructor(rate, detector = null) {
    this.rate = rate;
    this.detector = detector;
    /** Level in dBFS below which nothing opens the gate. */
    this.threshold = -45;
    /** Seconds the gate stays open after the voice stopped. */
    this.hold = 0.3;
    /** `gate`: pass sound only while speech is detected. `open`: pass everything. `closed`: pass nothing. */
    this.mode = 'gate';
    /** Speech is detected right now, whatever the mode. */
    this.open = false;
    this.db = SILENT_DB;
    this.quiet = 0;
    /** Frames in a row that may have been a voice, and whether one of them was one. */
    this.run = 0;
    this.sure = false;
    /** Frames in a row under the threshold; frames in a row above it since, and whether they began after enough quiet and held their level. */
    this.silent = 0;
    this.sounding = 0;
    this.steady = false;
    this.level = SILENT_DB;
    /** Frames left of an opening on trial. */
    this.trial = 0;
    this.gain = 0;
    this.delay = new Float32Array(Math.max(1, Math.round(rate * (detector ? LOOKAHEAD_VOICE_S : LOOKAHEAD_S))));
    this.pos = 0;
    // The detector's next frame. It wants 48 kHz whatever the rate here is, so
    // it reads the input at 48 kHz, on straight lines between the samples.
    // ponytail: no filter before that. Fine at 44.1 kHz, and for a verdict
    // (not for sound) also at 96 kHz; put a low-pass in front if a rate far
    // above 48 kHz ever misleads it.
    this.frame = new Float32Array(FRAME);
    this.filled = 0;
    this.frameSum = 0;
    this.last = 0;
    /** Where the detector's next sample lies between the last input sample (0) and the next (1). */
    this.between = 0;
  }

  /** Whether sound at `db` is above the threshold; an open gate is content with a little less. */
  loud(db) {
    return db >= this.threshold - (this.open ? HYSTERESIS_DB : 0);
  }

  /** `seconds` of sound that is speech or is not: open, stay open or close. */
  heard(speech, seconds) {
    if (speech) {
      this.open = true;
      this.quiet = 0;
    } else if (this.open) {
      this.quiet += seconds;
      if (this.quiet > this.hold) this.open = false;
    }
  }

  /** One frame of the detector at `db`, a voice with probability `voice`. */
  frameHeard(db, voice) {
    const loud = this.loud(db);
    const sure = loud && voice >= VOICE_SURE;
    if (loud && voice >= VOICE_MAYBE) {
      this.run++;
      this.sure ||= sure;
    } else {
      this.run = 0;
      this.sure = false;
    }
    const speech = this.open ? sure : this.run >= 2 && this.sure;

    if (db < this.threshold) {
      this.silent++;
      this.sounding = 0;
    } else {
      if (this.sounding === 0) this.steady = this.silent >= TRIAL_QUIET_FRAMES;
      else if (db < this.level - TRIAL_FALL_DB) this.steady = false;
      this.sounding++;
      this.silent = 0;
    }
    this.level = db;

    if (this.trial > 0 && !speech) {
      // Still on trial; without a voice it ends when the time is up or the sound is over.
      if (--this.trial === 0 || !loud) {
        this.trial = 0;
        this.open = false;
      }
    } else if (!this.open && !speech && this.steady && this.sounding === TRIAL_STEADY_FRAMES) {
      this.trial = TRIAL_FRAMES;
      this.open = true;
      this.quiet = 0;
    } else {
      this.trial = 0;
      this.heard(speech, FRAME / DETECTOR_RATE);
    }
  }

  /** One block of mono samples from `input` (may be missing) into `output`. */
  process(input, output) {
    const n = output.length;
    let sum = 0;
    if (input) for (let i = 0; i < n; i++) sum += input[i] * input[i];
    const db = sum > 0 ? Math.max(SILENT_DB, 10 * Math.log10(sum / n)) : SILENT_DB;
    this.db = db;

    if (!this.detector) this.heard(this.loud(db), n / this.rate);
    else {
      const frame = this.frame;
      const step = this.rate / DETECTOR_RATE;
      for (let i = 0; i < n; i++) {
        const next = input ? input[i] : 0;
        for (; this.between < 1; this.between += step) {
          const x = this.last + (next - this.last) * this.between;
          frame[this.filled++] = x;
          this.frameSum += x * x;
          if (this.filled < FRAME) continue;
          const level = this.frameSum > 0 ? 10 * Math.log10(this.frameSum / FRAME) : SILENT_DB;
          // Silence needs no verdict, but the detector has to hear it too: it remembers what came before.
          this.frameHeard(level, this.detector.probability(frame));
          this.filled = 0;
          this.frameSum = 0;
        }
        this.between -= 1;
        this.last = next;
      }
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
    constructor(options) {
      super();
      let detector = null;
      const wasm = options?.processorOptions?.rnnoise;
      if (wasm) {
        try {
          detector = new VoiceDetector(wasm);
        } catch (err) {
          console.warn('[schatter] no voice detector, the gate goes by level alone', err);
        }
      }
      this.gate = new Gate(sampleRate, detector);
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
        this.port.postMessage({ db: this.peak, open: this.gate.open, voice: !!this.gate.detector });
        this.blocks = 0;
        this.peak = SILENT_DB;
      }
      return true;
    }
  }

  registerProcessor('schatter-gate', GateProcessor);
}
