package de.schatter.android

import de.schatter.android.platform.AVC
import de.schatter.android.platform.CorePictures
import de.schatter.android.platform.Damaged
import de.schatter.android.platform.Encoded
import de.schatter.android.platform.Head
import de.schatter.android.platform.MAX_PICTURE_BYTES
import de.schatter.android.platform.Machine
import de.schatter.android.platform.Machines
import de.schatter.android.platform.Pictures
import de.schatter.android.platform.ScreenDecoder
import de.schatter.android.platform.Shown
import de.schatter.android.platform.VP8
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Assert.fail
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.RobolectricTestRunner
import org.robolectric.annotation.Config
import java.util.ArrayDeque
import java.util.concurrent.CountDownLatch
import java.util.concurrent.LinkedBlockingQueue
import java.util.concurrent.TimeUnit
import kotlin.random.Random

/** Pictures as a sharer's encoder makes them, as far as their heads go: what is inside is noise. */
object Coded {
    fun vp8(width: Int, height: Int, rest: Int = 20): ByteArray =
        tag(true, rest) + bytes(0x9d, 0x01, 0x2a, width and 0xff, width shr 8, height and 0xff, height shr 8) + ByteArray(rest) { 0x55 }

    fun vp8Next(rest: Int = 20): ByteArray = tag(false, rest) + ByteArray(rest) { 0x55 }

    private fun tag(key: Boolean, part: Int): ByteArray {
        val v = (if (key) 0 else 1) or 0x10 or (part shl 5)
        return bytes(v and 0xff, (v shr 8) and 0xff, (v shr 16) and 0xff)
    }

    fun bytes(vararg b: Int) = ByteArray(b.size) { b[it].toByte() }
    private val START = bytes(0, 0, 0, 1)

    fun unit(vararg b: Int) = START + bytes(*b)
    val pps = unit(0x68, 0xce, 0x3c, 0x80)
    val idr = unit(0x65, 0x88, 0x84, 0x21, 0xa0)
    val slice = unit(0x41, 0x9a, 0x21, 0x6c)

    /** A parameter set of the baseline profile, [cut] lines off its lower edge. */
    fun sps(width: Int, height: Int, cut: Int = 0): ByteArray {
        val bits = StringBuilder()
        fun ue(v: Int) { val s = (v + 1).toString(2); bits.append("0".repeat(s.length - 1)).append(s) }
        ue(0); ue(0); ue(2); ue(1); bits.append('0')
        ue(width / 16 - 1); ue(height / 16 - 1); bits.append("11")
        if (cut > 0) { bits.append('1'); ue(0); ue(0); ue(0); ue(cut / 2) } else bits.append('0')
        bits.append("01")
        while (bits.length % 8 != 0) bits.append('0')
        val body = listOf(66, 0xc0, 0x1f) + bits.chunked(8).map { it.toInt(2) }
        // No start code may stand inside a unit.
        val safe = mutableListOf(0x67)
        for (b in body) {
            if (b <= 3 && safe.takeLast(2) == listOf(0, 0)) safe += 3
            safe += b
        }
        return START + bytes(*safe.toIntArray())
    }

    fun avc(width: Int, height: Int, cut: Int = 0) = sps(width, height, cut) + pps + idr
}

/** Pictures put in by hand. */
class Given : Pictures {
    private val queue = LinkedBlockingQueue<Encoded>()
    fun add(data: ByteArray, mime: String = VP8, user: String = "u", lost: Boolean = false) = queue.put(Encoded(user, mime, data, lost))
    val left get() = queue.size
    override fun next(millis: Int): Encoded? = if (millis == 0) queue.poll() else queue.poll(millis.toLong(), TimeUnit.MILLISECONDS)
}

/** Decoders that do as they are told; each picture put in comes out at once unless [holds]. */
class FakeMachines : Machines {
    class Opened(val head: Head, val plain: Boolean, private val by: FakeMachines) : Machine {
        val got = mutableListOf<ByteArray>()
        val drawn = mutableListOf<Int>()
        val dropped = mutableListOf<Int>()
        var released = 0
        private val ready = ArrayDeque<Int>()
        private var stamp = Long.MIN_VALUE

