package de.schatter.android

import android.content.Context
import androidx.test.core.app.ApplicationProvider
import de.schatter.android.core.Channel
import de.schatter.android.core.ChannelKind
import de.schatter.android.core.Dm
import de.schatter.android.core.Member
import de.schatter.android.core.Message
import de.schatter.android.core.NativeDoor
import de.schatter.android.core.Server
import de.schatter.android.core.ServerInfo
import de.schatter.android.core.WireJson
import de.schatter.android.platform.Bell
import de.schatter.android.platform.News
import de.schatter.android.platform.clean
import de.schatter.android.platform.hasChat
import de.schatter.android.platform.linkLabel
import de.schatter.android.platform.newsOf
import de.schatter.android.platform.notifyLevel
import de.schatter.android.platform.wordsOf
import de.schatter.android.ui.Words
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Before
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.RobolectricTestRunner
import org.robolectric.annotation.Config

/** What wants attention and what is said of it, by the rules of the web client. */
@RunWith(RobolectricTestRunner::class)
@Config(sdk = [36], application = android.app.Application::class)
class AttentionTest {
    private val me = "a".repeat(64)
    private val olivia = "b".repeat(64)
    private val server = Server(
        "https://chat.example", me = Member(me, "Gus"),
        info = ServerInfo("f".repeat(64), "Still Water", features = listOf("voice_text")),
        channels = listOf(Channel("general", "general", ChannelKind.TEXT), Channel("lounge", "Lounge", ChannelKind.VOICE)),
        dms = listOf(Dm("dm", olivia)),
        members = mapOf(olivia to Member(olivia, "Olivia")),
    )

    private fun message(channel: String = "general", author: String = olivia, content: String = "hello", meta: String? = null, verified: Boolean = true) =
        Message(1, "m1", channel, author, content, meta, 0, 0, verified = verified, blocks = WireJson.decodeFromString(NativeDoor.ask("markup", content)!!))

    private val mention = """{"at":["$me"]}"""

    @Before fun words() {
        Words.load(ApplicationProvider.getApplicationContext<Context>().assets)
        Words.use("en")
    }

    @Test fun aChannelsOwnLevelComesBeforeTheServers() {
        assertEquals("mentions", server.notifyLevel("general"))
        assertEquals("all", server.copy(prefs = mapOf("server" to "all")).notifyLevel("general"))
        assertEquals("none", server.copy(prefs = mapOf("server" to "all", "general" to "none")).notifyLevel("general"))
        // Someone writing to us directly is always worth telling, unless that very conversation is muted.
        assertEquals("all", server.copy(prefs = mapOf("server" to "none")).notifyLevel("dm"))
        assertEquals("none", server.copy(prefs = mapOf("dm" to "none")).notifyLevel("dm"))
        // What a server makes up is no level.
        assertEquals("mentions", server.copy(prefs = mapOf("server" to "LOUD", "general" to "")).notifyLevel("general"))
    }

    @Test fun whatAMessageIsToUs() {
        val all = server.copy(prefs = mapOf("server" to "all"))
        val none = server.copy(prefs = mapOf("server" to "none"))
        assertEquals(News(ping = false, list = false, tell = false), server.newsOf(message(), false))
        assertEquals(News(ping = true, list = true, tell = true), server.newsOf(message(meta = mention), false))
        assertEquals(News(ping = true, list = true, tell = true), server.newsOf(message(meta = """{"all":true}"""), false))
        assertEquals(News(ping = true, list = true, tell = true), server.newsOf(message(meta = """{"here":true}"""), false))
        assertEquals(News(ping = false, list = false, tell = true), all.newsOf(message(), false))
        assertEquals(News(ping = true, list = false, tell = false), none.newsOf(message(meta = mention), false))
        // In a conversation every message is meant for us.
        assertEquals(News(ping = true, list = true, tell = true), none.newsOf(message("dm"), false))
        assertEquals(News(ping = true, list = false, tell = false), none.copy(prefs = mapOf("dm" to "none")).newsOf(message("dm"), false))
    }

    @Test fun whatRaisesNothing() {
        val m = message(meta = mention)
        assertNull("seen", server.newsOf(m, true))
        assertNull("our own", server.newsOf(message(author = me, meta = mention), false))
        assertNull("nobody signed it", server.newsOf(message(meta = mention, verified = false), false))
        assertNull("blocked", server.copy(blocked = setOf(olivia)).newsOf(m, false))
        assertNull("no channel of ours", server.newsOf(message("elsewhere", meta = mention), false))
        assertNull("who are we", server.copy(me = null).newsOf(m, false))
        assertTrue(server.hasChat("lounge"))
        assertNull("nothing is written there", server.copy(info = server.info!!.copy(features = emptyList())).newsOf(message("lounge", meta = mention), false))
    }

    @Test fun aMentionIsWhatItsAuthorSigned() {
        // The server's own word for it counts for nothing, nor does what is not the shape of it.
        assertFalse(server.newsOf(message().copy(ping = true), false)!!.ping)
        for (odd in listOf("", "[", "[]", "7", "null", """{"at":"$me"}""", """{"at":[7,null,["$me"]]}""", """{"all":"yes"}""", """{"at":["$olivia"]}"""))
            assertFalse(odd, server.newsOf(message(meta = odd), false)!!.ping)
    }

    @Test fun theWordsOfAMessage() {
        assertEquals("a b @Olivia ▒▒▒ x", server.wordsOf(message(content = "**a**   *b*\n<@$olivia> ||the end|| `x`"), 200))
        val file = """{"h":"${"0".repeat(64)}","n":"holiday.jpg","s":1}"""
        assertEquals("📎 holiday.jpg", server.wordsOf(message(content = "", meta = """{"files":[$file]}"""), 200))
        assertEquals("📎 2 files", server.wordsOf(message(content = "", meta = """{"files":[$file,$file]}"""), 200))
        assertEquals("", server.wordsOf(message(content = "", meta = "{"), 200))
        // A host that only looks like another one.
        assertEquals("https://xn--80ak6aa92e.com/x", linkLabel("https://аррӏе.com/x"))
        assertEquals("https://example.org/ü", linkLabel("https://example.org/ü"))
    }

    @Test fun textIsCutAndCleaned() {
        assertEquals("a b", clean("  a\n\n b  ", 140))
        assertEquals("evil gpj.exe", clean("evil \u202Egpj.exe\u0000\u001b", 140))
        val cut = clean("😀".repeat(5000), 140)
        assertEquals(140, cut.codePointCount(0, cut.length))
        assertTrue(cut.endsWith("😀…"))
        assertEquals("", clean("\u202e \u0007", 10))
    }

    @Test fun aServerRingsAFewTimesAndThenOnceAMinute() {
        val bell = Bell(few = 3, refill = 60_000, gap = 5_000)
        assertTrue(bell.rings("a", null, 0))
        assertFalse("the same conversation, at once", bell.rings("a", 0, 1_000))
        assertTrue(bell.rings("a", 0, 5_000))
        assertTrue(bell.rings("a", null, 5_000))
        assertFalse("used up, whatever the conversation", bell.rings("a", null, 6_000))
        assertTrue("another server is another matter", bell.rings("b", null, 6_000))
        assertTrue("a minute later", bell.rings("a", null, 61_000))
        assertFalse(bell.rings("a", null, 62_000))
        bell.rest()
        assertTrue("the person has looked", bell.rings("a", null, 62_000))
    }
}
