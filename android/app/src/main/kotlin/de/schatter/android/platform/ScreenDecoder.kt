package de.schatter.android.platform

import de.schatter.android.core.Native
import android.media.MediaCodec
import android.media.MediaCodecInfo
import android.media.MediaCodecList
import android.media.MediaFormat
import android.os.Build
import android.os.SystemClock
import android.util.Log
import android.view.Surface
import de.schatter.android.core.Native
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.StateFlow
import kotlinx.coroutines.flow.asStateFlow
import java.util.concurrent.TimeUnit
import java.util.concurrent.atomic.AtomicInteger
import java.util.concurrent.locks.ReentrantLock
import kotlin.concurrent.thread
import kotlin.concurrent.withLock

// A watched screen, from the encoded pictures the core hands over to a surface of the phone. What
// arrives is a server's word, so it is read here before the phone's decoder sees it, and held to
// the bounds of the native client (native/crates/video).

/** Neither side of a picture is longer. */
const val MAX_SIDE = 4096
/** One encoded picture is no larger. */
const val MAX_PICTURE_BYTES = 4 * 1024 * 1024

const val VP8 = "video/x-vnd.on2.vp8"
const val AVC = "video/avc"

/**
 * One encoded picture of the screen of [user] (`voice::Picture`): a VP8 frame, or an access unit of
 * H.264 in Annex B. [lost]: one before it never came, so it may build on what is not there.
 */
class Encoded(val user: String, val mime: String, val data: ByteArray, val lost: Boolean = false)

/** Where the pictures of all watched screens come from, in their order. */
interface Pictures {
    /** The next one, or null if none came within [millis]; 0 does not wait. */
    fun next(millis: Int): Encoded?
}

/**
 * The core's pictures (android/rust/src/voice/media.rs). After a loss it hands over nothing more of
 * that screen until a key frame, which it asks for itself, so none of these is [Encoded.lost].
 */
object CorePictures : Pictures {
    override fun next(millis: Int): Encoded? {
        val from = SystemClock.elapsedRealtime()
        Native.picture(millis)?.let { return Encoded(it.user, it.mime, it.data) }
        // Without an engine it says so at once, and whoever asks again and again would never rest.
        val left = millis - (SystemClock.elapsedRealtime() - from)
        if (left > 0) Thread.sleep(left)
        return null
    }
}

// ------------------------------------------------------------------- what a picture says of itself

/** What was read is no picture, or one that is not taken. */
class Damaged(why: String) : Exception(why)

/** What a picture says of itself. [width] and [height] are 0 where it does not say (it is no key frame). */
data class Head(val mime: String, val key: Boolean, val width: Int, val height: Int) {
    val sized: Boolean get() = width > 0

    companion object {
        /** Reads [data], or throws [Damaged]; nothing else, whatever the bytes are. */
        fun of(mime: String, data: ByteArray): Head = when {
            data.isEmpty() || data.size > MAX_PICTURE_BYTES -> throw Damaged("a picture of ${data.size} bytes")
            mime == VP8 -> vp8(data)
            mime == AVC -> avc(data)
            else -> throw Damaged("no codec of ours")
        }

        /** RFC 6386, 9.1: the frame tag, and in a key frame a mark and the size. */
        private fun vp8(d: ByteArray): Head {
            if (d.size < 3) throw Damaged("a cut frame")
            val tag = d.byte(0) or (d.byte(1) shl 8) or (d.byte(2) shl 16)
            val key = tag and 1 == 0
            val start = if (key) 10 else 3
            if (d.size < start || (tag shr 5) > d.size - start) throw Damaged("a cut frame")
            if (!key) return Head(VP8, false, 0, 0)
            if (d.byte(3) != 0x9d || d.byte(4) != 0x01 || d.byte(5) != 0x2a) throw Damaged("no key frame")
            return Head(VP8, true, side((d.byte(6) or (d.byte(7) shl 8)) and 0x3fff), side((d.byte(8) or (d.byte(9) shl 8)) and 0x3fff))
        }

        /** The units of an access unit, as native/crates/video/src/codec.rs goes through them. */
        private fun avc(d: ByteArray): Head {
            var units = 0
            var idr = false
            var other = false
            var size = 0 to 0
            var at = startCode(d, 0)
            while (at < d.size) {
                val from = at + 3
                val next = startCode(d, from)
                // The zeros before a start code belong to nobody; a unit does not end in one.
                var end = next
                while (end > from && d[end - 1] == 0.toByte()) end--
                at = next
                if (end == from) continue
                units++
                val header = d.byte(from)
                if (header and 0x80 != 0) throw Damaged("a damaged unit")
                when (header and 0x1f) {
                    1 -> other = true
                    in 2..4 -> throw Damaged("partitioned data")
                    5 -> idr = true
                    7 -> size = Bits(d, from + 1, end).size()
                }
            }
            if (units == 0) throw Damaged("no unit")
            if (idr && other) throw Damaged("a key frame among others")
            return Head(AVC, idr, size.first, size.second)
        }

        /** Where the next `00 00 01` begins, or the end. */
        private fun startCode(d: ByteArray, from: Int): Int {
            var i = from
            while (i + 2 < d.size) {
                when {
                    d[i + 2] > 1 || d[i + 2] < 0 -> i += 3
                    d[i] == 0.toByte() && d[i + 1] == 0.toByte() && d[i + 2] == 1.toByte() -> return i
                    else -> i++
                }
            }
            return d.size
        }

        private fun ByteArray.byte(at: Int) = this[at].toInt() and 0xff

        private fun side(n: Int): Int = if (n in 1..MAX_SIDE) n else throw Damaged("a picture $n long")
    }