        override fun put(data: ByteArray, at: Long): Boolean {
            check(released == 0) { "used after its end" }
            by.onPut(data)
            if (by.noRoom) return false
            check(at > stamp) { "stamps go up" }
            stamp = at
            got += data
            if (!by.holds) ready += got.size - 1
            return true
        }
        override fun take(): Int? { check(released == 0) { "used after its end" }; return ready.poll() }
        override fun draw(picture: Int, show: Boolean) { (if (show) drawn else dropped) += picture }
        override fun release() { released++; by.onRelease() }
    }

    val opened = mutableListOf<Opened>()
    var noRoom = false
    var holds = false
    var onOpen: () -> Unit = {}
    var onPut: (ByteArray) -> Unit = {}
    var onRelease: () -> Unit = {}
    val last get() = opened.last()

    override fun open(head: Head, plain: Boolean): Machine {
        onOpen()
        check(opened.all { it.released > 0 }) { "two at once" }
        return Opened(head, plain, this).also { opened += it }
    }
}

@RunWith(RobolectricTestRunner::class)
@Config(sdk = [36], application = android.app.Application::class)
class ScreenDecoderTest {
    private var time = 10_000L
    private val asks = mutableListOf<Long>()
    private val given = Given()
    private val machines = FakeMachines()
    private val decoder = ScreenDecoder(given, { assertEquals("u", it); asks += time }, { time }).apply { watch("u") }

    private fun round(vararg pictures: ByteArray, mime: String = VP8) {
        for (p in pictures) given.add(p, mime)
        decoder.step()
        time += 33
    }

    // ------------------------------------------------------------------------------ what it says

    @Test fun aHeadIsReadAsItsCodecWritesIt() {
        assertEquals(Head(VP8, true, 1920, 1080), Head.of(VP8, Coded.vp8(1920, 1080)))
        assertEquals(Head(VP8, false, 0, 0), Head.of(VP8, Coded.vp8Next()))
        assertEquals(Head(AVC, true, 1280, 720), Head.of(AVC, Coded.avc(1280, 720)))
        assertEquals(Head(AVC, true, 1920, 1080), Head.of(AVC, Coded.avc(1920, 1088, cut = 8)))
        assertEquals(Head(AVC, false, 0, 0), Head.of(AVC, Coded.slice))
        // A key frame that leaves the size to an earlier one.
        assertEquals(Head(AVC, true, 0, 0), Head.of(AVC, Coded.idr))
        // The high profile, as x264 writes it for 1920 x 1080.
        val high = Coded.unit(
            0x67, 0x64, 0x00, 0x28, 0xac, 0xd9, 0x40, 0x78, 0x02, 0x27, 0xe5, 0xc0, 0x44, 0x00, 0x00, 0x03,
            0x00, 0x04, 0x00, 0x00, 0x03, 0x00, 0xf0, 0x3c, 0x60, 0xc6, 0x58,
        )
        assertEquals(Head(AVC, true, 1920, 1080), Head.of(AVC, high + Coded.pps + Coded.idr))
    }

    @Test fun whatIsTooLargeOrNoPictureIsRefused() {
        fun refused(mime: String, data: ByteArray) = try { fail("taken: ${Head.of(mime, data)}") } catch (_: Damaged) {}
        refused(VP8, Coded.vp8(4097, 100))
        refused(VP8, Coded.vp8(100, 16383))
        refused(VP8, Coded.vp8(0, 100))
        refused(AVC, Coded.avc(4112, 1088))
        refused(AVC, Coded.avc(64, 65536))
        refused(AVC, Coded.avc(16, 16, cut = 16))
        refused(VP8, ByteArray(0))
        refused(VP8, ByteArray(MAX_PICTURE_BYTES + 1))
        refused(VP8, Coded.vp8(640, 480).copyOf(9))
        refused(VP8, Coded.vp8(640, 480, rest = 500).copyOf(200))
        refused(AVC, ByteArray(1000))
        refused(AVC, Coded.idr + Coded.slice)
        refused(AVC, Coded.unit(0x42, 1, 2, 3))
        refused(AVC, Coded.unit(0xe5, 1, 2, 3))
        refused(AVC, Coded.unit(0x67, 0x42))
        refused("video/hevc", Coded.avc(640, 480))
    }

