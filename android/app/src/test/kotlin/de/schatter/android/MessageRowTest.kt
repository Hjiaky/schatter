package de.schatter.android

import androidx.compose.foundation.layout.Column
import androidx.compose.runtime.Composable
import androidx.compose.runtime.CompositionLocalProvider
import androidx.compose.runtime.getValue
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.platform.LocalUriHandler
import androidx.compose.ui.platform.UriHandler
import androidx.compose.ui.semantics.SemanticsActions
import androidx.compose.ui.semantics.SemanticsProperties
import androidx.compose.ui.test.SemanticsNodeInteraction
import androidx.compose.ui.test.assertCountEquals
import androidx.compose.ui.test.hasContentDescription
import androidx.compose.ui.test.junit4.v2.createComposeRule
import androidx.compose.ui.test.longClick
import androidx.compose.ui.test.onAllNodesWithText
import androidx.compose.ui.test.onNodeWithContentDescription
import androidx.compose.ui.test.onNodeWithText
import androidx.compose.ui.test.performClick
import androidx.compose.ui.test.performTouchInput
import androidx.compose.ui.test.swipeLeft
import androidx.compose.ui.test.swipeRight
import androidx.compose.ui.text.TextLayoutResult
import androidx.lifecycle.compose.collectAsStateWithLifecycle
import androidx.test.core.app.ApplicationProvider
import de.schatter.android.core.Message
import de.schatter.android.ui.LocalApp
import de.schatter.android.ui.Place
import de.schatter.android.ui.chat.MessageRow
import de.schatter.android.ui.theme.SchatterTheme
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Rule
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.RobolectricTestRunner
import org.robolectric.annotation.Config
import org.robolectric.annotation.GraphicsMode

/** What a finger, and a screen reader, can do with a message. */
@RunWith(RobolectricTestRunner::class)
@GraphicsMode(GraphicsMode.Mode.NATIVE)
@Config(sdk = [36], qualifiers = "w411dp-h891dp-xhdpi", application = android.app.Application::class)
class MessageRowTest {
    @get:Rule(order = Apps.FIRST) val apps = Apps()
    @get:Rule val compose = createComposeRule()

    private val door = ScriptDoor()
    private val opened = mutableListOf<String>()
    private val replied = mutableListOf<String>()
    private val jumped = mutableListOf<String>()
    private lateinit var app: AppState

    private fun show(vararg messages: String, state: String? = null) {
        app = Water.app(ApplicationProvider.getApplicationContext(), door)
        app.store.set { it.copy(theme = "moss-dark", language = "en") }
        de.schatter.android.ui.Words.use("en")
        if (state != null) door.tell(state)
        door.tell(Water.log(messages = messages.toList()))
        until { app.core.server(Water.URL)?.logs?.get(Water.GENERAL)?.messages?.size == messages.size }
        compose.setContent { Rows() }
        compose.waitForIdle()
    }

    @Composable
    private fun Rows() {
        val servers by app.core.servers.collectAsStateWithLifecycle()
        val server = servers.first()
        CompositionLocalProvider(LocalApp provides app, LocalUriHandler provides object : UriHandler { override fun openUri(uri: String) { opened += uri } }) {
            SchatterTheme("moss-dark") {
                Column { for (m in server.logs[Water.GENERAL]!!.messages) MessageRow(server, m, true, onJump = { jumped += it }, onReply = { m: Message -> replied += m.id }) }
            }
        }
    }

    private fun until(what: () -> Boolean) = compose.waitUntil(5000) { what() }

    /** Where [words] stand in the text this node shows. */
    private fun SemanticsNodeInteraction.at(words: String): Offset {
        val into = mutableListOf<TextLayoutResult>()
        fetchSemanticsNode().config[SemanticsActions.GetTextLayoutResult].action!!(into)
        val at = into[0].layoutInput.text.text.indexOf(words)
        check(at >= 0) { "$words is not there" }
        return into[0].getBoundingBox(at + words.length / 2).center
    }

