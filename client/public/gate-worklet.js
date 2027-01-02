// The voice gate. It runs on the audio thread (an AudioWorklet), not on a
// timer: timers of a background tab fire once a second, and a gate that opens
// a second late cuts off every first word.
//
// Loudness alone cannot tell a voice from a keyboard: a key click is as loud
// as speech and the browser's noise suppression leaves it in. So the gate asks
// a small voice detector (RNNoise, a neural network made for exactly this) how
// likely each 10 ms of sound is a voice, and opens only for a voice that is
// also above the threshold and not much quieter than the person is. What passes is
// raised to an even level afterwards, and only there: a browser's own automatic
// gain comes before the gate, and lifts a voice from three rooms away to the level
// of one's own, so that no threshold can tell them apart.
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
 * How loud the person is, learnt from the voice it hears. What is NEAR_DB quieter is somebody
 * further away, or a smacking of lips, and opens nothing even above the threshold; a person with a
 * quiet microphone is heard down to SOFT_DB under their own level. That moves the threshold by so
 * much up and down at most. The rule and its numbers are those of the native client's gate
 * (native/crates/gate/src/lib.rs, which says more about each) but for the way down: only here was
 * such a microphone heard before, by the browser's gain.
 */
const NEAR_DB = 16;
const SOFT_DB = 10;
const RAISED_MOST_DB = 15;
const LOWERED_MOST_DB = 15;
/** A voice is counted down to this far under the threshold. */
const FAINT_DB = 15;
/** Frames of voice after which its mean is how loud the person is: 1 s, longer than a cough. */
const OWN_FRAMES = 100;
/** How fast that follows them then, in dB for each frame of voice, up and down. */
const OWN_UP_DB = 0.1;
const OWN_DOWN_DB = 0.01;
/**
 * It is forgotten once so many frames of voice were kept out, or 200 fewer if it was
 * learnt just now: that may be the person, who leant back or only laughed before. A frame of voice
 * that was loud enough takes OUT_LOUD off that, one without a voice OUT_FADE.
 */
const OUT_FORGET = 300;
const OUT_LEARNT = 200;
const OUT_LOUD = 5;
const OUT_FADE = 0.125;
/**
 * The level control: what 10 ms of a sure voice are brought to (dBFS), the least and most gain,
 * how fast it moves (dB a frame), how sure a voice has to be, and the highest peak let out.
 */
const LEVEL_TARGET_DB = -24;
const LEVEL_MIN_DB = -10;
const LEVEL_MAX_DB = 20;
const LEVEL_UP_DB = 0.06;
const LEVEL_DOWN_DB = 0.1;
const LEVEL_SURE = 0.7;
const PEAK = 0.891;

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
    /** Whether what passes is raised to an even level. Needs the detector. */
    this.level = true;
    this.levelDb = 0;
    /** The factor last applied, with the limiter. */
    this.applied = 1;
    /** By how much a quiet microphone may lower the threshold. */
    this.lowered = LOWERED_MOST_DB;
    /** How loud the person is (dBFS), once known; until then the frames of voice heard and the sum of their levels. */
    this.own = null;
    this.heardFor = 0;
    this.heardDb = 0;
    /** Frames of voice kept out since. */
    this.keptOut = 0;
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
    this.lastDb = SILENT_DB;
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
    return db >= this.floor() - (this.open ? HYSTERESIS_DB : 0);
  }

  /** The level that opens the gate now: the threshold, moved by what is known of the person. */
  floor() {
    const chosen = this.threshold;
    if (this.own === null) return chosen;
    const wanted = Math.max(Math.min(chosen, this.own - SOFT_DB), this.own - NEAR_DB);
    return Math.min(chosen + RAISED_MOST_DB, Math.max(chosen - this.lowered, wanted));
  }

  /** A frame at `db`, a `voice` or not, `loud` enough or not. */
  learn(db, voice, loud) {
    if (!voice) {
      this.keptOut = Math.max(0, this.keptOut - OUT_FADE);
    } else if (this.own !== null && loud) {
      this.own += Math.min(OWN_UP_DB, Math.max(-OWN_DOWN_DB, db - this.own));
      this.keptOut = Math.max(0, this.keptOut - OUT_LOUD);
    } else if (db < this.threshold - FAINT_DB) {
      // Too quiet to be anybody at this microphone.
    } else if (this.own !== null) {
      if (++this.keptOut >= OUT_FORGET) {
        this.own = null;
        this.keptOut = 0;
      }
    } else {
      this.heardDb += db;
      if (++this.heardFor < OWN_FRAMES) return;
      this.own = this.heardDb / this.heardFor;
      this.heardFor = this.heardDb = 0;
      this.keptOut = OUT_LEARNT;
    }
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
    const floor = this.floor();
    const loud = this.loud(db);
    const sure = loud && voice >= VOICE_SURE;
    // Muted, one talks to somebody else, and not as loud.
    const learns = this.mode !== 'closed';
    if (learns) this.learn(db, voice >= VOICE_SURE, loud);
    if (loud && voice >= VOICE_MAYBE) {
      this.run++;
      this.sure ||= sure;
    } else {
      this.run = 0;
      this.sure = false;
    }
    const speech = this.open ? sure : this.run >= 2 && this.sure;

    if (db < floor) {
      this.silent++;
      this.sounding = 0;
    } else {
      if (this.sounding === 0) this.steady = this.silent >= TRIAL_QUIET_FRAMES;
      else if (db < this.lastDb - TRIAL_FALL_DB) this.steady = false;
      this.sounding++;
      this.silent = 0;
    }
    this.lastDb = db;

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

    // It learns only from what is surely the voice that is sent.
    if (learns && this.open && this.trial === 0 && voice >= LEVEL_SURE) {
      const step = Math.min(LEVEL_UP_DB, Math.max(-LEVEL_DOWN_DB, LEVEL_TARGET_DB - db - this.levelDb));
      this.levelDb = Math.min(LEVEL_MAX_DB, Math.max(LEVEL_MIN_DB, this.levelDb + step));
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
    // The look-ahead holds what comes out next, so a peak is seen before it arrives.
    let level = this.level && this.detector ? 10 ** (this.levelDb / 20) : 1;
    if (level > 1) {
      let peak = 0;
      for (let i = 0; i < delay.length; i++) peak = Math.max(peak, Math.abs(delay[i]));
      if (input) for (let i = 0; i < n; i++) peak = Math.max(peak, Math.abs(input[i]));
      if (peak * level > PEAK) level = Math.max(1, PEAK / peak);
    }
    const from = this.applied;
    const step = (level - from) / n;
    for (let i = 0; i < n; i++) {
      if (gain < target) gain = Math.min(target, gain + up);
      else if (gain > target) gain = Math.max(target, gain - down);
      const delayed = delay[pos];
      delay[pos] = input ? input[i] : 0;
      pos = (pos + 1) % delay.length;
      output[i] = delayed * gain * (from + step * (i + 1));
    }
    this.applied = level;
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
        const { threshold, hold, mode, level } = e.data;
        if (Number.isFinite(threshold)) this.gate.threshold = threshold;
        if (Number.isFinite(hold)) this.gate.hold = hold;
        if (typeof level === 'boolean') this.gate.level = level;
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
