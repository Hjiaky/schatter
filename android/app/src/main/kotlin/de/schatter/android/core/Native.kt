package de.schatter.android.core

/** The door to the Rust core (android/rust/src/jni.rs). Only [NativeDoor] goes through it. */
internal object Native {
    init {
        // The unit tests bring the library built for their own machine.
        val built = System.getProperty("schatter.lib")
        if (built != null) System.load(built) else System.loadLibrary("schatter_android")
    }

    @JvmStatic external fun start(config: String): String?
    @JvmStatic external fun stop()
    @JvmStatic external fun send(cmd: String): String?
    @JvmStatic external fun next(millis: Int): String?
    @JvmStatic external fun ask(what: String, a: String?, b: String?): String?
    @JvmStatic external fun mic(samples: FloatArray)
    @JvmStatic external fun speaker(out: FloatArray)
    @JvmStatic external fun skin(tier: Int, seed: String, heat: Int, w: Int, h: Int, foil: Boolean, small: Boolean): IntArray?
    @JvmStatic external fun unbox(reel: String, won: String, motion: Boolean, volume: Float): ShortArray?
}

/** What [Core] needs of the Rust side; a test of a screen puts updates of its own in. */
interface Door {
    /** Null, or what went wrong. */
    fun start(config: String): String?
    fun stop()
    fun send(cmd: String): String?
    /** The next update, or null if none came within [millis]. */
    fun next(millis: Int): String?
    fun ask(what: String, a: String? = null, b: String? = null): String?
    /** A picture out of a case, `w` by `h` colours as `Bitmap.setPixels` takes them (android/rust/src/skin.rs, `draw`); null for what is none. Takes a while. */
    fun skin(tier: Int, seed: String, heat: Int, w: Int, h: Int, foil: Boolean, small: Boolean): IntArray? =
        Native.skin(tier, seed, heat, w, h, foil, small)
    /** How an opening sounds (`sound` there): one channel, 48 kHz. Takes longer. */
    fun unbox(reel: String, won: String, motion: Boolean, volume: Float): ShortArray? = Native.unbox(reel, won, motion, volume)
}

object NativeDoor : Door {
    override fun start(config: String) = Native.start(config)
    override fun stop() = Native.stop()
    override fun send(cmd: String) = Native.send(cmd)
    override fun next(millis: Int) = Native.next(millis)
    override fun ask(what: String, a: String?, b: String?) = Native.ask(what, a, b)
}
