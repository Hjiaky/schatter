package de.schatter.android

import android.os.Looper
import androidx.compose.runtime.CompositionLocalProvider
import androidx.compose.ui.Modifier
import androidx.compose.foundation.background
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.padding
import androidx.compose.ui.platform.LocalDensity
import androidx.compose.ui.test.assertCountEquals
import androidx.compose.ui.test.junit4.v2.createComposeRule
import androidx.compose.ui.test.longClick
import androidx.compose.ui.test.onAllNodesWithText
import androidx.compose.ui.test.onAllNodesWithContentDescription
import androidx.compose.ui.test.onNodeWithContentDescription
import androidx.compose.ui.test.onNodeWithText
import androidx.compose.ui.test.onRoot
import androidx.compose.ui.test.performClick
import androidx.compose.ui.test.performImeAction
import androidx.compose.ui.test.performScrollTo
import androidx.compose.ui.test.performTextInput
import androidx.compose.ui.test.performTouchInput
import androidx.compose.ui.unit.Density
import androidx.compose.ui.unit.dp
import androidx.test.core.app.ApplicationProvider
import com.github.takahirom.roborazzi.captureRoboImage
import de.schatter.android.core.Server
import de.schatter.android.core.Status
import de.schatter.android.core.WireJson
import de.schatter.android.core.block
import de.schatter.android.core.conversationWith
import de.schatter.android.core.conversations
import de.schatter.android.core.mentions
import de.schatter.android.core.Dm
import de.schatter.android.core.putAway
import de.schatter.android.core.takeDms
import de.schatter.android.core.text
import de.schatter.android.platform.Settings
import de.schatter.android.ui.LocalApp
import de.schatter.android.ui.Nav
import de.schatter.android.ui.Place
import de.schatter.android.ui.Root
import de.schatter.android.ui.shell.DmSettings
import de.schatter.android.ui.shell.dmHindrance
import de.schatter.android.ui.theme.SchatterTheme
import de.schatter.android.ui.theme.look
import kotlinx.coroutines.launch
import kotlinx.serialization.json.JsonObject
import kotlinx.serialization.json.jsonObject
import org.junit.After
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Before
import org.junit.Rule
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.RobolectricTestRunner
import org.robolectric.Shadows.shadowOf
import org.robolectric.annotation.Config
import org.robolectric.annotation.GraphicsMode
import java.io.File
import java.nio.file.Files

/** Conversations on `Still Water` and on a second server, where two people are called Mei. */
private object Harbor {
    const val URL = "https://harbor.example"
    val mei = "1a2b3c4d".padEnd(64, '7')
    val other = "9f8e7d6c".padEnd(64, '7')
    val ada = "4".repeat(64)
    val gone = "5".repeat(64)
    val MEI = channel(1)
    val OTHER = channel(2)
    val ADA = channel(3)
    val GONE = channel(4)
    val NEW = channel(9)

    fun channel(n: Int) = "$n".repeat(32)
    fun dm(channel: String, peer: String, last: Long, read: Long?, archived: Long? = null) =
        """{"channel":"$channel","peer":"$peer","last_seq":$last,"read_seq":$read,"archived":$archived}"""

    val all = listOf(dm(MEI, mei, 12, 12), dm(OTHER, other, 20, 14), dm(ADA, ada, 7, 7, 7), dm(GONE, gone, 5, 5))

    fun dms(url: String, vararg dms: String) = """{"area":"server","t":"state","server":"$url","dms":[${dms.joinToString(",")}]}"""

    fun state(vararg dms: String = all.toTypedArray()): String {
        val me = Water.member(Water.gus, "Gus", "regular")
        val people = listOf(me, Water.member(mei, "Mei"), Water.member(other, "mei", online = false), Water.member(ada, "Ada Kowalczyk-Oberhuber von der Lindenallee"))
        return """{"area":"server","t":"state","server":"$URL","me":$me,"info":{"id":"${"e".repeat(64)}","name":"Harbor","features":${Water.FEATURES}},
            "channels":[],"dms":[${dms.joinToString(",")}],"groups":[],"members":[${people.joinToString(",")}],"former":{"$gone":"Bo"},"voice":[]}"""
    }