    /** The bits of a sequence parameter set, from behind its header on (H.264, 7.3.2.1.1). */
    private class Bits(private val d: ByteArray, private var at: Int, private val end: Int) {
        private var zeros = 0
        private var current = 0
        private var left = 0

        private fun byte(): Int = if (at < end) d[at++].toInt() and 0xff else throw Damaged("a cut parameter set")

        private fun bit(): Int {
            if (left == 0) {
                var b = byte()
                if (zeros >= 2 && b == 3) { zeros = 0; b = byte() }
                zeros = if (b == 0) zeros + 1 else 0
                current = b
                left = 8
            }
            left--
            return (current shr left) and 1
        }

        private fun bits(n: Int): Long { var v = 0L; repeat(n) { v = (v shl 1) or bit().toLong() }; return v }

        private fun ue(): Long {
            var n = 0
            while (bit() == 0) if (++n > 31) throw Damaged("too large a number")
            return (1L shl n) - 1 + bits(n)
        }

        private fun se(): Long = ue().let { if (it % 2 == 1L) (it + 1) / 2 else -(it / 2) }

        /** Width and height as they are shown: what is cut off at the edges is off. */
        fun size(): Pair<Int, Int> {
            val profile = bits(8).toInt()
            bits(16)
            ue()
            // Several views, depth: never a screen.
            if (profile in setOf(118, 128, 134, 135, 138, 139)) throw Damaged("profile $profile")
            var chroma = 1L
            if (profile in setOf(100, 110, 122, 244, 44, 83, 86)) {
                chroma = ue()
                if (chroma > 3) throw Damaged("an unknown chroma format")
                val planes = chroma == 3L && bit() == 1
                ue(); ue(); bit()
                if (bit() == 1) repeat(if (chroma == 3L) 12 else 8) { list -> if (bit() == 1) scaling(if (list < 6) 16 else 64) }
                if (planes) chroma = 0
            }
            ue()
            when (ue()) {
                0L -> ue()
                1L -> {
                    bit(); se(); se()
                    val cycle = ue()
                    if (cycle > 255) throw Damaged("too long a cycle")
                    repeat(cycle.toInt()) { se() }
                }
                2L -> Unit
                else -> throw Damaged("an unknown picture order")
            }
            ue(); bit()
            val across = (ue() + 1) * 16
            val units = (ue() + 1) * 16
            val fields = 2 - bit()
            val down = units * fields
            if (across > MAX_SIDE || down > MAX_SIDE) throw Damaged("a picture of ${across}x$down")
            if (fields == 2) bit()
            bit()
            if (bit() == 0) return across.toInt() to down.toInt()
            val x = if (chroma == 1L || chroma == 2L) 2 else 1
            val y = (if (chroma == 1L) 2 else 1) * fields
            val width = across - (ue() + ue()) * x
            val height = down - (ue() + ue()) * y
            if (width < 1 || height < 1) throw Damaged("nothing left of a picture")
            return width.toInt() to height.toInt()
        }

