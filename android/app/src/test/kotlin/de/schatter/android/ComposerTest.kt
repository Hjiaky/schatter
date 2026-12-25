package de.schatter.android

import android.content.ClipData
import android.content.ClipDescription
import android.content.ClipboardManager
import android.content.Context
import android.net.Uri
import android.os.Looper
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.setValue
import androidx.compose.ui.input.key.Key
import androidx.compose.ui.semantics.SemanticsActions
import androidx.compose.ui.test.onLast
import androidx.compose.ui.test.onAllNodesWithText
import androidx.compose.ui.test.assertIsNotEnabled
import androidx.compose.ui.test.assertCountEquals
import androidx.compose.ui.test.junit4.v2.createComposeRule
import androidx.compose.ui.test.onAllNodesWithTag
import androidx.compose.ui.test.onNodeWithContentDescription
import androidx.compose.ui.test.onNodeWithTag
import androidx.compose.ui.test.onAllNodesWithText
import androidx.compose.ui.test.onLast
import androidx.compose.ui.test.onNodeWithText
import androidx.compose.ui.test.performClick
import androidx.compose.ui.test.performKeyInput
import androidx.compose.ui.test.performSemanticsAction
import androidx.compose.ui.test.performTextInput
import androidx.compose.ui.test.pressKey
import androidx.compose.ui.test.withKeyDown
import androidx.test.core.app.ApplicationProvider
import de.schatter.android.core.Message
import de.schatter.android.core.WireJson
import de.schatter.android.core.flag
import de.schatter.android.core.text
import de.schatter.android.ui.Place
import de.schatter.android.ui.Root
import de.schatter.android.ui.chat.Composing
import de.schatter.android.ui.chat.EmojiList
import de.schatter.android.ui.chat.Waiting
import kotlinx.serialization.json.JsonObject
import kotlinx.serialization.json.jsonObject
import org.junit.Assert.assertEquals
import org.junit.Assert.assertNotNull
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Rule
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.RobolectricTestRunner
import org.robolectric.Shadows
import org.robolectric.annotation.Config
import org.robolectric.annotation.GraphicsMode

/** The composer as a person uses it, and what the app sends then. */
@RunWith(RobolectricTestRunner::class)
@GraphicsMode(GraphicsMode.Mode.NATIVE)
@Config(sdk = [36], qualifiers = "w411dp-h891dp-xhdpi", application = android.app.Application::class)
class ComposerTest {
    @get:Rule(order = Apps.FIRST) val apps = Apps()
    @get:Rule val compose = createComposeRule()
    private val context: Context = ApplicationProvider.getApplicationContext()
    private val door = ScriptDoor()
    private lateinit var app: AppState
    private val composing: Composing get() = app.compose(Water.URL, Water.GENERAL)
    private fun message(seq: Int): Message = app.core.server(Water.URL)!!.logs.getValue(Water.GENERAL).messages.first { it.seq == seq.toLong() }
    private fun field() = compose.onNodeWithTag("composer")
    private fun send() = compose.onNodeWithTag("send")
    private fun on(run: () -> Unit) { compose.runOnUiThread(run); compose.waitForIdle() }
    private fun sent(t: String): List<JsonObject> =
        synchronized(door.sent) { door.sent.toList() }.map { WireJson.parseToJsonElement(it).jsonObject }.filter { it.text("area") == "chat" && it.text("t") == t }

    private fun tell(update: String, until: () -> Boolean) {
        door.tell(update)
        // What comes from the core is taken on the main thread, which here is this one.
        compose.waitUntil(5000) { Shadows.shadowOf(Looper.getMainLooper()).idle(); until() }
    }

    private fun start(state: String = Water.state()) {
        app = Water.app(context, door)
        compose.setContent { Root(app) }
        tell(state.replace("\"ephemeral\"", "\"eph\",\"edit\",\"mod\"")) { app.core.server(Water.URL)?.has("eph") == true }
    }