    fun online(blocked: String = "") = """{"area":"server","t":"online","server":"$URL","id":"${"e".repeat(64)}","who":"${Water.gus}","prefs":{},"blocked":[$blocked],"dm_open":true}"""

    fun ready() = """{"area":"server","t":"status","server":"$URL","status":"ready","tries":1,"changed":false}"""

    fun came(channel: String, author: String, seq: Int, url: String = URL, verified: Boolean = true) =
        """{"area":"chat","t":"came","server":"$url","message":{"seq":$seq,"id":"m$seq","channel":"$channel","author":"$author","content":"x","ts":1,"at":1,"verified":$verified}}"""

    fun error(code: String, message: String, ref: String? = null) =
        """{"area":"server","t":"frame","server":"$URL","frame":{"t":"error","code":"$code","message":"$message"${if (ref == null) "" else ""","ref":"$ref""""}}}"""
}

private fun waiting(s: Server) = s.dms.sumOf(s::mentions)
private fun unread(s: Server) = s.dms.any { d: Dm -> s.unread(d) }

/** The conversation on the screen: its server and its channel. */
private fun AppState.opened(): Pair<String, String>? {
    val s = nav.server?.let(core::server)?.takeIf { nav.dms } ?: return null
    return channelOf(s)?.takeIf { s.dm(it) != null }?.let { s.address to it }
}

@RunWith(RobolectricTestRunner::class)
@GraphicsMode(GraphicsMode.Mode.NATIVE)
@Config(sdk = [36], qualifiers = "w411dp-h891dp-xhdpi", application = android.app.Application::class)
class ConversationsTest {
    @get:Rule(order = Apps.FIRST) val apps = Apps()
    @get:Rule val compose = createComposeRule()
    private val door = ScriptDoor()
    private lateinit var app: AppState
    private val dark: (Settings) -> Settings = { it.copy(theme = "moss-dark", language = "en") }
    private val german: (Settings) -> Settings = { it.copy(theme = "moss-light", language = "de") }

    private fun harbor(): Server = app.core.server(Harbor.URL)!!

    private fun start(two: Boolean = true, scale: Float = 1f, settings: (Settings) -> Settings = dark) {
        app = Water.app(ApplicationProvider.getApplicationContext(), door)
        app.store.set(settings)
        if (two) for (u in listOf(Harbor.online(), Harbor.state(), Harbor.ready())) door.tell(u)
        until { !two || app.core.server(Harbor.URL)?.ready == true }
        compose.setContent {
            val density = LocalDensity.current
            CompositionLocalProvider(LocalDensity provides Density(density.density, scale)) { Root(app) }
        }
    }

    private fun tell(vararg updates: String, done: () -> Boolean) {
        updates.forEach(door::tell)
        until(done)
    }

    private fun until(done: () -> Boolean) = compose.waitUntil(5000) { shadowOf(Looper.getMainLooper()).idle(); done() }

    private fun drawer() {
        compose.runOnUiThread { app.openDms(); app.nav.drawer = Nav.Drawer.NAV }
        settle()
    }

    private fun settle() {
        compose.mainClock.advanceTimeBy(1000)
        compose.waitForIdle()
    }

    /** The requests sent, without what the chat on the screen asks for. */
    private fun asked(): List<JsonObject> = door.sent.map { WireJson.parseToJsonElement(it).jsonObject }
        .filter { it.text("t") == "ask" }.map { it.getValue("request").jsonObject }

    private fun request(text: String) = WireJson.parseToJsonElement(text).jsonObject

    private fun shot(name: String) {
        settle()
        compose.onRoot().captureRoboImage("screenshots/conversations-$name.png")
    }

    // --------------------------------------------------------------- what is known

    @Test
    fun whatIsPutAwayComesBackWithANewMessage() {
        start()
        assertEquals(listOf(Harbor.OTHER, Harbor.MEI, Harbor.GONE), harbor().conversations().map { it.channel })
        assertEquals(listOf(Harbor.ADA), harbor().conversations(putAway = true).map { it.channel })
        tell(Harbor.dms(Harbor.URL, Harbor.dm(Harbor.ADA, Harbor.ada, 40, 7, 7))) { harbor().dms.size == 1 }
        assertEquals(listOf(Harbor.ADA), harbor().conversations().map { it.channel })
    }

