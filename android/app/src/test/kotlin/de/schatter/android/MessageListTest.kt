package de.schatter.android

import androidx.compose.foundation.background
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.height
import androidx.compose.runtime.CompositionLocalProvider
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.setValue
import androidx.compose.ui.Modifier
import androidx.compose.runtime.snapshots.Snapshot
import androidx.compose.ui.graphics.toPixelMap
import androidx.compose.ui.test.assertIsDisplayed
import androidx.compose.ui.test.captureToImage
import androidx.compose.ui.test.getBoundsInRoot
import androidx.compose.ui.test.junit4.v2.createComposeRule
import androidx.compose.ui.test.longClick
import androidx.compose.ui.test.onNodeWithContentDescription
import androidx.compose.ui.test.onNodeWithText
import androidx.compose.ui.test.performClick
import androidx.compose.ui.test.performTouchInput
import androidx.compose.ui.test.swipe
import androidx.compose.ui.test.swipeDown
import androidx.compose.ui.unit.Dp
import androidx.compose.ui.unit.dp
import androidx.lifecycle.compose.collectAsStateWithLifecycle
import androidx.test.core.app.ApplicationProvider
import com.github.takahirom.roborazzi.captureRoboImage
import androidx.compose.ui.test.onRoot
import de.schatter.android.core.Log
import de.schatter.android.core.Server
import de.schatter.android.ui.LocalApp
import de.schatter.android.ui.chat.ChatScreen
import de.schatter.android.ui.chat.MessageList
import de.schatter.android.ui.theme.SchatterTheme
import de.schatter.android.ui.theme.look
import org.junit.Assert.assertEquals
import org.junit.Assert.assertNotEquals
import org.junit.Assert.assertTrue
import org.junit.Rule
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.RobolectricTestRunner
import org.robolectric.annotation.Config
import org.robolectric.annotation.GraphicsMode
import kotlin.math.abs

/** The message list on a screen, with the core's updates written by hand. */
@RunWith(RobolectricTestRunner::class)
@GraphicsMode(GraphicsMode.Mode.NATIVE)
@Config(sdk = [36], qualifiers = "w411dp-h891dp-xhdpi", application = android.app.Application::class)
class MessageListTest {
    @get:Rule(order = Apps.FIRST) val apps = Apps()
    @get:Rule val compose = createComposeRule()
    private val door = ScriptDoor()
    private lateinit var app: AppState
    private var high by mutableStateOf(600.dp)

    private val server: Server get() = app.core.server(Water.URL)!!
    private val log: Log get() = server.logs[Water.GENERAL]!!

    private fun m(n: Int, author: String = if (n / 3 % 2 == 0) Water.olivia else Water.mei) = Water.message(n, author, "message $n.")

    private fun whole(range: IntRange, before: Boolean = false, after: Boolean = false) =
        """{"area":"chat","t":"log","server":"${Water.URL}","channel":"${Water.GENERAL}","messages":${range.map { m(it) }},"more_before":$before,"more_after":$after,"loaded":true}"""

    private fun changes(at: List<Int>, messages: List<String>, total: Int, gone: List<Int> = emptyList(), before: Boolean = false, after: Boolean = false) =
        """{"area":"chat","t":"changes","server":"${Water.URL}","channel":"${Water.GENERAL}","gone":${gone.map { "\"" + it.toString().padStart(32, '0') + "\"" }},"at":$at,"messages":$messages,"total":$total,"more_before":$before,"more_after":$after,"loaded":true}"""

    private fun channel(last: Int, read: Int) =
        """{"area":"server","t":"state","server":"${Water.URL}","channels":[{"id":"${Water.GENERAL}","name":"general","kind":"text","last_seq":$last,"read_seq":$read}]}"""

    /** Tells, and waits until it is drawn. */
    private fun tell(vararg updates: String, until: () -> Boolean) {
        updates.forEach(door::tell)
        compose.waitUntil(5000) { until() }
        compose.waitForIdle()
    }