    @Test fun noBytesDoMoreThanBeRefused() {
        val random = Random(7)
        val seeds = listOf(VP8 to Coded.vp8(640, 480), VP8 to Coded.vp8Next(), AVC to Coded.avc(1920, 1088, 8), AVC to Coded.slice)
        repeat(100_000) {
            val (mime, seed) = seeds.random(random)
            val d = seed.copyOf(random.nextInt(seed.size + 1))
            repeat(random.nextInt(5)) { if (d.isNotEmpty()) d[random.nextInt(d.size)] = random.nextInt().toByte() }
            try {
                val h = Head.of(mime, d)
                assertTrue("$h", h.width in 0..4096 && h.height in 0..4096 && (h.width > 0) == (h.height > 0))
            } catch (_: Damaged) {}
        }
    }

    // -------------------------------------------------------------------------------- how it runs

    @Test fun itBeginsAtAKeyFrame() {
        decoder.attach(machines)
        round(Coded.vp8Next(), Coded.vp8Next())
        assertTrue(machines.opened.isEmpty())
        assertEquals(Shown(), decoder.shown.value)
        round(Coded.vp8(640, 480))
        round(Coded.vp8Next())
        assertEquals(2, machines.last.got.size)
        assertEquals(listOf(0, 1), machines.last.drawn)
        assertEquals(Shown(640, 480), decoder.shown.value)
        // The sharer's encoder was told by the server when the watch began.
        assertTrue(asks.isEmpty())
    }

    @Test fun whatComesBeforeTheSurfaceWaitsForIt() {
        given.add(Coded.vp8(640, 480))
        decoder.step()
        assertEquals(1, given.left)
        decoder.attach(machines)
        decoder.step()
        assertEquals(listOf(0), machines.last.drawn)
    }

    @Test fun afterALossNothingIsDecodedUntilAKeyFrameWhichIsAskedForOnceASecond() {
        decoder.attach(machines)
        time += 5000
        round(Coded.vp8(640, 480))
        given.add(Coded.vp8Next(), lost = true)
        decoder.step()
        val begun = time
        assertEquals(1, machines.last.got.size)
        assertEquals(listOf(begun), asks)
        repeat(100) { round(Coded.vp8Next()) }
        assertEquals(1, machines.last.got.size)
        assertEquals(4, asks.size)
        assertTrue(asks.zipWithNext().all { (a, b) -> b - a >= 1000 })
        round(Coded.vp8(640, 480))
        // The same decoder goes on, and the picture stood still meanwhile.
        assertEquals(1, machines.opened.size)
        assertEquals(2, machines.last.got.size)
        val before = asks.size
        repeat(100) { round(Coded.vp8Next()) }
        assertEquals(before, asks.size)
    }

    @Test fun aScreenThatStandsStillIsAskedAgainToo() {
        decoder.attach(machines)
        time += 1000
        round()
        time += 1000
        round()
        assertEquals(2, asks.size)
    }

    @Test fun rubbishIsALoss() {
        decoder.attach(machines)
        round(Coded.vp8(640, 480))
        time += 2000
        round(ByteArray(50) { 0 })
        round(Coded.vp8Next())
        assertEquals(1, machines.last.got.size)
        assertEquals(1, asks.size)
        round(Coded.vp8(640, 480))
        assertEquals(2, machines.last.got.size)
        // Nothing at all is not a picture that is missing.
        round(ByteArray(0))
        round(Coded.vp8Next())
        assertEquals(3, machines.last.got.size)
    }

    @Test fun anotherSizeOrCodecGetsAnotherDecoder() {
        decoder.attach(machines)
        round(Coded.vp8(640, 480))
        round(Coded.vp8(800, 600))
        round(Coded.avc(1920, 1088, 8), mime = AVC)
        round(Coded.slice, mime = AVC)
        assertEquals(listOf(Head(VP8, true, 640, 480), Head(VP8, true, 800, 600), Head(AVC, true, 1920, 1080)), machines.opened.map { it.head })
        assertEquals(listOf(1, 1, 0), machines.opened.map { it.released })
        assertEquals(2, machines.last.got.size)
        assertEquals(Shown(1920, 1080), decoder.shown.value)
        // VP8 all at once, without a key frame: nothing the decoder of H.264 is given.
        round(Coded.vp8Next())
        assertEquals(2, machines.last.got.size)
        // A size that changes where no key frame is, is a lie.
        round(Coded.avc(1920, 1088, 8), mime = AVC)
        round(Coded.sps(640, 480) + Coded.slice, mime = AVC)
        assertEquals(3, machines.last.got.size)
        assertEquals(3, machines.opened.size)
    }