        private fun scaling(n: Int) {
            var last = 8L
            var next = 8L
            repeat(n) {
                if (next != 0L) next = (last + se()).mod(256L)
                if (next != 0L) last = next
            }
        }
    }
}

// ------------------------------------------------------------------------------- the phone's part

/**
 * A decoder for one codec and one size, drawing onto a surface. Any of its functions may throw,
 * whatever it likes: then it is let go, and the next key frame gets another.
 */
interface Machine {
    /** Takes a picture to decode, or says that it has no room now. */
    fun put(data: ByteArray, at: Long): Boolean
    /** A picture that is ready, to be [draw]n or dropped; or null. */
    fun take(): Int?
    fun draw(picture: Int, show: Boolean)
    fun release()
}

fun interface Machines {
    /** [plain]: the one without the phone's chip, slower and more patient. */
    fun open(head: Head, plain: Boolean): Machine
}

class PhoneMachines(private val surface: Surface) : Machines {
    override fun open(head: Head, plain: Boolean): Machine {
        val codec = named(head.mime, plain)?.let(MediaCodec::createByCodecName) ?: MediaCodec.createDecoderByType(head.mime)
        try {
            val format = MediaFormat.createVideoFormat(head.mime, head.width, head.height)
            // A picture is hardly ever as large as this; what is larger still is refused in `put`.
            format.setInteger(MediaFormat.KEY_MAX_INPUT_SIZE, (head.width * head.height).coerceIn(512 * 1024, MAX_PICTURE_BYTES))
            format.setInteger(MediaFormat.KEY_PRIORITY, 0)
            if (Build.VERSION.SDK_INT >= 30 &&
                codec.codecInfo.getCapabilitiesForType(head.mime).isFeatureSupported(MediaCodecInfo.CodecCapabilities.FEATURE_LowLatency)
            ) format.setInteger(MediaFormat.KEY_LOW_LATENCY, 1)
            codec.configure(format, surface, null, 0)
            codec.start()
        } catch (e: Exception) {
            codec.release()
            throw e
        }
        return PhoneMachine(codec)
    }

    /** The name of a decoder that runs on the processor, where one is asked for and there is one. */
    private fun named(mime: String, plain: Boolean): String? = if (!plain) null else MediaCodecList(MediaCodecList.REGULAR_CODECS).codecInfos.firstOrNull { c ->
        !c.isEncoder && c.supportedTypes.any { it.equals(mime, ignoreCase = true) } &&
            if (Build.VERSION.SDK_INT >= 29) c.isSoftwareOnly else c.name.startsWith("OMX.google.") || c.name.startsWith("c2.android.")
    }?.name
}

private class PhoneMachine(private val codec: MediaCodec) : Machine {
    private val info = MediaCodec.BufferInfo()

    override fun put(data: ByteArray, at: Long): Boolean {
        val i = codec.dequeueInputBuffer(ROOM_US)
        if (i < 0) return false
        val room = codec.getInputBuffer(i) ?: error("no buffer")
        // It has to be given back, and cannot be without being taken for a picture.
        check(room.capacity() >= data.size) { "a picture of ${data.size} bytes for ${room.capacity()}" }
        room.clear()
        room.put(data)
        codec.queueInputBuffer(i, 0, data.size, at, 0)
        return true
    }

    override fun take(): Int? {
        // Between pictures it says that its format or its buffers changed, which is nothing to a surface.
        repeat(4) {
            val i = codec.dequeueOutputBuffer(info, 0)
            if (i >= 0) return i
            if (i == MediaCodec.INFO_TRY_AGAIN_LATER) return null
        }
        return null
    }

    override fun draw(picture: Int, show: Boolean) = codec.releaseOutputBuffer(picture, show)
    override fun release() = codec.release()

    private companion object { const val ROOM_US = 10_000L }
}

// ----------------------------------------------------------------------------------- the decoder

/** What there is to see: the size of the picture on the surface, 0 while there is none. */
data class Shown(
    val width: Int = 0,
    val height: Int = 0,
    /** This phone cannot show it, and does not try any more until it is asked [ScreenDecoder.again]. */
    val broken: Boolean = false,
) {
    val picture: Boolean get() = width > 0
}