    private fun show(range: IntRange, before: Boolean = false, after: Boolean = false, read: Int = range.last, screen: Boolean = false, first: () -> Unit = {}) {
        app = Water.app(ApplicationProvider.getApplicationContext(), door)
        app.store.set { it.copy(theme = "moss-dark") }
        door.tell(channel(range.last, read))
        door.tell(whole(range, before, after))
        compose.waitUntil(5000) { log.messages.size == range.count() && server.channel(Water.GENERAL)?.readSeq == read.toLong() }
        door.sent.clear()
        first()
        compose.setContent {
            CompositionLocalProvider(LocalApp provides app) {
                SchatterTheme("moss-dark", calm = true) {
                    val servers by app.core.servers.collectAsStateWithLifecycle()
                    val s = servers.first()
                    Column(Modifier.height(high).background(look.surface)) {
                        if (screen) ChatScreen(s, Water.GENERAL) else MessageList(s, Water.GENERAL, s.logs[Water.GENERAL] ?: Log(), Modifier.weight(1f))
                    }
                }
            }
        }
        compose.waitForIdle()
    }

    private fun node(n: Int) = compose.onNodeWithText("message $n.", substring = true)
    private fun bottom(n: Int): Dp = node(n).getBoundsInRoot().bottom
    private fun sent(t: String) = synchronized(door.sent) { door.sent.filter { "\"t\":\"$t\"" in it } }
    private fun same(a: Dp, b: Dp) = assertTrue("$a is not $b", abs((a - b).value) < 1.5f)

    private fun list() = compose.onNodeWithContentDescription("Messages in #general")

    private fun up(times: Int = 1) {
        repeat(times) { list().performTouchInput { swipeDown(durationMillis = 1000) } }
        compose.waitForIdle()
    }

    /** A message in view that is not at an edge. */
    private fun inView(range: IntRange) = range.first { n ->
        runCatching { node(n).getBoundsInRoot().let { it.top > 150.dp && it.bottom < high - 150.dp } }.getOrDefault(false)
    }

    @Test
    fun atTheNewestWhatComesPushesIn() {
        show(1..50)
        val was = bottom(50)
        tell(channel(51, 50), changes(listOf(50), listOf(m(51)), 51)) { log.messages.size == 51 }
        same(was, bottom(51))
        // It was seen: the server is told, once.
        compose.waitUntil(2000) { sent("read").isNotEmpty() }
        assertTrue("\"seq\":51" in sent("read").single())
        // The keyboard comes up: the newest stays above it.
        high = 320.dp
        compose.waitForIdle()
        node(51).assertIsDisplayed()
        same(high - (600.dp - was), bottom(51))
    }

    @Test
    fun furtherUpNothingMovesAndAButtonSaysHowManyAreNew() {
        show(101..150, before = true)
        up()
        val n = inView(101..150)
        val was = bottom(n)
        assertTrue(sent("place").isNotEmpty())
        // An older page, a newer message, one that is taken away below, one that changes.
        tell(changes((0..49).toList(), (51..100).map { m(it) }, 100, before = true)) { log.messages.size == 100 }
        same(was, bottom(n))
        tell(channel(152, 150), changes(listOf(100, 101), listOf(m(151), m(152)), 102, before = true)) { log.messages.size == 102 }
        same(was, bottom(n))
        tell(changes(emptyList(), emptyList(), 101, gone = listOf(149), before = true)) { log.messages.size == 101 }
        same(was, bottom(n))
        assertTrue(sent("read").isEmpty())
        compose.onNodeWithText("2 new messages").performClick()
        compose.waitForIdle()
        node(152).assertIsDisplayed()
        compose.onNodeWithText("2 new messages").assertDoesNotExist()
        assertTrue("\"seq\":152" in sent("read").single())
    }

    @Test
    fun pagesAreAskedForBeforeTheEndIsReached() {
        show(1..50, before = true, after = true)
        // Below there is more: this is not the newest, and it is asked for.
        assertTrue(sent("more").any { "\"newer\":true" in it })
        assertTrue(sent("more").none { "\"newer\":false" in it })
        compose.onNodeWithText("Jump to present").assertIsDisplayed()
        val was = bottom(50)
        tell(changes((50..99).toList(), (51..100).map { m(it) }, 100, before = true, after = true)) { log.messages.size == 100 }
        same(was, bottom(50))
        assertTrue(sent("read").isEmpty())
        // One page at a time, not all of them to the newest.
        assertEquals(1, sent("more").size)
        repeat(40) {
            if (sent("more").none { "\"newer\":false" in it }) list().performTouchInput { swipe(center, center.copy(y = bottom), 1000) }
        }
        assertTrue(sent("more").any { "\"newer\":false" in it })
        assertTrue(runCatching { node(1).assertIsDisplayed() }.isFailure)

        compose.onNodeWithText("Jump to present").performClick()
        assertEquals(1, sent("newest").size)
        tell(whole(451..500, before = true)) { !log.moreAfter }
        node(500).assertIsDisplayed()
        compose.onNodeWithText("Jump to present").assertDoesNotExist()
    }

