package de.schatter.android

import de.schatter.android.core.Line
import de.schatter.android.core.Log
import de.schatter.android.core.Message
import de.schatter.android.core.Shut
import de.schatter.android.core.Unsent
import de.schatter.android.ui.chat.Reading
import de.schatter.android.ui.chat.Row
import de.schatter.android.ui.chat.Seen
import de.schatter.android.ui.chat.Stand
import de.schatter.android.ui.chat.hold
import de.schatter.android.ui.chat.rowsOf
import org.junit.Assert.assertEquals
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Test
import java.time.LocalDate
import java.time.ZoneOffset
import kotlin.system.measureNanoTime

/** What the message list works out before it draws. */
class RowsTest {
    private val noon = 1_766_664_000_000 // 25 December 2025, 12:00 UTC
    private fun message(seq: Long, author: String = "olivia", at: Long = noon + seq * 1000, meta: String? = null) =
        Message(seq = seq, id = "id$seq", channel = "c", author = author, content = "$seq", meta = meta, ts = at, at = at)

    private fun rows(vararg m: Message, line: Long? = null, more: Boolean = false, unsent: List<Unsent> = emptyList()) =
        rowsOf(Log(m.toList(), moreBefore = more, loaded = true), unsent, line, "me", ZoneOffset.UTC)

    private fun many(range: LongRange) = rowsOf(Log(range.map { message(it) }, loaded = true), emptyList(), null, "me", ZoneOffset.UTC)

    @Test
    fun aRunOfOneAuthorHasOneHead() {
        val r = rows(
            message(1), message(2), message(3, "mei"), message(4, "mei", at = noon + 6 * 60_000),
            message(5, "mei", at = noon + 6 * 60_000, meta = """{"re":"id1"}"""),
            message(6, "mei", at = noon + 6 * 60_000, meta = """{"cmds":["re"]}"""),
        )
        assertEquals(listOf("6", "5", "4", "3", "2", "1"), r.map { it.message.content })
        assertEquals(listOf(false, true, true, true, false, true), r.map { it.first })
    }

    @Test
    fun aDayBeginsWithItsFirstMessage() {
        val day = 24 * 3600_000L
        val r = rows(message(1), message(2), message(3, at = noon + day), message(4, at = noon + 3 * day), message(5, at = Long.MAX_VALUE / 2))
        assertEquals(listOf(true, true, true, false, true), r.map { it.day != null })
        assertEquals(LocalDate.of(2025, 12, 26), r[2].day)
        // Said with a clock that is a day behind the server's.
        val said = Unsent("x", "c", "hi", ts = noon - day)
        assertNull(rows(message(1), unsent = listOf(said)).first().day)
    }

    @Test
    fun theLineStandsAboveTheFirstUnreadMessageOfSomeoneElse() {
        val all = arrayOf(message(1), message(2, "me"), message(3), message(4))
        assertEquals("3", rows(*all, line = 1).single { it.line }.message.content)
        assertTrue(rows(*all, line = 1).single { it.line }.first)
        assertTrue(rows(*all, line = 4).none { it.line })
        // Unread from the first message held on: that is where it begins only if nothing is before it.
        assertEquals("1", rows(*all, line = 0).single { it.line }.message.content)
        assertTrue(rows(*all, line = 0, more = true).none { it.line })
    }

    @Test
    fun whatIsNotConfirmedStandsLastAndHasAKeyOfItsOwn() {
        val said = Unsent("id2", "c", "mine", ts = noon)
        val r = rows(message(1), message(2), unsent = listOf(said))
        assertEquals("mine", r.first().message.content)
        assertEquals(3, r.map { it.key }.toSet().size)
        val away = rowsOf(Log(listOf(message(1)), moreAfter = true, loaded = true), listOf(said), null, "me")
        assertEquals(1, away.size)
    }

    @Test
    fun theListIsHeldWhereItDoesNotHoldItself() {
        val old = many(1L..200)
        val seen = (50..60).map { Seen(old[it].key, it, (it - 50) * 40 - 10) }
        // Older ones above, or a page below: the list sees to that.
        assertNull(hold(old, many(-50L..200), seen))
        assertNull(hold(old, many(1L..250), seen))
        // Further than it looks.
        assertEquals(Stand(350, 10), hold(old, many(1L..500), seen))
        // The lowest is gone: the next one stays where it is.
        val gone = old.filterNot { it.key == seen[0].key || it.key == seen[1].key }
        assertEquals(Stand(50, -70), hold(old, gone, seen))
        // None is left: what stood there before them.
        val at = hold(old, many(1L..100), seen)!!
        assertEquals("100", many(1L..100)[at.index].message.content)
        assertEquals("101", many(101L..101).let { hold(old, it, seen.takeLast(1))!!; it[0].message.content })
        assertNull(hold(old, emptyList(), seen))
    }

    @Test
    fun changesComeToWhatTheCoreHolds() {
        val log = Log((1L..5).map { message(it) }, loaded = true)
        val next = log.changed(setOf("id2"), listOf(0, 2, 5), listOf(message(0), message(3, "mei"), message(6)), 6)!!
        assertEquals(listOf(0L, 1, 3, 4, 5, 6), next.map { it.seq })
        assertEquals("mei", next[2].author)
        // Something was missed: all of it is asked for, and nothing thrown.
        assertNull(log.changed(emptySet(), listOf(9), listOf(message(9)), 6))
        assertNull(log.changed(emptySet(), listOf(-1), listOf(message(9)), 6))
        assertNull(log.changed(emptySet(), emptyList(), emptyList(), 6))
        assertNull(log.changed(emptySet(), emptyList(), emptyList(), -1))
    }

