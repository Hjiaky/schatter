package de.schatter.android.core

/** The door to the Rust core (android/rust/src/jni.rs). Only [NativeDoor] goes through it, and `NativeSound`. */
internal object Native {
    init {
        // The unit tests bring the library built for their own machine.
        val built = System.getProperty("schatter.lib")
        if (built != null) System.load(built) else System.loadLibrary("schatter_android")
    }

    @JvmStatic external fun start(config: String, folder: String?, key: ByteArray?): String?
    @JvmStatic external fun stop()
    @JvmStatic external fun send(cmd: String): String?
    @JvmStatic external fun next(millis: Int): String?
    @JvmStatic external fun ask(what: String, a: String?, b: String?): String?
    @JvmStatic external fun mic(samples: FloatArray)
    @JvmStatic external fun speaker(out: FloatArray)
    @JvmStatic external fun ephemeral(cmd: String, files: Array<ByteArray>): String?
    @JvmStatic external fun ephemeralRead(server: String, id: String, file: Int, at: Long, length: Int): ByteArray?

    /** The next picture of a watched screen; waits [millis], a second at most. For one thread. */
    @JvmStatic external fun picture(millis: Int): ScreenPicture?
    @JvmStatic external fun skin(tier: Int, seed: String, heat: Int, w: Int, h: Int, foil: Boolean, small: Boolean): IntArray?
    @JvmStatic external fun unbox(reel: String, won: String, motion: Boolean, volume: Float): ShortArray?
}

/**
 * An encoded picture of [user]'s screen: [mime] is `video/x-vnd.on2.vp8` or `video/avc` (with start
 * codes), [key] says that it can be shown without the ones before it. Made in Rust.
 */
class ScreenPicture(val user: String, val mime: String, val key: Boolean, val data: ByteArray)

/** Where this phone keeps what it is in encrypted channels, and the 32 bytes that is sealed with. */
class DeviceKey(val folder: String, val key: ByteArray)

/** What [Core] needs of the Rust side; a test of a screen puts updates of its own in. */
interface Door {
    /** Null, or what went wrong. Without [device] this phone is in no encrypted channel. */
    fun start(config: String, device: DeviceKey? = null): String?
    fun stop()
    fun send(cmd: String): String?
    /** The next update, or null if none came within [millis]. */
    fun next(millis: Int): String?
    fun ask(what: String, a: String? = null, b: String? = null): String?
    /** [send] for an ephemeral message, whose files go beside it. */
    fun ephemeral(cmd: String, files: Array<ByteArray>): String? = send(cmd)
    fun ephemeralRead(server: String, id: String, file: Int, at: Long, length: Int): ByteArray? = null
    /** A picture out of a case, `w` by `h` colours as `Bitmap.setPixels` takes them (android/rust/src/skin.rs, `draw`); null for what is none. Takes a while. */
    fun skin(tier: Int, seed: String, heat: Int, w: Int, h: Int, foil: Boolean, small: Boolean): IntArray? =
        Native.skin(tier, seed, heat, w, h, foil, small)
    /** How an opening sounds (`sound` there): one channel, 48 kHz. Takes longer. */
    fun unbox(reel: String, won: String, motion: Boolean, volume: Float): ShortArray? = Native.unbox(reel, won, motion, volume)
}

object NativeDoor : Door {
    override fun start(config: String, device: DeviceKey?) = Native.start(config, device?.folder, device?.key)
    override fun stop() = Native.stop()
    override fun send(cmd: String) = Native.send(cmd)
    override fun next(millis: Int) = Native.next(millis)
    override fun ask(what: String, a: String?, b: String?) = Native.ask(what, a, b)
    override fun ephemeral(cmd: String, files: Array<ByteArray>) = Native.ephemeral(cmd, files)
    override fun ephemeralRead(server: String, id: String, file: Int, at: Long, length: Int) = Native.ephemeralRead(server, id, file, at, length)
}