    private fun text(part: String) = compose.onNodeWithText(part, substring = true, useUnmergedTree = true)
    private fun row(part: String) = compose.onNodeWithContentDescription(part, substring = true)
    private fun actions(part: String) = row(part).fetchSemanticsNode().config[SemanticsActions.CustomActions]
    private fun sent(t: String) = door.sent.filter { "\"t\":\"$t\"" in it }

    @Test
    fun aTapOpensALinkAndALongPressTheMenu() {
        show(Water.message(1, Water.mei, "I bring the charts, see https://example.org/tides?a=1 for them"))
        val words = text("I bring")
        val link = words.at("example.org")
        words.performTouchInput { click(link) }
        assertEquals(listOf("https://example.org/tides?a=1"), opened)
        assertEquals(emptyList<Place>(), app.nav.sheets)

        words.performTouchInput { longClick(link) }
        assertEquals(1, opened.size)
        assertTrue(app.nav.sheets.single() is Place.MessageMenu)
        app.nav.down()

        // Beside the link a tap does nothing, and a long press is the message's.
        val beside = words.at("bring")
        words.performTouchInput { click(beside) }
        assertEquals(1, opened.size)
        words.performTouchInput { longClick(beside) }
        assertTrue(app.nav.sheets.single() is Place.MessageMenu)
    }

    @Test
    fun aLookAlikeAddressIsWrittenAsWhatItIs() {
        show(Water.message(1, Water.mei, "https://\u0430pple.com/x"))
        text("https://xn--pple-43d.com/x").assertExists()
    }

    @Test
    fun aSpoilerIsNotToldBeforeItIsOpened() {
        show(Water.message(1, Water.mei, "It ends ||well, see https://example.org/end||"))
        val words = text("It ends")
        assertFalse("well" in row("Mei").fetchSemanticsNode().config[SemanticsProperties.ContentDescription].first())
        compose.onAllNodesWithText("well", substring = true, useUnmergedTree = true).assertCountEquals(0)
        assertTrue(actions("Mei").none { "example.org" in it.label })
        // The first tap opens the spoiler and not the link in it.
        val link = words.at("example.org")
        words.performTouchInput { click(link) }
        assertEquals(emptyList<String>(), opened)
        text("It ends well").assertExists()
        text("It ends").performTouchInput { click(link) }
        assertEquals(listOf("https://example.org/end"), opened)
    }

    @Test
    fun aMentionHasTheNameOfNowAndOpensThePerson() {
        show(Water.message(1, Water.mei, "Ask <@${Water.jonas}> about it"))
        text("Ask").let { it.performTouchInput { click(it.at("Jonas")) } }
        assertEquals(Place.Person(Water.URL, Water.jonas), app.nav.sheets.single())
        door.tell(Water.state().replace("\"Jonas\"", "\"Jonas B\""))
        until { app.core.server(Water.URL)?.nameOf(Water.jonas) == "Jonas B" }
        compose.waitForIdle()
        text("@Jonas B").assertExists()
    }

    @Test
    fun aNameOpensThePersonAndKeepsTheLongPress() {
        show(Water.message(1, Water.mei, "In.").replace("\"verified\":true", "\"verified\":false"))
        compose.onNodeWithText("Mei", useUnmergedTree = true).performClick()
        assertEquals(Place.Person(Water.URL, Water.mei), app.nav.sheets.single())
        app.nav.down()
        for (part in listOf("Mei", "Signature could not be verified")) {
            compose.onNodeWithText(part, useUnmergedTree = true).performTouchInput { longClick() }
            assertTrue(part, app.nav.sheets.single() is Place.MessageMenu)
            app.nav.down()
        }
        text("Signature could not").performClick()
        assertEquals("chat.signature.badTitle", app.nav.remark)
    }