    @Test
    fun aJumpGoesThereAndItLightsUp() {
        show(1..300)
        compose.runOnIdle { app.core.chat.around(Water.URL, Water.GENERAL, 40.toString().padStart(32, '0')) }
        compose.waitForIdle()
        node(40).assertIsDisplayed()
        assertEquals(null, app.core.chat.jump.value)
        // One that is not held: it is gone to when it comes, and the core has been asked.
        compose.runOnIdle { app.core.chat.around(Water.URL, Water.GENERAL, 900.toString().padStart(32, '0')) }
        assertEquals(2, sent("around").size)
        tell(whole(875..925, before = true, after = true)) { log.moreAfter }
        node(900).assertIsDisplayed()
        assertTrue(node(900).getBoundsInRoot().let { it.top > 200.dp && it.bottom < 500.dp })
        // One that is gone: the server's word, and no jump much later.
        compose.runOnIdle { app.core.chat.around(Water.URL, Water.GENERAL, "f".repeat(32)) }
        compose.waitForIdle()
        door.tell("""{"area":"server","t":"frame","server":"${Water.URL}","frame":{"t":"error","code":"not_found","message":"Message not found.","ref":"${"f".repeat(32)}"}}""")
        compose.waitUntil(5000) { app.nav.remark == "Message not found." }
        assertEquals(null, app.core.chat.jump.value)
    }

    @Test
    fun theMessageJumpedToIsLitForAMoment() {
        show(1..300)
        fun ground() = list().captureToImage().toPixelMap().let { p -> p[p.width - 4, p.height * 3 / 5 - 24] }
        val dark = ground()
        compose.mainClock.autoAdvance = false
        app.core.chat.around(Water.URL, Water.GENERAL, 40.toString().padStart(32, '0'))
        Snapshot.sendApplyNotifications()
        compose.mainClock.advanceTimeBy(500)
        assertNotEquals(dark, ground())
        compose.mainClock.advanceTimeBy(3000)
        assertEquals(dark, ground())
    }

    /** As a notification does it: the way there is known before the channel is on the screen. */
    @Test
    fun aJumpBeforeTheChannelIsOpenLightsUpToo() {
        var lit = false
        show(1..300) {
            compose.mainClock.autoAdvance = false
            app.core.chat.around(Water.URL, Water.GENERAL, 40.toString().padStart(32, '0'))
        }
        repeat(10) {
            compose.mainClock.advanceTimeBy(100)
            val p = list().captureToImage().toPixelMap()
            val grounds = (0 until p.height step 8).map { y -> p[p.width - 4, y] }.toSet()
            lit = lit || grounds.size > 1
        }
        node(40).assertIsDisplayed()
        assertTrue(lit)
    }

    @Test
    fun afterALossTheListStandsWhereItStood() {
        show(1..300)
        up(3)
        val n = inView(200..300)
        val was = bottom(n)
        // Read anew from the place on, much of what was below is not held.
        tell(whole(n - 15..n + 34, before = true, after = true)) { log.messages.size == 50 }
        same(was, bottom(n))
        // The message one was at is gone as well.
        tell(whole(n + 1..n + 50, before = true, after = true)) { log.messages.first().seq == n + 1L }
        node(n + 1).assertIsDisplayed()
    }

    @Test
    fun theLineOfWhatIsUnreadStays() {
        show(1..50, read = 47)
        val line = compose.onNodeWithText("New messages")
        line.assertIsDisplayed()
        assertTrue(line.getBoundsInRoot().bottom <= node(48).getBoundsInRoot().top + 8.dp)
        assertTrue("\"seq\":50" in sent("read").single())
        tell(channel(50, 50)) { server.channel(Water.GENERAL)?.readSeq == 50L }
        line.assertIsDisplayed()
        // Not while something covers the chat.
        compose.runOnIdle { app.nav.to(de.schatter.android.ui.Place.Inbox) }
        compose.waitForIdle()
        tell(channel(51, 50), changes(listOf(50), listOf(m(51)), 51)) { log.messages.size == 51 }
        assertEquals(1, sent("read").size)
        compose.runOnIdle { app.nav.back() }
        compose.waitForIdle()
        assertEquals(listOf("50", "51"), sent("read").map { it.substringAfter("seq\":").trimEnd('}') })
    }