    @Test
    fun whatStandsInTheWayIsSaid() {
        start()
        assertNull(dmHindrance(harbor(), Harbor.MEI))
        assertNull(dmHindrance(harbor(), "no conversation"))
        assertTrue(dmHindrance(harbor(), Harbor.GONE)!!.startsWith("Bo is no longer a member"))
        val said = app.core.chat.say(Harbor.URL, Harbor.MEI, "hello")
        // Refused for another reason, or something else refused: nothing is in the way.
        tell(Harbor.error("rate_limited", "Slow down.", said), Harbor.error("blocked", "No.", "f".repeat(32)), Harbor.error("blocked", "No.", said)) { harbor().undelivered.isNotEmpty() }
        assertEquals("Your last message to Mei could not be delivered.", dmHindrance(harbor(), Harbor.MEI))
        tell(Harbor.came(Harbor.MEI, Harbor.mei, 50)) { harbor().undelivered.isEmpty() }
        tell("""{"area":"server","t":"frame","server":"${Harbor.URL}","frame":{"t":"dm_settings","blocked":["${Harbor.mei}"],"dm_open":false}}""") { !harbor().dmOpen }
        assertEquals("You have blocked Mei.", dmHindrance(harbor(), Harbor.MEI))
    }

    // ------------------------------------------------------------------ what is sent

    @Test
    fun aPersonIsFoundOverAllServersAndWrittenTo() {
        start()
        drawer()
        compose.onNodeWithContentDescription("New direct message").performClick()
        settle()
        // Oneself is on no list, and someone gone neither.
        compose.onAllNodesWithText("Bo").assertCountEquals(1) // in the drawer behind
        compose.onNodeWithContentDescription("Find a member").performTextInput("JONAS")
        settle()
        compose.onNodeWithContentDescription("Find a member").performImeAction()
        until { asked().any { it.text("t") == "dm_open" } }
        assertEquals(request("""{"t":"dm_open","user":"${Water.jonas}"}"""), asked().last { it.text("t") == "dm_open" })
        assertTrue(app.nav.sheets.isEmpty())
        val opened = Harbor.channel(6)
        tell(Harbor.dms(Water.URL, Harbor.dm(Water.DM, Water.olivia, 3, 2), Harbor.dm(opened, Water.jonas, 0, null))) { app.opened() == Water.URL to opened }
        assertTrue(app.nav.dms)
        assertEquals(Nav.Drawer.NONE, app.nav.drawer)
        // The one there is already opens at once, and asks for nothing.
        compose.runOnUiThread { app.openDm(Harbor.URL, Harbor.mei) }
        assertEquals(Harbor.URL to Harbor.MEI, app.opened())
        assertEquals(1, asked().count { it.text("t") == "dm_open" })
    }

    @Test
    fun whoTakesNoMessagesIsSaid() {
        start()
        tell(Harbor.state(Harbor.dm(Harbor.MEI, Harbor.mei, 1, 1))) { harbor().dms.size == 1 }
        compose.runOnUiThread { app.openDm(Harbor.URL, Harbor.ada) }
        until { asked().any { it.text("t") == "dm_open" } }
        tell(Harbor.error("blocked", "This person does not take direct messages.")) { app.nav.remark != null }
        assertEquals("This person does not take direct messages.", app.nav.remark)
        assertNull(app.opened())
        // One that is there later, from another device, opens nothing by itself.
        tell(Harbor.state(Harbor.dm(Harbor.ADA, Harbor.ada, 1, 1))) { harbor().conversationWith(Harbor.ada) != null }
        settle()
        assertNull(app.opened())
    }

