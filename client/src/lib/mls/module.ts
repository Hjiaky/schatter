// The other side of mls/src/wasm.rs: encrypted channels (docs/design/channel-encryption.md) as the
// Rust clients do them, built from the same source (mls/build.sh). One instance is one device on
// one server; it is to live in a worker, and is loaded only where a server has such channels.
//
// Nothing here is cryptography. The module asks its host for chance, the time, the identity's
// signature, and a place to say why it ended. After it ended (`MlsEnded`) the instance is of no
// more use: open another from what was stored.

/** The module ended itself: a fault in it, or nothing left to allocate. */
export class MlsEnded extends Error {}

interface Exports {
  memory: WebAssembly.Memory;
  _initialize(): void;
  mls_alloc(len: number): number;
  mls_free(at: number, len: number): void;
  mls_call(at: number, len: number): bigint;
}

/** Bytes `getRandomValues` gives at once. */
const CHANCE = 65_536;

export class MlsModule {
  #exports: Exports;
  #why = '';

  /** `sign`: the identity's signature over a text, as 128 hex digits. */
  constructor(module: WebAssembly.Module, sign: (text: string) => string) {
    const bytes = (at: number, len: number) => new Uint8Array(this.#exports.memory.buffer, at, len);
    const view = () => new DataView(this.#exports.memory.buffer);
    const wasi = {
      random_get: (at: number, len: number) => {
        for (let n = 0; n < len; n += CHANCE) crypto.getRandomValues(bytes(at + n, Math.min(CHANCE, len - n)));
        return 0;
      },
      // Nanoseconds. The machine is told the time; this one the library alone looks at.
      clock_time_get: (_id: number, _precision: bigint, at: number) => {
        view().setBigUint64(at, BigInt(Date.now()) * 1_000_000n, true);
        return 0;
      },
      environ_sizes_get: (count: number, size: number) => {
        view().setUint32(count, 0, true);
        view().setUint32(size, 0, true);
        return 0;
      },
      environ_get: () => 0,
      fd_write: (_fd: number, list: number, count: number, written: number) => {
        let all = 0;
        for (let n = 0; n < count; n++) {
          const at = view().getUint32(list + 8 * n, true);
          const len = view().getUint32(list + 8 * n + 4, true);
          if (this.#why.length < 4096) this.#why += new TextDecoder().decode(bytes(at, len));
          all += len;
        }
        view().setUint32(written, all, true);
        return 0;
      },
      proc_exit: () => {
        throw new MlsEnded(this.#why);
      },
    };
    const env = {
      sign: (text: number, len: number, out: number) => {
        const sig = new TextEncoder().encode(sign(new TextDecoder().decode(bytes(text, len))));
        // What is no signature stays zeros, and the module does not take it.
        if (sig.length === 128) bytes(out, 128).set(sig);
      },
    };
    const instance = new WebAssembly.Instance(module, { env, wasi_snapshot_preview1: wasi });
    this.#exports = instance.exports as unknown as Exports;
    this.#exports._initialize();
  }

  /** Asks the machine one thing (`Ask` in mls/src/wasm.rs). Throws what it says no with. */
  ask<T>(request: { f: string; [key: string]: unknown }): T {
    const { mls_alloc, mls_call, mls_free, memory } = this.#exports;
    const text = new TextEncoder().encode(JSON.stringify(request));
    let answer: { ok?: T; no?: string };
    try {
      const at = mls_alloc(text.length);
      new Uint8Array(memory.buffer, at, text.length).set(text);
      const packed = BigInt.asUintN(64, mls_call(at, text.length));
      mls_free(at, text.length);
      const [to, len] = [Number(packed >> 32n), Number(packed & 0xffff_ffffn)];
      answer = JSON.parse(new TextDecoder().decode(new Uint8Array(memory.buffer, to, len)));
      mls_free(to, len);
    } catch (e) {
      throw e instanceof MlsEnded ? e : new MlsEnded(this.#why || String(e));
    } finally {
      text.fill(0);
    }
    if (answer.no !== undefined) throw new Error(answer.no);
    return answer.ok as T;
  }
}