    @Test
    fun aChipTogglesAndALongPressSaysWhoReacted() {
        show(Water.message(1, Water.olivia, "Who is in?", ""","reactions":[{"e":"👍","n":2,"me":true},{"e":"⛵","n":1}]"""))
        compose.onNodeWithContentDescription("⛵, 1 reaction", useUnmergedTree = true).performClick()
        assertTrue(sent("react").single().let { "\"emoji\":\"⛵\"" in it && "\"on\":true" in it })
        compose.onNodeWithContentDescription("👍, 2 reactions", useUnmergedTree = true).performClick()
        assertTrue(sent("react").last().let { "\"emoji\":\"👍\"" in it && "\"on\":false" in it })
        compose.onNodeWithContentDescription("👍, 2 reactions", useUnmergedTree = true).performTouchInput { longClick() }
        assertTrue(app.nav.sheets.single() is Place.Reactions)
    }

    @Test
    fun countsAreCheckedAgainstWhoSigned() {
        show(Water.message(1, Water.olivia, "Who is in?", ""","reactions":[{"e":"👍","n":40,"me":false},{"e":"⛵","n":7}]"""))
        compose.mainClock.advanceTimeBy(100)
        until { sent("ask").any { "reactions_get" in it } }
        door.tell(frame("""{"t":"reactions","id":"${id(1)}","items":[{"user":"${Water.gus}","emoji":"👍","ts":1,"sig":""},{"user":"${Water.mei}","emoji":"👍","ts":1,"sig":""}]}"""))
        // What the server counted and nobody signed is gone, and mine is mine.
        until { "👍, 2 reactions" in description("Olivia") }
        assertFalse("⛵" in description("Olivia"))
        door.tell(frame("""{"t":"reaction","channel":"${Water.GENERAL}","id":"${id(1)}","user":"${Water.gus}","emoji":"👍","on":false,"ts":2,"sig":""}"""))
        until { "👍, 1 reaction" in description("Olivia") }
        assertTrue(actions("Olivia").any { it.label == "React with 👍" })
    }