    @Test
    fun aLongPressDoesWhatThereIsToDo() {
        start()
        drawer()
        fun pick(row: String, item: String) {
            compose.onNodeWithText(row).performTouchInput { longClick() }
            settle()
            compose.onNodeWithText(item).performClick()
            settle()
        }
        pick("mei", "Mark as read")
        val read = door.sent.map { WireJson.parseToJsonElement(it).jsonObject }.last { it.text("t") == "read" }
        assertEquals(request("""{"area":"chat","t":"read","server":"${Harbor.URL}","channel":"${Harbor.OTHER}","seq":20}"""), read)
        pick("mei", "Archive (a new message brings it back)")
        assertEquals(request("""{"t":"dm_archive","channel":"${Harbor.OTHER}","on":true,"seq":20}"""), asked().last())
        pick("mei", "Block")
        assertEquals(request("""{"t":"block","user":"${Harbor.other}","on":true}"""), asked().last())
        assertTrue(app.nav.sheets.isEmpty())
        // The archive is folded until it is pressed.
        compose.onAllNodesWithText("Ada", substring = true).assertCountEquals(0)
        compose.onNodeWithText("Archived").performClick()
        settle()
        pick("Ada Kowalczyk-Oberhuber von der Lindenallee", "Unarchive")
        assertEquals(request("""{"t":"dm_archive","channel":"${Harbor.ADA}","on":false}"""), asked().last())
        pick("Ada Kowalczyk-Oberhuber von der Lindenallee", "Notifications")
        assertEquals(listOf(Place.Notifications(Harbor.URL, Harbor.ADA)), app.nav.sheets)
    }

    @Test
    fun aConversationAndAChannelAreTwoPlaces() {
        start()
        compose.runOnUiThread { app.open(Water.URL, Water.BOATS); app.open(Harbor.URL, Harbor.MEI) }
        assertEquals(Harbor.MEI, app.channelOf(harbor()))
        // Back to a server: a channel of its own, never the conversation.
        compose.runOnUiThread { app.show(Water.URL) }
        assertEquals(Water.BOATS, app.channelOf(app.core.server(Water.URL)!!))
        // And back: the conversation last open, as long as nothing new is in it.
        compose.runOnUiThread { app.openDms() }
        assertEquals(Harbor.URL, app.nav.server)
        assertEquals(Harbor.MEI, app.channelOf(harbor()))
        compose.runOnUiThread { app.show(Water.URL) }
        tell(Harbor.dms(Harbor.URL, Harbor.dm(Harbor.MEI, Harbor.mei, 60, 12))) { harbor().dms.size == 1 }
        compose.runOnUiThread { app.openDms() }
        assertNull(app.opened())
        settle()
        compose.onNodeWithText("Pick a conversation on the left.").assertExists()
    }

    @Test
    fun whoMayWriteAndWhoIsBlocked() {
        settings(1f, dark)
        compose.onNodeWithText("Members may start a direct message with me").performClick()
        assertEquals(request("""{"t":"dm_policy","allow":"nobody"}"""), asked().last())
        // Bo is no longer here, and still can be let off.
        compose.onAllNodesWithContentDescription("Unblock").assertCountEquals(3)[2].performClick()
        assertEquals(request("""{"t":"block","user":"${Harbor.gone}","on":false}"""), asked().last())
    }

    // -------------------------------------------------------------------- pictures

    private fun news() = tell(
        """{"area":"server","t":"state","server":"${Water.URL}","dms":[${Harbor.dm(Water.DM, Water.olivia, 13, 2)}],"dm_mentions":{"${Water.DM}":3}}""",
    ) { waiting(app.core.server(Water.URL)!!) == 3 }

    private fun list(name: String, scale: Float = 1f, settings: (Settings) -> Settings = dark) {
        start(scale = scale, settings = settings)
        news()
        compose.runOnUiThread { app.open(Harbor.URL, Harbor.MEI) }
        drawer()
        shot(name)
    }

    @Test fun listDark() = list("list")
    @Test fun listGerman() = list("list-german-large", 1.5f) { german(it).copy(archiveFolded = false) }

    @Test
    fun oneServer() {
        start(two = false)
        drawer()
        shot("one-server")
    }

    @Test
    fun none() {
        start(two = false)
        tell(Harbor.dms(Water.URL)) { app.core.server(Water.URL)!!.dms.isEmpty() }
        drawer()
        shot("none")
        compose.runOnUiThread { app.nav.drawer = Nav.Drawer.NONE }
        shot("none-open")
    }

    private fun sheet(name: String, place: Place, scale: Float = 1f, settings: (Settings) -> Settings = dark) {
        start(scale = scale, settings = settings)
        compose.runOnUiThread { app.nav.up(place) }
        shot(name)
    }

