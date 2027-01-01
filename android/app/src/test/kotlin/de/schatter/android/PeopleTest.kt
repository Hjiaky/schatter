package de.schatter.android

import android.app.Application
import android.os.Looper
import androidx.compose.ui.semantics.SemanticsActions
import androidx.compose.ui.test.assertCountEquals
import androidx.compose.ui.test.assertIsDisplayed
import androidx.compose.ui.test.hasText
import androidx.compose.ui.test.hasSetTextAction
import androidx.compose.ui.test.junit4.v2.createComposeRule
import androidx.compose.ui.test.onAllNodesWithText
import androidx.compose.ui.test.onLast
import androidx.compose.ui.test.onNodeWithContentDescription
import androidx.compose.ui.test.onNodeWithText
import androidx.compose.ui.test.performClick
import androidx.compose.ui.test.performImeAction
import androidx.compose.ui.test.performScrollTo
import androidx.compose.ui.test.performSemanticsAction
import androidx.compose.ui.test.performTextInput
import androidx.compose.ui.test.performTextReplacement
import androidx.test.core.app.ApplicationProvider
import de.schatter.android.core.WireJson
import de.schatter.android.core.text
import de.schatter.android.ui.Nav
import de.schatter.android.ui.Place
import de.schatter.android.ui.Root
import kotlinx.serialization.json.JsonNull
import kotlinx.serialization.json.jsonObject
import org.junit.Assert.assertEquals
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Rule
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.RobolectricTestRunner
import org.robolectric.Shadows.shadowOf
import org.robolectric.annotation.Config

/** The list, the card and the pokes with a finger on them: what opens, and what the app sends. */
@RunWith(RobolectricTestRunner::class)
@Config(sdk = [36], qualifiers = "w411dp-h891dp-xhdpi", application = Application::class)
class PeopleTest {
    @get:Rule(order = Apps.FIRST) val apps = Apps()
    @get:Rule val compose = createComposeRule()
    private val door = ScriptDoor()
    private lateinit var app: AppState

    private fun start(state: String = Crowd.state(), open: (AppState) -> Unit = {}) {
        app = Water.app(ApplicationProvider.getApplicationContext(), door)
        app.store.set { it.copy(theme = "moss-dark", language = "en") }
        tell(state)
        open(app)
        compose.setContent { Root(app) }
        compose.waitForIdle()
    }

    private var told = 0f
    private fun tell(vararg updates: String) {
        updates.forEach(door::tell)
        told += 1
        door.tell("""{"area":"voice","t":"link","rtt":$told}""")
        val until = System.currentTimeMillis() + 5000
        while (app.core.link.value.rtt != told) { check(System.currentTimeMillis() < until); Thread.sleep(2) }
    }

    /** What the core tells is taken on the main thread, which stands still in a test until it is let run. */
    private fun until(what: () -> Boolean) {
        val end = System.currentTimeMillis() + 10_000
        while (true) {
            shadowOf(Looper.getMainLooper()).idle()
            compose.waitForIdle()
            if (what()) return
            check(System.currentTimeMillis() < end) { "it did not come; the remark is ${app.nav.remark}" }
            Thread.sleep(5)
        }
    }

    private fun card(user: String, state: String = Crowd.state()) = start(state) { it.nav.up(Place.Person(Water.URL, user)) }
    private fun press(text: String) { compose.onNodeWithText(text).performScrollTo().performClick(); compose.waitForIdle() }
    private fun action(text: String) = WireJson.parseToJsonElement(text).jsonObject
    /** The one to write in that lies on top: under it is the chat's. */
    private fun field() = compose.onAllNodes(hasSetTextAction()).onLast()
    private fun none(text: String) = compose.onAllNodesWithText(text).assertCountEquals(0)

    /** Opens the card of [user], unfolds what is for moderators, and presses [text]. */
    private fun moderate(user: String, text: String, state: String = Crowd.state()) {
        card(user, state)
        press("Moderation")
        press(text)
    }

    @Test
    fun aRoleIsGivenAndTheCardCloses() {
        moderate(Crowd.ines, "Make member", Crowd.state("mod"))
        assertEquals(listOf(action("""{"k":"role","user":"${Crowd.ines}","role":"regular"}""")), door.actions())
        assertEquals(emptyList<Place>(), app.nav.sheets)
    }