    @Test
    fun theLineIsPutOnComingAndStays() {
        val r = Reading()
        // Opened with three unread, the newest in view a moment later.
        assertNull(r.look(5, 8, here = true, newest = false))
        assertEquals(5L, r.line)
        assertEquals(8L, r.look(5, 8, here = true, newest = true))
        assertNull(r.look(5, 8, here = true, newest = true))
        assertNull(r.look(8, 8, here = true, newest = true))
        assertEquals(5L, r.line)
        // Read as they come; further up they are not, and the line stays.
        assertEquals(9L, r.look(8, 9, here = true, newest = true))
        assertNull(r.look(9, 11, here = true, newest = false))
        assertEquals(5L, r.line)
        assertEquals(9L, r.seen)
        assertEquals(11L, r.look(9, 11, here = true, newest = true))
        // The app was put away: nothing is read, and the line is where it was left.
        assertNull(r.look(11, 13, here = false, newest = true))
        assertEquals(13L, r.look(11, 13, here = true, newest = true))
        assertEquals(11L, r.line)
    }

    @Test
    fun markedUnreadStaysSoUntilSomethingComes() {
        val r = Reading()
        assertNull(r.look(8, 8, here = true, newest = true))
        assertNull(r.line)
        assertNull(r.look(6, 8, here = true, newest = true))
        assertEquals(6L, r.line)
        assertNull(r.look(6, 8, here = true, newest = false))
        assertNull(r.look(6, 8, here = true, newest = true))
        assertEquals(9L, r.look(6, 9, here = true, newest = true))
    }

    /** As many as a log holds: well within the time of one picture on the screen. */
    @Test
    fun twoThousandMessagesAreQuick() {
        val log = Log((1L..2000).map { message(it, if (it % 7 < 3) "olivia" else "mei") }, loaded = true)
        var rows: List<Row> = emptyList()
        val seen = listOf(Seen("m:gone", 0, 0))
        fun once() {
            val next = log.changed(emptySet(), listOf(1000), listOf(message(1001)), 2000)!!
            val made = rowsOf(log.copy(messages = next), emptyList(), 1500, "me")
            hold(rows, made, seen)
            rows = made
        }
        repeat(50) { once() }
        val each = measureNanoTime { repeat(50) { once() } } / 50 / 1e6
        println("a change among 2000 messages: %.2f ms".format(each))
        assertTrue("$each ms", each < 16)
    }

    @Test
    fun whatHappenedStandsBetweenTheMessages() {
        fun line(after: Long, what: String = "device") = Line(after = after, what = what)
        fun at(vararg m: Message, lines: List<Line>, more: Boolean = false, later: Boolean = false, unsent: List<Unsent> = emptyList()) =
            rowsOf(Log(m.toList(), moreBefore = more, moreAfter = later, loaded = true, lines = lines), unsent, null, "me", ZoneOffset.UTC)
        val all = listOf(line(0, "let_in"), line(2), line(3, "a"), line(3, "b"))
        val r = at(message(1), message(2), message(3), lines = all)
        assertEquals(listOf(listOf("let_in"), emptyList(), listOf("device")), r.reversed().map { it.lines.map(Line::what) })
        assertEquals(listOf("a", "b"), r.first().after.map(Line::what))
        assertTrue("who writes after something stands with their name", r.first().first)
        // What is further up is not in view, nor what came after an older place.
        assertTrue(at(message(2), message(3), lines = all, more = true).last().lines.isEmpty())
        assertTrue(at(message(1), lines = all, later = true).first().after.isEmpty())
        // Before what is still on its way, and once.
        val waiting = at(message(3), lines = all.takeLast(2), unsent = listOf(Unsent("u", "c", "x", ts = noon)))
        assertEquals(listOf(0, 0), waiting.map { it.lines.size })
        assertEquals(2, waiting[1].after.size)
        assertTrue(waiting[0].first)
        assertEquals(2, at(lines = all.takeLast(2), unsent = listOf(Unsent("u", "c", "x", ts = noon))).single().lines.size)
    }

    @Test
    fun whatThisPhoneHasNoKeyForIsOneRow() {
        fun shut(seq: Long, at: Long = noon + seq * 1000) = message(seq, at = at).copy(shut = Shut.NO_KEY)
        val r = rows(shut(1), shut(2), message(3), shut(4), shut(5, noon + 24 * 3600_000), message(6, at = noon + 24 * 3600_000))
        assertEquals(listOf("id6", "id5", "id3", "id2"), r.map { it.message.id })
        assertEquals(listOf(listOf("id4", "id5"), listOf("id1", "id2")), r.filter { it.closed.isNotEmpty() }.map { it.closed })
        // The row keeps its name while older ones come to it, and a jump finds each in it.
        assertEquals("m:id2", r.last().key)
        assertTrue(r.last().holds("id1"))
        assertEquals(2, r.count { it.day != null })
    }
}