    @Test fun newOne() = sheet("new", Place.NewDm)
    @Test fun newOneGerman() = sheet("new-german-large", Place.NewDm, 1.5f, german)
    @Test fun menu() = sheet("menu", Place.DmMenu(Harbor.URL, Harbor.OTHER))
    @Test fun menuGerman() = sheet("menu-german-large", Place.DmMenu(Harbor.URL, Harbor.ADA), 1.5f, german)

    private fun settings(scale: Float, settings: (Settings) -> Settings) {
        app = Water.app(ApplicationProvider.getApplicationContext(), door)
        app.store.set(settings)
        de.schatter.android.ui.Words.use(app.store.settings.value.language)
        for (u in listOf(Harbor.online(""""${Harbor.mei}","${Harbor.ada}","${Harbor.gone}""""), Harbor.state(), Harbor.ready())) door.tell(u)
        until { app.core.server(Harbor.URL)?.ready == true }
        val theme = app.store.settings.value.theme
        compose.setContent {
            val density = LocalDensity.current
            CompositionLocalProvider(LocalDensity provides Density(density.density, scale), LocalApp provides app) {
                SchatterTheme(theme) {
                    Box(Modifier.fillMaxSize().background(look.surface).padding(24.dp)) { DmSettings(harbor()) }
                }
            }
        }
        settle()
    }

    /** Where they are found: a section for each server, among the settings of messages. */
    @Test
    fun whoMayWriteIsAmongTheSettings() {
        start(settings = german)
        compose.runOnUiThread { app.nav.to(Place.Settings("messages")) }
        settle()
        compose.onNodeWithText("Direktnachrichten · Harbor").performScrollTo()
        shot("settings-page")
        compose.onAllNodesWithText("Mitglieder dürfen mir eine Direktnachricht schreiben").assertCountEquals(2)
    }

    /** What is said over the composer, which closes only where nobody is left to read it. */
    @Test
    fun whatIsInTheWayIsSaidWhereOneWrites() {
        start()
        tell(Harbor.online(""""${Harbor.mei}"""")) { harbor().blocked.isNotEmpty() }
        compose.runOnUiThread { app.open(Harbor.URL, Harbor.MEI) }
        shot("blocked")
        compose.runOnUiThread { app.open(Harbor.URL, Harbor.GONE) }
        shot("gone")
    }

    /** A page that waits for a refusal shows it itself: it is not said twice. */
    @Test
    fun aRefusalIsSaidOnce() {
        start()
        val heard = kotlinx.coroutines.CompletableDeferred<Unit>()
        app.scope.launch { app.core.awaiting(Harbor.URL) { heard.await() } }
        val frames = mutableListOf<Boolean>()
        app.scope.launch { app.core.frames.collect { frames += it.awaited } }
        settle()
        tell(Harbor.error("bad", "Not a picture.")) { frames.size == 1 }
        assertEquals(listOf(true), frames)
        assertNull(app.nav.remark)
        heard.complete(Unit)
        settle()
        // A block has no page that waits for it.
        tell(Harbor.error("bad", "You can block at most 1000 people.")) { app.nav.remark != null }
        assertEquals("You can block at most 1000 people.", app.nav.remark)
    }

    @Test fun settingsDark() = settings(1f, dark).also { shot("settings") }
    @Test fun settingsGerman() = settings(1.5f, german).also { shot("settings-german-large") }
}

/** Two people on the real server (`cargo build`), which one core reaches under two addresses. */
@RunWith(RobolectricTestRunner::class)
@Config(sdk = [36], application = android.app.Application::class)
class ConversationsServerTest {
    @get:Rule(order = Apps.FIRST) val apps = Apps()
    private lateinit var server: Process
    private lateinit var data: File
    private lateinit var claim: String
    private lateinit var app: AppState

    @Before
    fun start() {
        data = Files.createTempDirectory("schatter-android").toFile()
        server = ProcessBuilder(
            System.getProperty("schatter.server"), "--listen", "127.0.0.1:0", "--voice-port", "0", "--voice-ip", "127.0.0.1",
            "--data-dir", data.path, "--guest-mode", "off",
        ).redirectErrorStream(true).apply { environment()["NO_COLOR"] = "1" }.start()
        val out = server.inputStream.bufferedReader()
        claim = generateSequence { out.readLine() }.firstNotNullOf { Regex("""https?://\S+#claim=\S+""").find(it)?.value }
        Thread { out.forEachLine { } }.apply { isDaemon = true }.start()
        app = apps.add(AppState(ApplicationProvider.getApplicationContext(), seal = OpenSeal))
    }

    @After
    fun stop() {
        server.destroy()
        data.deleteRecursively()
    }

    private fun until(what: String, done: () -> Boolean) {
        val end = System.currentTimeMillis() + 15_000
        while (true) {
            shadowOf(Looper.getMainLooper()).idle()
            if (done()) return
            check(System.currentTimeMillis() < end) { "$what did not happen; remark: ${app.nav.remark}, ${app.core.servers.value.map { it.status to it.why }}" }
            Thread.sleep(10)
        }
    }

    @Test
    fun twoPeopleTalkAlone() {
        val olivia = app.core.newIdentity("Olivia").getOrThrow()
        val gus = app.core.newIdentity("Gus").getOrThrow()
        app.setIdentities(listOf(olivia, gus))
        val link = app.core.link(claim).getOrThrow()
        val port = link.address.substringAfterLast(":")
        val (hers, his) = "http://127.0.0.1:$port" to "http://localhost:$port"
        val her = { app.core.server(hers)!! }
        val him = { app.core.server(his)!! }

        app.join(hers, claim = link.claim, who = olivia.id)
        until("Olivia's login") { app.core.server(hers)?.let { it.status == Status.READY && it.me?.id == olivia.id } == true }
        var code: String? = null
        val listening = app.scope.launch { app.core.frames.collect { f -> if (f.t == "invite") code = f.frame.text("code") } }
        app.scope.launch { app.core.act(hers, "invite_create") }
        until("an invite") { code != null }
        listening.cancel()
        app.join(his, invite = code, who = gus.id)
        until("Gus's login") { app.core.server(his)?.let { it.status == Status.READY && olivia.id in it.members } == true }

        // She takes no new conversations, and he is told; then she does.
        app.core.takeDms(hers, false)
        until("a closed door") { !her().dmOpen }
        app.openDm(his, olivia.id)
        until("a refusal") { app.nav.remark == "This person does not take direct messages." }
        assertNull(app.opened())
        app.core.takeDms(hers, true)
        until("an open door") { her().dmOpen }
        app.openDm(his, olivia.id)
        until("the conversation") { app.opened()?.first == his }
        val channel = app.opened()!!.second
        assertEquals(channel, app.channelOf(him()))

        app.core.chat.say(his, channel, "Are you there?")
        until("the message") { waiting(her()) == 1 }
        assertTrue(unread(her()))
        assertEquals(gus.id, her().dm(channel)!!.peer)
        app.core.chat.read(hers, channel, her().dm(channel)!!.lastSeq)
        until("reading") { waiting(her()) == 0 && !unread(her()) }

        // Put away; the next message brings it back.
        app.core.putAway(hers, her().dm(channel)!!, true)
        until("the archive") { her().conversations(putAway = true).size == 1 }
        app.core.chat.say(his, channel, "Hello?")
        until("coming back") { her().conversations().size == 1 && waiting(her()) == 1 }
        app.core.putAway(hers, her().dm(channel)!!, true)
        until("the archive again") { her().conversations(putAway = true).size == 1 }
        app.core.putAway(hers, her().dm(channel)!!, false)
        until("taking it out") { her().conversations().size == 1 }

        // Blocked: he is told that it did not arrive, not why, until something does.
        app.core.block(hers, gus.id, true)
        until("the block") { gus.id in her().blocked }
        assertEquals("You have blocked Gus.", dmHindrance(her(), channel))
        app.core.chat.say(his, channel, "Hm.")
        until("a refusal") { channel in him().undelivered }
        assertEquals("Your last message to Olivia could not be delivered.", dmHindrance(him(), channel))
        app.core.block(hers, gus.id, false)
        until("no block") { her().blocked.isEmpty() }
        app.core.chat.say(his, channel, "Better?")
        until("delivery") { him().undelivered.isEmpty() && waiting(her()) == 2 }
        assertNull(dmHindrance(him(), channel))
    }
}