    @Test fun whatIsLateIsNotShown() {
        decoder.attach(machines)
        // The phone was busy: of what came meanwhile only what stands from the last key frame on counts.
        round(Coded.vp8(640, 480), Coded.vp8Next(), Coded.vp8Next(), Coded.vp8(640, 480), Coded.vp8Next(), Coded.vp8Next())
        assertEquals(3, machines.last.got.size)
        assertEquals(listOf(2), machines.last.drawn)
        assertEquals(listOf(0, 1), machines.last.dropped)
    }

    @Test fun aPhoneThatIsTooSlowLosesPicturesAndGetsNoLater() {
        decoder.attach(machines)
        round(Coded.vp8(640, 480))
        machines.holds = true
        repeat(60) { round(Coded.vp8Next()) }
        assertTrue(machines.last.got.size <= 1 + ScreenDecoder.MAX_OWED)
        assertEquals(0, given.left)
        assertTrue(asks.isNotEmpty())
    }

    @Test fun aDecoderFromWhichNothingComesIsReplaced() {
        decoder.attach(machines)
        machines.noRoom = true
        repeat(100) { round(Coded.vp8(640, 480)) }
        assertEquals(1, machines.opened.first().released)
        machines.noRoom = false
        round(Coded.vp8(640, 480))
        assertEquals(Shown(640, 480), decoder.shown.value)
    }

    @Test fun aDecoderThatDiesIsFollowedByAnotherAndThenByThePlainOne() {
        decoder.attach(machines)
        var bad = 3
        machines.onPut = { if (bad-- > 0) error("codec exception") }
        repeat(4) { round(Coded.vp8(640, 480)); time += 1000 }
        assertEquals(listOf(false, false, true, true), machines.opened.map { it.plain })
        assertEquals(listOf(1, 1, 1, 0), machines.opened.map { it.released })
        assertEquals(Shown(640, 480), decoder.shown.value)
    }

    @Test fun onePhoneCannotIsSaidAndTriedAgainWhenAsked() {
        decoder.attach(machines)
        machines.onOpen = { throw IllegalArgumentException("no such codec") }
        machines.onRelease = { error("nor this") }
        repeat(20) { round(Coded.vp8(640, 480)); time += 1000 }
        assertEquals(Shown(broken = true), decoder.shown.value)
        val asked = asks.size
        repeat(20) { round(Coded.vp8(640, 480)); time += 1000 }
        assertEquals(asked, asks.size)
        machines.onOpen = {}
        ScreenDecoder.threads.set(ScreenDecoder.MAX_THREADS)
        try { decoder.again() } finally { ScreenDecoder.threads.set(0) }
        decoder.watch("w")
        decoder.watch("u")
        round(Coded.vp8(640, 480))
        assertEquals(Shown(640, 480), decoder.shown.value)
    }

    @Test fun aServerCannotHaveDecodersMadeWithoutEnd() {
        decoder.attach(machines)
        var opened = 0
        machines.onOpen = { opened++ }
        repeat(300) { round(Coded.vp8(640 + 2 * (it % 2), 480)) }
        assertTrue("$opened", opened in 2..ScreenDecoder.OPENS + 11)
    }

    @Test fun whatIsNotWatchedIsPassedOver() {
        decoder.attach(machines)
        given.add(Coded.vp8(640, 480), user = "w")
        round(Coded.vp8(800, 600))
        given.add(Coded.vp8(640, 480), user = "w")
        round(Coded.vp8Next())
        assertEquals(1, machines.opened.size)
        assertEquals(2, machines.last.got.size)
        decoder.watch("w")
        assertEquals(1, machines.last.released)
        assertEquals(Shown(), decoder.shown.value)
        given.add(Coded.vp8(640, 480), user = "w")
        round(Coded.vp8Next())
        assertEquals(Shown(640, 480), decoder.shown.value)
    }