    @Test
    fun whatTheServerSaysAgainstItIsShown() {
        moderate(Water.mei, "Remove moderator")
        val sent = door.commands().first { it["action"] != null }
        assertEquals(action("""{"k":"role","user":"${Water.mei}","role":"regular"}"""), sent["action"])
        tell(Crowd.frame("""{"t":"error","code":"forbidden","message":"You are not allowed to do that.","ref":"${sent.text("id")}"}"""))
        until { app.nav.remark == "You are not allowed to do that." }
    }

    @Test
    fun aBotAMuteAndATimeOutThatEnds() {
        moderate(Crowd.lars, "End timeout", Crowd.state(voice = "[${Crowd.inVoice(Crowd.lars)}]"))
        val end = door.actions().single()
        assertEquals("timeout", end.text("k"))
        assertEquals(JsonNull, end["until"])
        for ((text, said) in listOf(
            "Mark as a bot" to """{"k":"bot","user":"${Crowd.lars}","on":true}""",
            "Mute in voice" to """{"k":"voice_mute","user":"${Crowd.lars}","on":true}""",
            "Disconnect from voice" to """{"k":"voice_kick","user":"${Crowd.lars}"}""",
        )) {
            app.nav.up(Place.Person(Water.URL, Crowd.lars))
            compose.waitForIdle()
            press("Moderation")
            press(text)
            assertEquals(action(said), door.actions().last())
        }
    }

    @Test
    fun theHeavierThingsHaveTheirPage() {
        moderate(Water.mei, "Ban…")
        assertEquals(listOf<Place>(Place.Moderation(Water.URL, Water.mei, "ban")), app.nav.pages)
        assertEquals("nothing is done by opening it", emptyList<Any>(), door.actions())
    }

    @Test
    fun aGroupIsSwitchedAndShowsWhatIsSo() {
        card(Water.mei)
        press("Groups")
        press("Shore crew")
        assertEquals(listOf(action("""{"k":"group_member","group":"${Crowd.shore}","user":"${Water.mei}","on":true}""")), door.actions())
        assertEquals("one may switch another", 1, app.nav.sheets.size)
    }

    @Test
    fun theOwnerIsLedToGivingThemCases() {
        card(Water.mei)
        press("Give cases…")
        assertEquals(Place.GiftCases(Water.URL, Water.mei), app.nav.sheets.last())
    }

    @Test
    fun aMemberIsOfferedNoModeration() {
        card(Water.jonas, Crowd.state("regular"))
        none("Moderation"); none("Groups"); none("Give cases"); none("Poke")
        press("Block")
        assertEquals(listOf(action("""{"t":"block","user":"${Water.jonas}","on":true}""")), door.requests("block"))
    }

    @Test
    fun aContactIsSavedForOneselfAloneAndARenameShows() {
        card(Water.mei)
        val sent = door.commands().size
        compose.onNodeWithContentDescription("Saved by you as a contact").assertDoesNotExist()
        press("Save contact")
        compose.onNodeWithContentDescription("Saved by you as a contact").assertExists()
        assertEquals(mapOf(Water.mei to "Mei"), app.store.contacts.value)
        none("Saved as Mei")
        assertEquals("no server is told", sent, door.commands().size)
        // Somebody else with the name is not the contact; the contact is, whatever they are called.
        tell(Crowd.state(members = listOf(Crowd.me("owner"), Water.member(Water.mei, "Mei ✓"), Water.member(Crowd.ines, "Mei"))))
        until { compose.onAllNodesWithText("Saved as Mei").fetchSemanticsNodes().isNotEmpty() }
        app.nav.instead(Place.Person(Water.URL, Crowd.ines))
        compose.waitForIdle()
        compose.onNodeWithContentDescription("Saved by you as a contact").assertDoesNotExist()
        app.nav.instead(Place.Person(Water.URL, Water.mei))
        compose.waitForIdle()
        press("Remove contact")
        compose.onNodeWithContentDescription("Saved by you as a contact").assertDoesNotExist()
        assertEquals(emptyMap<String, String>(), app.store.contacts.value)
    }