    @Test
    fun whatIsNotConfirmedIsThereWithWhatOneCanDo() {
        show(1..300)
        up(2)
        fun unsent(failed: String?) = """{"area":"chat","t":"unsent","server":"${Water.URL}","messages":[{"id":"${"a".repeat(32)}","channel":"${Water.GENERAL}","content":"On my way","meta":null,"ts":${Water.AT + 300 * 60_000L},"blocks":[{"t":"p","c":[{"t":"text","text":"On my way"}]}],"failed":${failed?.let { "\"$it\"" }}}]}"""
        // Whoever says something is at the newest again.
        compose.runOnIdle { app.core.chat.say(Water.URL, Water.GENERAL, "On my way") }
        tell(unsent(null)) { server.unsent.size == 1 }
        val own = compose.onNodeWithContentDescription("Gus: On my way")
        own.assertIsDisplayed()
        own.performTouchInput { longClick() }
        compose.waitForIdle()
        assertTrue(app.nav.sheets.isEmpty())
        tell(unsent("core.conn.lostMessage")) { server.unsent[0].failed != null }
        compose.onNodeWithText("Connection lost before the server confirmed this message.").assertIsDisplayed()
        compose.onNodeWithText("Discard").performClick()
        assertEquals(1, sent("discard").size)
        compose.onNodeWithText("Send again").performClick()
        assertEquals(1, sent("again").size)
        // Confirmed: it is there once, at once.
        val mine = Water.message(301, Water.gus, "On my way").replace(301.toString().padStart(32, '0'), "a".repeat(32))
        tell(changes(listOf(300), listOf(mine), 301)) { log.messages.size == 301 }
        assertTrue(server.unsent.isEmpty())
        compose.onNodeWithText("On my way", substring = true).assertIsDisplayed()
    }

    /** Said while one reads further up: back at the newest, whatever else happens or does not. */
    @Test
    fun whoeverSaysSomethingIsAtTheNewest() {
        show(1..300)
        up(2)
        assertTrue(runCatching { node(300).assertIsDisplayed() }.isFailure)
        compose.runOnIdle { app.core.chat.say(Water.URL, Water.GENERAL, "On my way") }
        compose.waitForIdle()
        node(300).assertIsDisplayed()
    }

    @Test
    fun aLogThatDoesNotFitIsAskedForAnew() {
        show(1..50, screen = true)
        assertEquals(1, sent("open").count { Water.GENERAL in it })
        door.tell(changes(listOf(70), listOf(m(70)), 71))
        compose.waitUntil(5000) { sent("open").count { Water.GENERAL in it } == 2 }
        assertEquals(50, log.messages.size)
    }

    /** A log as long as they get, and changes one after the other. */
    @Test
    fun aLongLogStaysQuick() {
        show(1..2000)
        up()
        val n = inView(1900..2000)
        val was = bottom(n)
        val since = System.nanoTime()
        repeat(100) { door.tell(changes(listOf(n - 40), listOf(Water.message(n - 39, Water.olivia, "edited $it")), 2000)) }
        tell { log.messages[n - 40].content == "edited 99" }
        val each = (System.nanoTime() - since) / 1e6 / 100
        println("a change told and drawn among 2000: %.2f ms".format(each))
        same(was, bottom(n))
        assertTrue("$each ms", each < 100)
    }

    // --- pictures of it, for a person to look at

    private fun shot(name: String) = compose.onRoot().captureRoboImage("screenshots/$name.png")

    @Test fun pictureOfTheLine() { high = 891.dp; show(1..50, read = 46, screen = true); shot("list-unread") }

    @Test
    fun pictureFurtherUp() {
        high = 891.dp
        show(1..50, before = true, screen = true)
        up()
        tell(channel(52, 50), changes(listOf(50, 51), listOf(m(51), m(52)), 52, before = true)) { log.messages.size == 52 }
        shot("list-away")
    }
}