    @Test
    fun aReplyWithAMentionSaysWhoIsMeant() {
        start()
        on { composing.replyTo(message(4)) }
        field().performTextInput("Me too, ask @me")
        compose.onNodeWithText("cccccc").performClick()
        field().performTextInput("!")
        send().performClick()
        val said = sent("say").single()
        assertEquals("Me too, ask <@${Water.mei}> !", said.text("content"))
        assertEquals("""{"re":"${message(4).id}","at":["${Water.mei}","${Water.olivia}"]}""", said.text("meta"))
        assertEquals("", composing.field.text.toString())
        assertNull(composing.replying)
    }

    @Test
    fun aReplyNeedNotNotify() {
        start()
        on { composing.replyTo(message(4)) }
        compose.onNodeWithText("notify").performClick()
        field().performTextInput("quietly")
        send().performClick()
        assertEquals("""{"re":"${message(4).id}"}""", sent("say").single().text("meta"))
    }

    @Test
    fun anEditKeepsItsMetaAndGivesTheDraftBack() {
        start()
        field().performTextInput("half a thought")
        on { composing.edit(message(8).copy(meta = """{"re":"x"}""")) }
        assertEquals("@Gus are you joining? We are in Lounge.", composing.field.text.toString())
        field().performTextInput(" Now.")
        send().performClick()
        val edit = sent("edit").single()
        assertEquals("<@${Water.gus}> are you joining? We are in Lounge. Now.", edit.text("content"))
        assertEquals("""{"re":"x"}""", edit.text("meta"))
        assertEquals("half a thought", composing.field.text.toString())
        // Nothing changed is nothing sent.
        on { composing.edit(message(7)) }
        send().performClick()
        assertEquals(1, sent("edit").size)
    }

    @Test
    fun anEditThatIsRefusedComesBack() {
        start()
        on { composing.edit(message(7)); composing.insert(" and <tea>"); composing.send() }
        assertNull(composing.editing)
        tell("""{"area":"server","t":"frame","server":"${Water.URL}","frame":{"t":"error","code":"rate_limited","message":"Slow down.","ref":"${message(7).id}"}}""") { composing.editing != null }
        assertEquals("${message(7).content} and <tea>", composing.field.text.toString())
        assertEquals("Slow down.", app.nav.remark)
        // The way out leads back to an empty field.
        on { composing.cancel() }
        assertEquals("", composing.field.text.toString())
    }

    @Test
    fun enterOnAKeyboardSendsAndShiftMakesALine() {
        start()
        field().performClick()
        field().performTextInput("one")
        field().performKeyInput { withKeyDown(Key.ShiftLeft) { pressKey(Key.Enter) } }
        field().performTextInput("two")
        field().performKeyInput { pressKey(Key.Enter) }
        assertEquals("one\ntwo", sent("say").single().text("content"))
        assertNull(sent("say").single().text("meta"))
        // Up in the empty field: what was said last.
        field().performKeyInput { pressKey(Key.DirectionUp) }
        assertEquals(message(7).id, composing.editing?.id)
        field().performKeyInput { pressKey(Key.Escape) }
        assertNull(composing.editing)
    }

    @Test
    fun aDraftOutlivesTheApp() {
        start()
        field().performTextInput("later, @oli")
        compose.onNodeWithText("bbbbbb").performClick()
        on { composing.replyTo(message(4)); app.open(Water.URL, Water.BOATS) }
        assertEquals("", app.compose(Water.URL, Water.BOATS).field.text.toString())
        // Another life of the app, on the same phone.
        val again = Water.app(context, ScriptDoor())
        val kept = again.compose(Water.URL, Water.GENERAL)
        assertEquals("later, @Olivia ", kept.field.text.toString())
        assertEquals("later, <@${Water.olivia}>", kept.resolved().content)
        // Back in the channel the text is there, and the reply is over.
        assertNull(composing.replying)
        // A server that is left takes them along.
        on { app.leave(Water.URL) }
        assertEquals("", Water.app(context, ScriptDoor()).compose(Water.URL, Water.GENERAL).field.text.toString())
    }