    @Test
    fun aGuestIsToldNothingOfHowOthersAreConnected() {
        card(Water.mei, Crowd.state("member"))
        none("Connection details"); none("Message"); none("Poke")
        assertEquals(emptyList<Any>(), door.requests("presence_get"))
    }

    @Test
    fun theCardAsksOnceAndSaysHowLongSomeoneIsIdle() {
        card(Water.mei)
        assertEquals(1, door.requests("presence_get").size)
        tell(Crowd.presence(Water.olivia), Crowd.frame("""{"t":"presence","presence":"no"}"""), Crowd.presence(Water.mei))
        until { compose.onAllNodesWithText("Idle for 14 min").fetchSemanticsNodes().isNotEmpty() }
        compose.mainClock.advanceTimeBy(20_000)
        assertEquals("a card at rest costs the server nothing", 1, door.requests("presence_get").size)
        press("Connection details")
        compose.mainClock.advanceTimeBy(9_000)
        assertTrue(door.requests("presence_get").size >= 3)
        assertEquals(1, door.requests("member_info").size)
    }

    @Test
    fun aMessageOpensTheConversationOrBeginsIt() {
        card(Water.mei)
        press("Message")
        assertEquals(listOf(action("""{"t":"dm_open","user":"${Water.mei}"}""")), door.requests("dm_open"))
        tell(Crowd.state(dms = """[{"channel":"${Water.DM}","peer":"${Water.mei}"}]"""))
        until { app.nav.dm == Water.URL to Water.DM }
        assertTrue(app.nav.dms && app.nav.sheets.isEmpty())

        app.nav.up(Place.Person(Water.URL, Water.mei))
        compose.waitForIdle()
        press("Message")
        assertEquals("what there is, is opened", 1, door.requests("dm_open").size)
    }

    @Test
    fun whoTakesNoMessagesSaysSo() {
        card(Water.mei)
        press("Message")
        tell(Crowd.frame("""{"t":"error","code":"blocked","message":"This person does not take direct messages."}"""))
        until { app.nav.remark == "This person does not take direct messages." }
        assertEquals("the card is still there", 1, app.nav.sheets.size)
    }

    @Test
    fun aPokeGoesOutAndItsAnswerIsShown() {
        card(Water.mei)
        press("Poke")
        field().performTextInput("  come \u202E here")
        compose.onNodeWithText("A poke is one line, without characters that turn the text around.").assertExists()
        field().performImeAction()
        assertTrue("it is not sent", door.commands().none { it.text("t") == "poke" })
        field().performTextReplacement("x".repeat(150))
        field().performImeAction()
        compose.waitForIdle()
        val sent = door.commands().single { it.text("t") == "poke" }
        assertEquals("x".repeat(100), sent.text("text"))
        assertEquals(Water.mei, sent.text("user"))
        tell(Crowd.frame("""{"t":"poked","id":"another"}"""))
        shadowOf(Looper.getMainLooper()).idle()
        assertNull(app.nav.remark)
        tell(Crowd.frame("""{"t":"poked","id":"${sent.text("id")}"}"""))
        until { app.nav.remark == "You poked Mei." }
    }

    @Test
    fun aPokeLiesOverWhateverIsOpenAndIsAnswered() {
        start { it.nav.to(Place.Settings()) }
        tell(Crowd.poke(1, Water.mei, "**now**"))
        until { app.pokes.notes.isNotEmpty() }
        compose.onNodeWithText("**now**").assertIsDisplayed()
        touch("Poke back")
        val sent = door.commands().single { it.text("t") == "poke" }
        assertEquals(Water.mei, sent.text("user"))
        assertTrue(app.pokes.notes.isEmpty())
    }

    private fun touch(text: String) { compose.onNodeWithText(text).performClick(); compose.waitForIdle() }

    @Test
    fun aFloodOfPokesStaysSmall() {
        start()
        for (at in 0 until 400 step 100) {
            tell(*Array(100) { Crowd.poke(at + it, Water.mei, "n ${at + it}") })
            until { app.pokes.notes.firstOrNull()?.text == "n ${at + 99}" }
        }
        assertEquals("one note for each person", 1, app.pokes.notes.size)
        tell(*Array(200) { Crowd.poke(1000 + it, Crowd.key(it), "m $it") })
        until { app.pokes.notes.firstOrNull()?.text == "m 199" }
        assertEquals(4, app.pokes.notes.size)
        compose.waitForIdle()
        compose.onAllNodesWithText("m 19", substring = true).assertCountEquals(2)
    }

