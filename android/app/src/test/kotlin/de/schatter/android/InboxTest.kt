package de.schatter.android

import android.content.Context
import androidx.test.core.app.ApplicationProvider
import de.schatter.android.core.WireJson
import de.schatter.android.platform.INBOX_MAX
import de.schatter.android.platform.Inbox
import de.schatter.android.platform.InboxEntry
import de.schatter.android.platform.InboxKind
import de.schatter.android.platform.MINE_MAX
import de.schatter.android.platform.Mine
import de.schatter.android.platform.parseInbox
import de.schatter.android.platform.readWhere
import de.schatter.android.platform.with
import de.schatter.android.platform.without
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Dispatchers
import org.junit.Assert.assertEquals
import org.junit.Assert.assertNotEquals
import org.junit.Assert.assertNotNull
import org.junit.Assert.assertNull
import org.junit.Assert.assertSame
import org.junit.Assert.assertTrue
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.RobolectricTestRunner
import org.robolectric.annotation.Config

/** The bell's list, held to the web client's own cases (client/scripts/inbox.check.mjs). */
@RunWith(RobolectricTestRunner::class)
@Config(sdk = [36], application = android.app.Application::class)
class InboxTest {
    private val now = System.currentTimeMillis()
    private val a = "a".repeat(64)
    private val b = "b".repeat(64)
    private val base = "https://chat.example"
    private fun mention(msg: String, at: Long = now, base: String = this.base) = InboxEntry(InboxKind.MENTION, base, "general1234567890", msg, a, text = "hello $msg", at = at)
    private fun reaction(msg: String, from: String = a, emoji: String = "👍") = InboxEntry(InboxKind.REACTION, base, "general1234567890", msg, from, emoji, "what I wrote", now)

    @Test fun newestFirstAndEachOnce() {
        var list = emptyList<InboxEntry>().with(mention("m1", now - 2), now).with(mention("m2", now - 1), now)
        assertEquals(listOf("m2", "m1"), list.map { it.msg })
        list = list.readWhere { true }.with(mention("m1"), now)
        assertEquals(listOf("m1", "m2"), list.map { it.msg })
        assertEquals(listOf(false, true), list.map { it.read })
        // A reaction is one per person, message and emoji.
        for (r in listOf(reaction("m3"), reaction("m3"), reaction("m3", b), reaction("m3", emoji = "🎉"))) list = list.with(r, now)
        assertEquals(3, list.count { it.kind == InboxKind.REACTION })
        assertNotEquals(reaction("m3").key, mention("m3").key)
    }

    @Test fun theSameListWhereNothingChanges() {
        val list = listOf(mention("m1").copy(read = true))
        assertSame(list, list.readWhere { true })
        assertSame(list, list.without { false })
    }

    @Test fun theListHasAnEndAndNoServerTakesItAll() {
        val other = "https://other.example"
        var list = emptyList<InboxEntry>()
        for (i in 0 until 10) list = list.with(mention("a$i", now - 5000 + i), now)
        for (i in 0 until INBOX_MAX * 2) list = list.with(mention("b$i", now - 1000 + i, other), now)
        assertEquals(INBOX_MAX, list.size)
        assertEquals("the quiet server keeps its entries", 10, list.count { it.base == base })
        assertEquals("b${INBOX_MAX * 2 - 1}", list[0].msg)
        assertTrue("the busy one lost its oldest", list.none { it.msg == "b0" })
    }

    @Test fun whatHasNotTheShapeIsNotAdded() {
        val list = listOf(mention("m1"))
        for (bad in listOf(
            mention("m9").copy(from = "nothex"), mention("has space"), mention(""), mention("m9").copy(channel = "../x"),
            mention("m9", base = "javascript:alert(1)"), mention("m9").copy(emoji = "👍"), mention("m9", now + 3_600_000), mention("m9", -1),
            reaction("m9", emoji = ""), reaction("m9", emoji = "x".repeat(65)), mention("m9").copy(kind = InboxKind.POKE),
        )) {
            assertNull("$bad", bad.checked(now))
            assertSame(list, list.with(bad, now))
        }
        assertNotNull(InboxEntry(InboxKind.POKE, base, "", "p1", a, at = now).checked(now))
        assertEquals(140, emptyList<InboxEntry>().with(mention("long").copy(text = "x".repeat(5000)), now)[0].text.length)
    }

    @Test fun whatWasKeptIsNotTrusted() {
        fun parse(json: String) = parseInbox(WireJson.parseToJsonElement(json), now)
        assertEquals(emptyList<InboxEntry>(), parseInbox(null, now))
        assertEquals(emptyList<InboxEntry>(), parse("""{"length":3}"""))
        val s = { msg: String, at: Long, from: String -> """{"kind":"mention","base":"$base","channel":"c","msg":"$msg","from":$from,"at":$at,"read":false,"key":"r forged"}""" }
        val kept = parse("""[${s("s1", now - 5, "\"$a\"")}, null, 7, ${s("s2", now, "1")}, ${s("s3", now - 1, "\"$a\"")}, ${s("s1", now - 9, "\"$a\"")}, {"kind":"other"}]""")
        assertEquals(listOf("s3", "s1"), kept.map { it.msg })
        assertEquals("m $base s3", kept[0].key)
        assertEquals(INBOX_MAX, parse((0 until 5000).joinToString(",", "[", "]") { s("h$it", now - it, "\"$a\"") }).size)
    }

    @Test fun itIsKeptForWhomItWasMeant() {
        val context = ApplicationProvider.getApplicationContext<Context>()
        val scope = CoroutineScope(Dispatchers.Main.immediate)
        fun opened() = Inbox(context, scope)
        opened().apply {
            meantFor(base, a)
            add(mention("m1"))
            for (i in 0..MINE_MAX) noteMine(base, Mine("own$i", "c", "words"))
            save()
        }
        opened().apply {
            assertEquals(1, unread)
            meantFor(base, a)
            assertEquals(1, entries.size)
            assertNull("the oldest gave way", mine(base, "own0"))
            assertEquals("words", mine(base, "own1")?.text)
            // Someone else goes there now.
            meantFor(base, b)
            assertEquals(0, entries.size)
            assertNull(mine(base, "own1"))
            save()
        }
        opened().apply {
            assertEquals(0, entries.size)
            add(mention("m2"))
            keepOnly(setOf("https://other.example"))
            assertEquals("the server was removed", 0, entries.size)
        }
    }
}