    @Test
    fun anAnswerQuotesItsOriginalAndLeadsToIt() {
        show(
            Water.message(1, Water.olivia, "The **boat** leaves ||at six||"),
            Water.message(2, Water.mei, "Good", ""","meta":"{\"re\":\"${id(1)}\"}""""),
            Water.message(3, Water.jonas, "Fine", ""","meta":"{\"re\":\"${id(90)}\"}""""),
        )
        text("Olivia: The boat leaves ▒▒▒").performClick()
        assertEquals(listOf(id(1)), jumped)
        // One that is not loaded is asked for, and believed only where it was signed.
        text("…").assertExists()
        until { sent("ask").any { "messages_get" in it && id(90) in it } }
        door.tell(frame("""{"t":"messages","channel":"${Water.GENERAL}","messages":[${Water.message(90, Water.olivia, "Never said")
            .replace("\"verified\":true", "\"verified\":false")}],"gone":[]}"""))
        until { compose.onAllNodesWithText("could not be verified", substring = true, useUnmergedTree = true).fetchSemanticsNodes().isNotEmpty() }
        compose.onAllNodesWithText("Never said", substring = true, useUnmergedTree = true).assertCountEquals(0)
    }

    @Test
    fun aBotsButtonSaysWhatIsOnItOnce() {
        show(Water.message(1, Water.tide, "Pick one.").replace("\"commands\":[]", "\"commands\":[\"/tide tomorrow\",\"/help\"]"))
        val button = compose.onNodeWithText("/tide tomorrow")
        button.performClick()
        button.performClick()
        assertTrue(sent("say").single().contains("\"content\":\"/tide tomorrow\""))
    }

    @Test
    fun nobodyButABotOffersButtons() {
        show(Water.message(1, Water.mei, "Pick one.").replace("\"commands\":[]", "\"commands\":[\"/give all\"]"))
        compose.onAllNodesWithText("/give all").assertCountEquals(0)
    }

    @Test
    fun pulledToTheLeftItIsAnswered() {
        show(Water.message(1, Water.mei, "In."))
        val r = row("Mei")
        r.performTouchInput { swipeLeft(startX = right - 40, endX = right - 60) }
        assertEquals(emptyList<String>(), replied)
        r.performTouchInput { swipeRight() }
        assertEquals(emptyList<String>(), replied)
        r.performTouchInput { swipeLeft() }
        assertEquals(listOf(id(1)), replied)
        assertEquals(emptyList<Place>(), app.nav.sheets)
    }

    @Test
    fun whoMayNotWriteIsOfferedNothingToWrite() {
        val quiet = Water.state().replace(""""topic":"Anything goes"""", """"topic":"","can":["view"]""")
        show(Water.message(1, Water.tide, "Pick.").replace("\"commands\":[]", "\"commands\":[\"/help\"]"), state = quiet)
        until { app.core.server(Water.URL)!!.can("send", Water.GENERAL).not() }
        compose.waitForIdle()
        row("Tide").performTouchInput { swipeLeft() }
        compose.onNodeWithText("/help").performClick()
        assertEquals(emptyList<String>(), replied)
        assertEquals(emptyList<String>(), sent("say"))
        assertTrue(actions("Tide").none { it.label == "Reply" || it.label == "Add reaction" })
    }

    @Test
    fun aRowIsReadAsOneThingWithItsActions() {
        show(
            Water.message(1, Water.mei, "See https://example.org/tides", ""","edit":{"ts":5,"sig":""},"reactions":[{"e":"👍","n":2,"me":true}]"""),
            Water.message(2, Water.jonas, "Trust me").replace("\"verified\":true", "\"verified\":false"),
        )
        val said = description("Mei")
        for (part in listOf("Mei, ", "See https://example.org/tides", "(edited)", "👍, 2 reactions")) assertTrue("$part in $said", part in said)
        val labels = actions("Mei").map { it.label }
        assertEquals(
            listOf("Open https://example.org/tides", "Reply", "Add reaction", "Take back 👍", "Show who reacted", "Copy text", "More about Mei"), labels,
        )
        actions("Mei").first().action()
        assertEquals(listOf("https://example.org/tides"), opened)
        assertTrue("signature" in description("Jonas"))
        // Its parts are no stops of their own.
        assertNull(compose.onAllNodes(hasContentDescription("👍", substring = true), useUnmergedTree = true).fetchSemanticsNodes()
            .firstOrNull { SemanticsProperties.HideFromAccessibility !in it.config && "Mei" !in it.config[SemanticsProperties.ContentDescription].first() })
    }

    @Test
    fun aBlockedPersonsMessageIsFoldedAway() {
        show(Water.message(1, Water.jonas, "Read this"))
        door.tell(frame("""{"t":"dm_settings","blocked":["${Water.jonas}"],"dm_open":true}"""))
        until { Water.jonas in app.core.server(Water.URL)!!.blocked }
        compose.waitForIdle()
        compose.onAllNodesWithText("Read this", useUnmergedTree = true).assertCountEquals(0)
        assertFalse("Read this" in description("Jonas"))
        compose.onNodeWithText("Message from someone you blocked. Show").performClick()
        text("Read this").assertExists()
    }

    @Test
    fun aGameIsAnnouncedInOneLine() {
        val game = """{\"game\":{\"v\":1,\"name\":\"Pool\",\"wasm\":\"${"a".repeat(64)}\",\"table\":\"${"T".repeat(20)}\",\"channel\":\"${Water.GENERAL}\",\"seats\":2}}"""
        show(Water.message(1, Water.mei, "Mei invites you", ""","meta":"$game""""))
        text("This game is played on a computer.").assertExists()
    }

    private fun description(part: String) = row(part).fetchSemanticsNode().config[SemanticsProperties.ContentDescription].first()
    private fun id(seq: Int) = seq.toString().padStart(32, '0')
    private fun frame(f: String) = """{"area":"server","t":"frame","server":"${Water.URL}","frame":$f}"""
    private fun androidx.compose.ui.test.TouchInjectionScope.click(at: Offset) { down(at); up() }
}
