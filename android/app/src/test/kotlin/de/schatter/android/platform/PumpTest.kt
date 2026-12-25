package de.schatter.android.platform

import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.RobolectricTestRunner
import org.robolectric.annotation.Config
import java.util.concurrent.CountDownLatch
import java.util.concurrent.TimeUnit
import java.util.concurrent.atomic.AtomicInteger

/** The thread that keeps a recorder or a player going. */
@RunWith(RobolectricTestRunner::class)
@Config(sdk = [36], application = android.app.Application::class)
class PumpTest {
    /** A line that lasts [lives] turns, each [millis] long. */
    private class Fake(private val lives: Int = Int.MAX_VALUE, private val millis: Long = 1) : Line {
        val halted = CountDownLatch(1)
        val closed = AtomicInteger()
        var turns = 0
        override fun pass(frame: FloatArray): Boolean {
            if (halted.await(millis, TimeUnit.MILLISECONDS)) return false
            return ++turns <= lives
        }
        override fun halt() = halted.countDown()
        override fun close() { closed.incrementAndGet() }
    }

    private fun CountDownLatch.soon() = assertTrue("in time", await(10, TimeUnit.SECONDS))
    private val frame = FloatArray(FRAME)

    @Test
    fun aLineThatDiesIsOpenedAgain() {
        val lines = java.util.Collections.synchronizedList(mutableListOf<Fake>())
        val third = CountDownLatch(3)
        val pump = Pump("test", { Fake(lives = 2).also { lines += it; third.countDown() } }, { it.pass(frame) })
        third.soon()
        pump.end()
        assertTrue(pump.join(5000))
        assertTrue("each was let go, once", lines.all { it.closed.get() == 1 })
    }

    @Test
    fun whatThrowsEndsNothing() {
        val opened = AtomicInteger()
        val works = CountDownLatch(1)
        val pump = Pump("test", {
            when (opened.incrementAndGet()) {
                1 -> throw UnsupportedOperationException("Cannot create AudioRecord")
                2 -> null
                else -> Fake()
            }
        }, { if (opened.get() == 3) throw IllegalStateException("dead") else { works.countDown(); it.pass(frame) } })
        works.soon()
        assertEquals(4, opened.get())
        pump.end()
        assertTrue(pump.join(5000))
    }

    @Test
    fun aLineThatWaitsIsLetGoAtTheEnd() {
        val line = Fake(millis = 60_000)
        val open = CountDownLatch(1)
        val pump = Pump("test", { line }, { open.countDown(); it.pass(frame) })
        open.soon()
        pump.end()
        assertTrue("does not wait the minute", pump.join(5000))
        assertEquals(1, line.closed.get())
    }

    @Test
    fun oneThatIsNotToBeHadIsToldAndNotTriedInAHurry() {
        val told = CountDownLatch(1)
        val opened = AtomicInteger()
        val pump = Pump("test", { opened.incrementAndGet(); null }, { it.pass(frame) }, { told.countDown() })
        assertFalse(told.await(500, TimeUnit.MILLISECONDS))
        told.soon()
        assertTrue("${opened.get()} times", opened.get() <= 6)
        pump.end()
        assertTrue(pump.join(5000))
    }

    @Test
    fun aLineThatDoesNotWaitKeepsNoCoreBusy() {
        val turns = AtomicInteger()
        val pump = Pump("test", { Fake() }, { turns.incrementAndGet(); true })
        Thread.sleep(500)
        assertTrue("${turns.get()} turns in half a second", turns.get() in 50..100)
        pump.end()
        assertTrue(pump.join(5000))
    }

    @Test
    fun aFrameIsWholeOrNotAtAll() {
        val steps = mutableListOf<Pair<Int, Int>>()
        assertTrue(whole(960) { from, left -> steps += from to left; minOf(left, 400) })
        assertEquals(listOf(0 to 960, 400 to 560, 800 to 160), steps)
        assertFalse("stopped", whole(960) { from, _ -> if (from == 0) 400 else 0 })
        assertFalse("gone", whole(960) { _, _ -> android.media.AudioRecord.ERROR_DEAD_OBJECT })
    }
}