    @Test
    fun whatMayNotBeSentIsNotSent() {
        start()
        val word = "🌊"
        on { composing.insert(word.repeat(4000)) }
        // Counted as the server counts: 4000 waves are 4000 characters.
        assertTrue(composing.send().also { compose.waitForIdle() })
        on { composing.insert(word.repeat(4001)) }
        send().assertIsNotEnabled()
        compose.onNodeWithText("That message is too long.").assertExists()
        on { assertTrue(!composing.send()) }
        on { composing.field.edit { replace(0, length, "short") } }
        tell(Water.ready().replace("\"ready\"", "\"offline\"")) { app.core.server(Water.URL)?.ready == false }
        send().assertIsNotEnabled()
        compose.onNodeWithText("Not connected to the server.").assertExists()
        assertEquals(1, sent("say").size)
        assertEquals("short", composing.field.text.toString())
    }

    @Test
    fun whoMayNotWriteIsToldWhy() {
        start()
        tell(Water.state(me = Water.member(Water.gus, "Gus", more = ""","muted_until":4102444800000"""))) { app.core.server(Water.URL)?.me?.mutedUntil != null }
        compose.onAllNodesWithTag("composer").assertCountEquals(0)
        tell(Water.state().replace(""""topic":"Anything goes"""", """"can":["view"]""")) { app.core.server(Water.URL)?.can("send", Water.GENERAL) == false }
        compose.waitForIdle()
        compose.onNodeWithText("You can read here, but not write.").assertExists()
        compose.onAllNodesWithTag("composer").assertCountEquals(0)
        // A conversation with someone one blocked.
        on { app.open(Water.URL, Water.DM) }
        compose.onAllNodesWithTag("composer").assertCountEquals(1)
        tell("""{"area":"server","t":"frame","server":"${Water.URL}","frame":{"t":"dm_settings","blocked":["${Water.olivia}"],"dm_open":true}}""") { app.core.server(Water.URL)!!.blocked.isNotEmpty() }
        compose.waitForIdle()
        // It is said, and one can write all the same, as on the web.
        compose.onNodeWithText("You have blocked Olivia.").assertExists()
        compose.onAllNodesWithTag("composer").assertCountEquals(1)
        // Nobody is there any more to read it.
        tell(Water.state().replace(Water.member(Water.olivia, "Olivia", "owner") + ",", "").replace(""""former":{}""", """"former":{"${Water.olivia}":"Olivia"}""")) { Water.olivia !in app.core.server(Water.URL)!!.members }
        compose.waitForIdle()
        compose.onNodeWithText("Olivia is no longer a member of this server. You can read here, but not write.").assertExists()
        compose.onAllNodesWithTag("composer").assertCountEquals(0)
    }

    @Test
    fun whatIsNotDeliveredIsSaidWhereItIsWritten() {
        start()
        on { app.open(Water.URL, Water.DM); app.compose(Water.URL, Water.DM).insert("Hello?") }
        send().performClick()
        val id = sent("say").single().text("id")
        tell("""{"area":"server","t":"frame","server":"${Water.URL}","frame":{"t":"error","code":"blocked","message":"This message cannot be delivered.","ref":"$id"}}""") {
            app.core.server(Water.URL)!!.undelivered.isNotEmpty()
        }
        compose.waitForIdle()
        compose.onNodeWithText("Your last message to Olivia could not be delivered.").assertExists()
        compose.onAllNodesWithTag("composer").assertCountEquals(1)
    }