/**
 * Shows one watched screen at a time. Begins at a key frame and, after a loss, begins again at one,
 * which it asks for through [ask], once a second at most. It never falls behind: what waits in front
 * of a key frame is not decoded, of several pictures that are ready only the newest is drawn, and
 * a phone that is slower than the screen loses pictures rather than getting later and later.
 *
 * All decoding is on one thread of its own ([start]); [attach], [detach], [watch] and [end] are
 * called from the main thread.
 */
class ScreenDecoder(
    private val pictures: Pictures,
    private val ask: (user: String) -> Unit,
    private val now: () -> Long = SystemClock::elapsedRealtime,
) {
    private val _shown = MutableStateFlow(Shown())
    val shown: StateFlow<Shown> = _shown.asStateFlow()

    /** Holds everything below. Fair, so that the main thread gets it between two pictures. */
    private val lock = ReentrantLock(true)
    @Volatile private var running = false
    @Volatile private var machines: Machines? = null
    /** A surface has been there. */
    private var begun = false

    private var user = ""
    private var machine: Machine? = null
    private var head: Head? = null
    /** Nothing but a key frame is of any use. */
    private var waiting = true
    private var asked = 0L
    /** Failures since the last picture that was drawn. */
    private var failures = 0
    /** Pictures the machine has and has not given back, when it got the last one, and that one's stamp. */
    private var owed = 0
    private var put = 0L
    private var stamp = 0L
    /** Since when it has had no room, and given nothing back; 0 while it works. */
    private var full = 0L
    /** Machines that may still be made: a few at once, then one a second. */
    private var opens = OPENS
    private var opened = 0L

    /** Begins to work; if threads of screens before are still stuck in the phone's decoder, only says so. */
    fun start() {
        if (threads.get() >= MAX_THREADS) {
            _shown.value = Shown(broken = true)
            return
        }
        threads.incrementAndGet()
        running = true
        thread(name = "schatter-screen", isDaemon = true) {
            try {
                while (running) step()
            } catch (e: Throwable) {
                Log.e("schatter", "a screen has ended", e)
                running = false
                _shown.value = Shown(broken = true)
            } finally {
                lock.withLock { drop() }
                threads.decrementAndGet()
            }
        }
    }

    fun end() {
        running = false
        detach()
    }

    /** From now on the screen of [who]; what was shown of another is gone. */
    fun watch(who: String) = lock.withLock {
        if (who == user) return@withLock
        user = who
        drop()
        failures = 0
        // Whoever is watched anew sends a key frame by themselves: it is given its time.
        asked = now()
        _shown.value = Shown()
    }

    /** There is a surface: pictures go to [to]. */
    fun attach(to: Machines) = lock.withLock {
        drop()
        machines = to
        failures = 0
        _shown.value = Shown()
        asked = if (begun) now() - ASK_MS else now()
        begun = true
    }

    /**
     * The surface goes away, and nothing is drawn to it once this returns. A decoder that is stuck is not
     * waited for: what it draws later goes nowhere and ends in a failure of its own.
     */
    fun detach() {
        machines = null
        if (!lock.tryLock(STUCK_MS, TimeUnit.MILLISECONDS)) return
        try { drop() } finally { lock.unlock() }
    }

    /** Tries once more what was [Shown.broken]. */
    fun again() {
        lock.withLock {
            failures = 0
            asked = now() - ASK_MS
            _shown.value = Shown()
        }
        if (!running) start()
    }

    /** One round: takes what has come, and draws what is ready. */
    internal fun step() {
        if (machines == null) {
            // The surface went while the lock could not be had.
            lock.withLock { if (machines == null && machine != null) drop() }
            // Nobody sees the pictures. They stay where they are: the core stops keeping them, and
            // asking the sharer for key frames, when nobody takes them.
            return Thread.sleep(IDLE_MS.toLong())
        }
        // A picture that is being decoded is ready in a moment, one that is not there may take long.
        val soon = lock.withLock { owed > 0 && now() - put < SOON_MS }
        val first = pictures.next(if (soon) BUSY_MS else IDLE_MS)
        lock.withLock {
            if (first != null) take(first)
            draw()
            if (waiting && machines != null && !_shown.value.broken) want()
        }
    }

    private fun take(first: Encoded) {
        val came = arrayListOf(first)
        while (came.size < BATCH) came += pictures.next(0) ?: break
        val ours = came.filter { it.user == user && it.data.isNotEmpty() }
        // The surface has just gone, or the phone cannot show them: they are only taken out of the way.
        if (machines == null || _shown.value.broken) {
            if (ours.isNotEmpty()) waiting = true
            return
        }
        val read = ours.map { p -> p to try { Head.of(p.mime, p.data) } catch (_: Damaged) { null } }
        // What was there before a key frame is late already, and nothing builds on it any more.
        val from = read.indexOfLast { (_, h) -> h != null && h.key && h.sized }.coerceAtLeast(0)
        for ((p, h) in read.drop(from)) one(p, h)
    }

    private fun one(p: Encoded, h: Head?) {
        if (p.lost) waiting = true
        when {
            h == null -> { waiting = true; return }
            // Parameter sets and the like announce another size only together with a key frame.
            h.key && !h.sized && waiting -> return
            !h.key && waiting -> return
            !h.key && (h.mime != head?.mime || h.sized && !h.fits(head)) -> { waiting = true; return }
        }
        guarded {
            val at = if (h.key && h.sized && !(h.mime == head?.mime && h.fits(head))) null else machine
            val to = at ?: open(h) ?: return@guarded
            waiting = !put(to, p.data)
        }
    }

    private fun Head.fits(other: Head?) = width == other?.width && height == other.height

    /** Another machine for another codec or size; none if they are asked for faster than anyone changes them. */
    private fun open(h: Head): Machine? {
        drop()
        if (!h.sized) return null
        val since = now() - opened
        if (since >= REFILL_MS) opens = (opens + since / REFILL_MS).coerceAtMost(OPENS.toLong()).toInt()
        if (opens == 0) return null
        opens--
        opened = now()
        // The phone's chip twice, then the processor.
        val made = (machines ?: return null).open(h, failures >= FAILURES / 2)
        machine = made
        head = h
        return made
    }

    private fun put(to: Machine, data: ByteArray): Boolean {
        repeat(TRIES) {
            stamp = maxOf(stamp + 1, now() * 1000)
            if (owed < MAX_OWED && to.put(data, stamp)) {
                owed++
                put = now()
                return true
            }
            draw()
            if (machine == null) return false
        }
        if (full == 0L) full = now()
        return false
    }

    /** Draws the newest picture that is ready and drops those before it. */
    private fun draw() = guarded {
        val from = machine ?: return@guarded
        var newest: Int? = null
        // No more come out than went in; a machine that says otherwise is not listened to for ever.
        for (i in 0..MAX_OWED) {
            val next = from.take() ?: break
            newest?.let { from.draw(it, false) }
            newest = next
            owed = (owed - 1).coerceAtLeast(0)
        }
        val h = head
        if (newest != null && h != null) {
            from.draw(newest, true)
            full = 0
            failures = 0
            val shown = Shown(h.width, h.height)
            if (_shown.value != shown) _shown.value = shown
        }
        check(full == 0L || now() - full < STUCK_FOR_MS) { "nothing comes out" }
    }

    /** Whatever the phone's decoder throws ends that decoder; too often, the picture. */
    private fun guarded(what: () -> Unit) {
        try {
            what()
        } catch (e: Exception) {
            Log.w("schatter", "the decoder of a screen failed: ${e.message}")
            drop()
            if (++failures >= FAILURES) _shown.value = Shown(broken = true)
        }
    }

    private fun drop() {
        val old = machine
        machine = null
        head = null
        waiting = true
        owed = 0
        full = 0
        try { old?.release() } catch (e: Exception) { Log.w("schatter", "a decoder did not end well: ${e.message}") }
    }

    private fun want() {
        if (now() - asked < ASK_MS) return
        asked = now()
        ask(user)
    }

    companion object {
        private const val BUSY_MS = 4
        private const val IDLE_MS = 40
        private const val SOON_MS = 200
        private const val STUCK_MS = 400L
        const val ASK_MS = 1000L
        /** Pictures looked at together, at most. */
        const val BATCH = 16
        /** Pictures a machine may have at once: some keep a few back, none needs more. */
        const val MAX_OWED = 16
        private const val TRIES = 3
        const val OPENS = 4
        const val REFILL_MS = 1000L
        /** Full for so long with nothing coming out: nothing will. */
        const val STUCK_FOR_MS = 3000L
        const val FAILURES = 4
        /** Threads of screens at once, those included that never came back from the phone's decoder. */
        const val MAX_THREADS = 4
        internal val threads = AtomicInteger()
    }
}