    @Test
    fun aPokeThatIsNoneIsNotShown() {
        start()
        tell(
            """{"area":"server","t":"online","server":"${Water.URL}","id":"f","who":"","blocked":["${Water.mei}"],"dm_open":true}""",
            Crowd.poke(1, Water.mei, "blocked"),
            Crowd.frame("""{"t":"poke","from":"${Water.olivia}","id":"p2","text":"two\nlines"}"""),
            Crowd.frame("""{"t":"poke","from":{"a":1},"id":"p3","text":"x"}"""),
            Crowd.frame("""{"t":"poke","id":"p4"}"""),
            Crowd.poke(5, Water.olivia, "once"),
            Crowd.poke(5, Water.olivia, "twice"),
        )
        until { app.pokes.notes.isNotEmpty() }
        assertEquals(listOf("once"), app.pokes.notes.map { it.text })
        app.pokes.dismiss(app.pokes.notes[0])
        tell(Crowd.poke(5, Water.olivia, "again"), Crowd.poke(6, Crowd.anna, "after"))
        until { app.pokes.notes.isNotEmpty() }
        assertEquals("put away is put away", listOf("after"), app.pokes.notes.map { it.text })
    }

    @Test
    fun howLoudSomeoneIsIsSetAndKept() {
        val voice = "[${Crowd.inVoice(Water.mei, ""","screen":true""")},${Crowd.inVoice(Water.gus)}]"
        card(Water.mei, Crowd.state("regular", voice = voice))
        none("Watch screen")
        tell(*Crowd.call(Water.mei).toTypedArray())
        compose.waitForIdle()
        compose.onNodeWithText("In Lounge, sharing a screen").assertExists()
        compose.onNodeWithContentDescription("Volume of Mei: 100 %").performSemanticsAction(SemanticsActions.SetProgress) { it(1.52f) }
        compose.waitForIdle()
        assertEquals(1.5f, app.store.settings.value.volumes.getValue(Water.mei), 0.001f)
        assertEquals("1.5", door.commands().last { it.text("t") == "volume" }.text("gain"))
        press("Watch screen")
        assertEquals("true", door.commands().last { it.text("t") == "watch" }.text("on"))
        assertEquals(listOf<Place>(Place.Screen(Water.mei)), app.nav.pages)
    }

    @Test
    fun theListOpensACardAndRemembersTheGuests() {
        start { it.nav.drawer = Nav.Drawer.MEMBERS }
        compose.mainClock.advanceTimeBy(1000)
        none("Ines")
        compose.onNodeWithText("Guests — 2").performClick()
        compose.waitForIdle()
        compose.onNodeWithText("Ines").performClick()
        assertEquals(listOf<Place>(Place.Person(Water.URL, Crowd.ines)), app.nav.sheets)
        app.nav.down()
        app.nav.drawer = Nav.Drawer.NONE
        compose.mainClock.advanceTimeBy(1000); compose.waitForIdle()
        app.nav.drawer = Nav.Drawer.MEMBERS
        compose.mainClock.advanceTimeBy(1000); compose.waitForIdle()
        compose.onNodeWithText("Ines").assertExists()
    }

    @Test
    fun manyAreSearched() {
        start(Crowd.state(members = Crowd.members(Crowd.me("owner")) + List(2000) { Water.member(Crowd.key(it + 0x10000), "Person $it", online = false) })) {
            it.nav.drawer = Nav.Drawer.MEMBERS
        }
        // The chat below the open list is not there for a reader, and its field neither.
        until { compose.onAllNodes(hasSetTextAction()).fetchSemanticsNodes().size == 1 }
        field().performTextReplacement("person 1999")
        compose.waitForIdle()
        compose.onNode(hasText("Person 1999") and !hasSetTextAction()).assertExists()
        field().performTextReplacement("person 19999")
        compose.waitForIdle()
        compose.onNodeWithText("Nobody found.").assertExists()
    }
}