    @Test fun withoutASurfaceNothingIsTakenOrAskedFor() {
        decoder.attach(machines)
        round(Coded.vp8(640, 480))
        decoder.detach()
        assertEquals(1, machines.last.released)
        time += 5000
        repeat(10) { round(Coded.vp8Next()) }
        assertEquals(10, given.left)
        assertTrue(asks.isEmpty())
        // Back again: the picture is asked for at once.
        decoder.attach(machines)
        round()
        assertEquals(1, asks.size)
        round(Coded.vp8Next())
        assertEquals(1, machines.opened.size)
        round(Coded.vp8(640, 480))
        assertEquals(Shown(640, 480), decoder.shown.value)
    }

    @Test(timeout = 20_000) fun aServerThatSendsNoiseEndsNothing() {
        val random = Random(3)
        val seeds = listOf(VP8 to Coded.vp8(640, 480), VP8 to Coded.vp8Next(), AVC to Coded.avc(1280, 720), AVC to Coded.slice)
        machines.onPut = { if (random.nextInt(10) == 0) error("codec exception") }
        machines.onOpen = { if (random.nextInt(4) == 0) error("no codec") }
        decoder.attach(machines)
        repeat(20_000) {
            val (mime, seed) = seeds.random(random)
            val d = seed.copyOf()
            if (random.nextBoolean()) d[random.nextInt(d.size)] = random.nextInt().toByte()
            given.add(d, mime, lost = random.nextInt(20) == 0)
            if (random.nextInt(3) == 0) decoder.step()
            if (random.nextInt(500) == 0) { decoder.detach(); decoder.attach(machines) }
            time += random.nextInt(40)
        }
        while (given.left > 0) decoder.step()
        assertTrue(asks.zipWithNext().count { (a, b) -> b - a < ScreenDecoder.ASK_MS } <= 100)
    }

    @Test(timeout = 20_000) fun theCoreIsAskedAndWithoutOneNobodySpins() {
        // Real time: Robolectric's clock stands still unless it is told.
        val at = System.nanoTime()
        assertNull(CorePictures.next(0))
        assertNull(CorePictures.next(60))
        assertTrue((System.nanoTime() - at) / 1_000_000 >= 55)
    }

    // --------------------------------------------------------------------------------- its thread

    @Test(timeout = 20_000) fun itsThreadComesAndGoes() {
        val before = ScreenDecoder.threads.get()
        val live = ScreenDecoder(given, {})
        live.watch("u")
        live.start()
        live.attach(machines)
        given.add(Coded.vp8(640, 480))
        while (!live.shown.value.picture) Thread.sleep(5)
        live.end()
        assertEquals(1, machines.last.released)
        while (ScreenDecoder.threads.get() > before) Thread.sleep(5)
        assertFalse(live.shown.value.broken)
    }

    @Test(timeout = 20_000) fun aDecoderThatNeverReturnsHoldsNobodyUp() {
        val before = ScreenDecoder.threads.get()
        val free = CountDownLatch(1)
        machines.onPut = { free.await() }
        val stuck = List(ScreenDecoder.MAX_THREADS - before) {
            val own = Given()
            ScreenDecoder(own, {}).also { d ->
                d.watch("u"); d.start(); d.attach(FakeMachines().apply { onPut = { free.await() } })
                own.add(Coded.vp8(640, 480))
                while (own.left > 0) Thread.sleep(5)
                Thread.sleep(50)
                val at = System.nanoTime()
                d.end()
                assertTrue((System.nanoTime() - at) / 1_000_000 < 2000)
            }
        }
        // So many are stuck that no more is begun.
        val next = ScreenDecoder(given, {})
        next.start()
        assertTrue(next.shown.value.broken)
        free.countDown()
        while (ScreenDecoder.threads.get() > before) Thread.sleep(5)
        next.again()
        assertFalse(next.shown.value.broken)
        next.end()
        assertTrue(stuck.isNotEmpty())
        assertNull(given.next(0))
    }
}