    @Test
    fun aBotsCommandIsWrittenDown() {
        start()
        tell(Water.log(messages = Water.talk + Water.message(10, Water.tide, "Ask me.").replace("\"commands\":[]", "\"commands\":[\"/tide today\",\"/moon\"]"))) {
            app.core.server(Water.URL)!!.logs.getValue(Water.GENERAL).messages.size == 10
        }
        field().performClick()
        field().performTextInput("/t")
        // The message has a button of the same name, which would send it: the list is the one drawn last.
        compose.onAllNodesWithText("/tide today").onLast().performClick()
        assertEquals("/tide today", composing.field.text.toString())
        assertTrue(sent("say").isEmpty())
    }

    /** Stands in for the files of the package that has them. */
    private class SomeFiles(there: Boolean) : Waiting {
        override var any by mutableStateOf(there)
        override var underway by mutableStateOf(there)
        var cleared = false
        val added = mutableListOf<Uri>()
        override fun done() = listOf(WireJson.parseToJsonElement("""{"h":"aa","n":"a.png","s":3,"m":"image/png"}""").jsonObject)
        override fun add(uris: List<Uri>) { added += uris }
        override fun clear() { cleared = true; any = false }
    }

    @Test
    fun aPicturePastedGoesToTheFiles() {
        start()
        val files = SomeFiles(false)
        on { composing.files = files }
        field().performClick()
        val picture = Uri.parse("content://pictures/1")
        val clips = context.getSystemService(ClipboardManager::class.java)
        clips.setPrimaryClip(ClipData(ClipDescription("", arrayOf("image/png")), ClipData.Item(picture)))
        field().performSemanticsAction(SemanticsActions.PasteText)
        compose.waitForIdle()
        assertEquals(listOf(picture), files.added)
        assertEquals("", composing.field.text.toString())
    }

    @Test
    fun filesGoAlongAndHoldTheMessage() {
        start()
        val files = SomeFiles(true)
        on { composing.files = files }
        send().assertIsNotEnabled()
        on { files.underway = false }
        send().performClick()
        val said = sent("say").single()
        assertEquals("", said.text("content"))
        assertEquals("""{"files":[{"h":"aa","n":"a.png","s":3,"m":"image/png"}]}""", said.text("meta"))
        assertTrue(files.cleared)
    }

    @Test
    fun aReactionIsGivenOnceAndRemembered() {
        start()
        on { app.nav.up(Place.React(Water.URL, message(4))) }
        compose.waitUntil(20_000) { EmojiList.groups.isNotEmpty() }
        compose.waitForIdle()
        compose.onNodeWithContentDescription("Search emoji").performTextInput("sailboat")
        compose.onNodeWithContentDescription("sailboat").performClick()
        val given = sent("react").single()
        assertEquals("⛵", given.text("emoji"))
        assertTrue(given.flag("on"))
        assertEquals(listOf("⛵"), app.composers.recent)
        assertTrue(app.nav.sheets.isEmpty())
        compose.waitForIdle()
        // One that is ours already is not taken back from here.
        on { app.nav.up(Place.React(Water.URL, message(4))) }
        compose.onNodeWithContentDescription("Search emoji").performTextInput("thumbs up")
        compose.onNodeWithContentDescription("thumbs up").performClick()
        assertEquals(1, sent("react").size)
    }

    @Test
    fun anEmojiIsFoundInBothLanguages() {
        val groups = EmojiList.read(context.assets)
        assertTrue(groups.sumOf { it.items.size } > 1500)
        kotlinx.coroutines.runBlocking { EmojiList.load(context.assets) }
        assertEquals("❤️", EmojiList.find("rotes herz", "de")!!.first().sign)
        assertTrue(EmojiList.find("mude", "de")!!.any { it.name("de").contains("müde", ignoreCase = true) })
        assertTrue(EmojiList.find("Germany", "de")!!.any { it.sign == "🇩🇪" })
        assertTrue(EmojiList.find("Daumen", "en")!!.isEmpty())
        assertNull(EmojiList.find("  ", "en"))
        assertNotNull(EmojiList.find("x".repeat(64), "en"))
    }
}
