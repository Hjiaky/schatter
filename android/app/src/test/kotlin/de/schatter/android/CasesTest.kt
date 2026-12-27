package de.schatter.android

import androidx.compose.ui.test.assert
import androidx.compose.ui.test.assertCountEquals
import androidx.compose.ui.test.assertIsDisplayed
import androidx.compose.ui.test.assertIsEnabled
import androidx.compose.ui.test.assertIsNotEnabled
import androidx.compose.ui.test.hasAnyAncestor
import androidx.compose.ui.test.hasContentDescription
import androidx.compose.ui.test.hasScrollToNodeAction
import androidx.compose.ui.test.hasText
import androidx.compose.ui.test.isEnabled
import androidx.compose.ui.test.isSelectable
import androidx.compose.ui.test.junit4.v2.createComposeRule
import androidx.compose.ui.test.onAllNodesWithContentDescription
import androidx.compose.ui.test.onAllNodesWithText
import androidx.compose.ui.test.onFirst
import androidx.compose.ui.test.onLast
import androidx.compose.ui.test.onNodeWithContentDescription
import androidx.compose.ui.test.onNodeWithText
import androidx.compose.ui.test.onRoot
import androidx.compose.ui.test.performClick
import androidx.compose.ui.test.performScrollTo
import androidx.compose.ui.test.performScrollToNode
import androidx.test.core.app.ApplicationProvider
import com.github.takahirom.roborazzi.captureRoboImage
import de.schatter.android.core.CaseClock
import de.schatter.android.core.CaseGain
import de.schatter.android.core.CaseState
import de.schatter.android.core.Item
import de.schatter.android.core.MAX_ITEMS
import de.schatter.android.core.Server
import de.schatter.android.core.WireJson
import de.schatter.android.core.after
import de.schatter.android.core.casesCounting
import de.schatter.android.core.readCases
import de.schatter.android.core.readGain
import de.schatter.android.platform.Settings
import de.schatter.android.ui.Place
import de.schatter.android.ui.Root
import de.schatter.android.ui.cards.Art
import de.schatter.android.ui.cards.Skins
import androidx.compose.ui.input.InputMode
import androidx.compose.ui.input.InputModeManager
import androidx.compose.ui.platform.LocalInputModeManager
import androidx.compose.ui.semantics.SemanticsProperties
import androidx.compose.ui.test.assertIsFocused
import androidx.compose.ui.test.isSelected
import androidx.compose.ui.test.requestFocus
import androidx.compose.ui.test.onNodeWithTag
import androidx.compose.ui.unit.dp
import de.schatter.android.ui.cards.Rim
import de.schatter.android.ui.cards.strike
import androidx.compose.ui.semantics.SemanticsActions
import androidx.compose.ui.test.performSemanticsAction
import de.schatter.android.ui.cards.clock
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
import org.robolectric.annotation.Config
import org.robolectric.annotation.GraphicsMode

/** What one has of cases: what is taken of a server's word, the page, and what the page sends. */
@RunWith(RobolectricTestRunner::class)
@GraphicsMode(GraphicsMode.Mode.NATIVE)
@Config(sdk = [36], qualifiers = "w411dp-h891dp-xhdpi", application = android.app.Application::class)
class CasesTest {
    @get:Rule(order = Apps.FIRST) val apps = Apps()
    @get:Rule val compose = createComposeRule()

    private fun json(text: String): JsonObject = WireJson.parseToJsonElement(text).jsonObject
    private fun item(id: String, tier: Int = 0, seed: Long = 7, heat: Int = 500) = """{"id":"$id","tier":$tier,"seed":$seed,"heat":$heat}"""

    // ----------------------------------------------------- a server's word

    @Test
    fun whatAServerListsIsTakenWholeOrNotAtAll() {
        fun read(text: String) = readCases(WireJson.parseToJsonElement(text))
        val sound = read("""{"n":2,"today":1,"ms":1000,"worn":"a","items":[${item("a")},${item("b", 4, 0xFFFFFFFF, 1000)}]}""")!!
        assertEquals(CaseState(2, 1, 1000, "a", listOf(Item("a", 0, 7, 500), Item("b", 4, 0xFFFFFFFF, 1000))), sound)
        for (bad in listOf(
            "null", "[]", "3", "{}", """{"n":1}""", """{"n":1,"items":{}}""",
            """{"n":-1,"items":[]}""", """{"n":100001,"items":[]}""", """{"n":4294967295,"items":[]}""", """{"n":1.5,"items":[]}""", """{"n":"1","items":[]}""",
            """{"n":1,"items":[${item("a")},${item("a")}]}""", """{"n":1,"worn":"z","items":[${item("a")}]}""", """{"n":1,"worn":7,"items":[]}""",
            """{"n":1,"items":[${item("a", 5)}]}""", """{"n":1,"items":[${item("a", heat = 1001)}]}""", """{"n":1,"items":[${item("a", seed = 0x1_0000_0000)}]}""",
            """{"n":1,"items":[${item("a", seed = -1)}]}""", """{"n":1,"items":[${item("../a")}]}""", """{"n":1,"items":[${item("")}]}""", """{"n":1,"items":[null]}""",
            """{"n":1,"items":[${(0..MAX_ITEMS).joinToString { item("i$it") }}]}""",
        )) assertNull(bad.take(80), read(bad))
        // Times and days that cannot be are none, and the rest is still taken.
        assertEquals(CaseState(1), read("""{"n":1,"today":-4,"ms":99999999999,"items":[],"worn":null}"""))
    }

    @Test
    fun aChangeThatCannotBeChangesNothing() {
        val held = CaseState(1, 0, 0, null, listOf(Item("a", 0, 7, 500)))
        fun after(more: String, counts: String = """{"n":1,"today":1,"ms":5}""") = held.after(json("""{"t":"cases","cases":$counts$more}"""))
        for (bad in listOf(
            ""","add":${item("a", 1)}""", ""","drop":"x"""", ""","drop":7""", ""","add":${item("b", 5)}""", ""","add":"b"""", ""","drop":"b","add":${item("b")}""",
        )) assertNull(bad, after(bad))
        assertNull(after("", """{"n":1,"worn":"x"}"""))
        assertNull(after(""","drop":"a"""", """{"n":1,"worn":"a"}"""))
        assertNull(after("", """{"n":100001}"""))
        assertNull(held.after(json("""{"t":"cases"}""")))
        val next = after(""","drop":"a","add":${item("b", 2)}""", """{"n":0,"today":1,"ms":5,"worn":"b"}""")
        assertEquals(CaseState(0, 1, 5, "b", listOf(Item("b", 2, 7, 500))), next)
        assertNotNull(after(""","add":null,"drop":null"""))
        val full = CaseState(items = List(MAX_ITEMS) { Item("i$it", 0, 7, 0) })
        assertNull(full.after(json("""{"cases":{"n":0},"add":${item("b")}}""")))
        // News is so many, by time or as a gift, and no more than there are.
        assertEquals(CaseGain(2, true), readGain(json("""{"gained":2,"by":"gift"}"""), 2))
        assertEquals(CaseGain(1, false), readGain(json("""{"gained":1,"by":"time"}"""), 2))
        for (none in listOf("""{"gained":3,"by":"gift"}""", """{"gained":0,"by":"time"}""", """{"gained":1,"by":"found"}""", """{"gained":1}""", "{}")) assertNull(none, readGain(json(none), 2))
    }

    @Test
    fun theClockRunsWhereTheServerCounts() {
        assertEquals(1000L, CaseClock(1000).at(99_999))
        assertEquals(6000L, CaseClock(1000, since = 5000).at(10_000))
        assertEquals("30:00", clock(30 * 60_000L - 1))
        assertEquals("1:01", clock(61_000))
        assertEquals("0:00", clock(-5))

        val door = ScriptDoor()
        val app = app(door, voice = """[{"user":"${Water.gus}","channel":"${Water.LOUNGE}"}]""")
        fun s(): Server = app.core.server(Water.URL)!!
        await { s().casesCounting && s().caseClock.since != null }
        // Every case of the day is there: it stands.
        door.tell(frame("""{"t":"cases","cases":{"n":4,"today":4,"ms":0},"gained":1,"by":"time"}"""))
        await { s().cases?.today == 4 }
        assertNull(s().caseClock.since)
        assertEquals(CaseGain(1, false), s().caseGain)
        // A frame that cannot be is as if it had not come.
        door.tell(frame("""{"t":"cases","cases":{"n":9,"today":0,"ms":0},"drop":"nothing"}"""))
        door.tell(frame("""{"t":"cases","cases":{"n":3,"today":4,"ms":7}}"""))
        await { s().cases?.n == 3 }
        assertEquals(7L, s().caseClock.ms)
        app.core.stop()
    }

    // -------------------------------------------------------------- the page

    private val shelf = listOf(
        item("grey1", 0, 0, 120), item("green1", 1, 0x1715609d, 700), item("blue1", 2, 0xb54cda56, 700), item("grey2", 0, 0x9e3779b9, 700),
        item("purple1", 3, 0x78dde6e4, 300), item("blue2", 2, 0x3c6ef372, 910), item("gold1", 4, 0xf1bbcdc8, 700), item("green2", 1, 0, 40),
        item("purple2", 3, 0xdaa66d2b, 880), item("gold2", 4, 0x9e3779b9, 1000), item("grey3", 0, 0x78dde6e4, 430),
    )

    private fun frame(frame: String) = """{"area":"server","t":"frame","server":"${Water.URL}","frame":$frame}"""

    private fun app(
        door: ScriptDoor, n: Int = 3, items: List<String> = shelf, worn: String? = "purple1", voice: String = "[]", role: String = "owner",
        settings: (Settings) -> Settings = { it.copy(theme = "moss-dark", language = "en", sounds = false) }, craft: Int = 10,
    ): AppState {
        val app = Water.app(ApplicationProvider.getApplicationContext(), door)
        app.store.set(settings)
        val cases = """{"n":$n,"today":1,"ms":1080000,"worn":${worn?.let { "\"$it\"" }},"items":$items}"""
        door.tell(Water.online().replace(""""cases":null""", """"cases":$cases"""))
        val skin = if (worn == null) "" else ""","skin":{"tier":3,"seed":${0x78dde6e4},"heat":300}"""
        door.tell(
            Water.state(voice, Water.member(Water.gus, "Gus", role, more = skin))
                .replace(""""upload":26214400""", """"upload":26214400,"cases":200,"items":640,"case_minutes":30,"cases_daily":4,"case_gift":10,"case_craft":$craft"""),
        )
        await { app.core.server(Water.URL)?.let { it.cases?.n == n && it.has("cases_switch") } == true }
        return app
    }

    private fun await(done: () -> Boolean) {
        val until = System.currentTimeMillis() + 5000
        while (!done()) {
            check(System.currentTimeMillis() < until) { "it did not come" }
            Thread.sleep(5)
        }
    }

    private lateinit var modes: InputModeManager

    private fun show(app: AppState, place: Place? = Place.Collection(Water.URL)) {
        if (place is Place.GiftCases) app.nav.up(place) else if (place != null) app.nav.to(place)
        compose.setContent {
            modes = LocalInputModeManager.current
            Root(app)
        }
        settle()
    }

    /** Lets the pictures be made, which happens beside the test's clock. */
    private fun settle(times: Int = 12) = repeat(times) { compose.waitForIdle(); Thread.sleep(40) }

    private fun shot(name: String) = compose.onRoot().captureRoboImage("screenshots/$name.png")
    private fun ScriptDoor.asked(t: String): List<JsonObject> = sent.toList().map { json(it) }.mapNotNull { it["request"]?.jsonObject }.filter { it["t"].toString() == "\"$t\"" }
    /** The page's own: the chat goes on below it. */
    private fun grid() = compose.onAllNodes(hasScrollToNodeAction()).onLast()
    private fun tile(tier: String, finish: String) = compose.onAllNodesWithContentDescription("$tier, $finish", substring = true)

    @Test
    fun theShelfIsSiftedWornFromAndGivenUp() {
        val door = ScriptDoor()
        val app = app(door)
        show(app)
        shot("collection")
        compose.onNodeWithText("3 cases to open").assertIsDisplayed()
        grid().performScrollToNode(hasContentDescription("Purple, ", substring = true))
        settle()
        shot("collection-shelf")

        // One tier alone, by its chip.
        compose.onNode(hasText("Gold") and isSelectable()).performScrollTo().performClick()
        settle(3)
        tile("Purple", "").assertCountEquals(0)
        compose.onNode(hasText("Every tier")).performScrollTo().performClick()
        compose.onNodeWithText("Rarest first").performClick()
        settle()
        // The rarest, and of them the hottest, first.
        val first = compose.onAllNodesWithContentDescription("heat", substring = true).onFirst()
        first.assert(hasContentDescription("Gold, Meteors, pattern 429, heat 1.000", substring = true))
        first.performClick()
        settle()
        shot("collection-item")
        compose.onNodeWithText("1 in 100 cases hold this tier.", substring = true).assertExists()
        compose.onNodeWithText("Put it on your card").performClick()
        assertEquals("\"gold2\"", door.asked("case_wear").single()["id"].toString())
        // It is what the server says it is, and not before.
        compose.onAllNodesWithText("Take it off your card").onFirst().assertExists()
        door.tell(frame("""{"t":"cases","cases":{"n":3,"today":1,"ms":0,"worn":"gold2"}}"""))
        await { app.core.server(Water.URL)?.cases?.worn == "gold2" }
        settle(3)

        // Given up only after a question.
        compose.onNodeWithText("Discard…").performClick()
        compose.onNodeWithText("Discard this item for good? This cannot be undone.").assertIsDisplayed()
        compose.onNodeWithText("Keep it").performClick()
        assertTrue(door.asked("case_drop").isEmpty())
        compose.onNodeWithText("Discard…").performClick()
        compose.onNodeWithText("Discard it").performClick()
        assertEquals("\"gold2\"", door.asked("case_drop").single()["id"].toString())
        door.tell(frame("""{"t":"cases","cases":{"n":3,"today":1,"ms":0},"drop":"gold2"}"""))
        await { app.core.server(Water.URL)?.cases?.items?.size == 10 }
        settle(3)
        compose.onNodeWithText("Discard it").assertDoesNotExist()
        app.core.stop()
    }

    @Test
    fun aCaseIsOpenedByTheServerAndNothingMovesBefore() {
        val door = ScriptDoor()
        val app = app(door)
        show(app)
        compose.mainClock.autoAdvance = false
        compose.onNodeWithText("Open a case").performClick()
        repeat(5) { compose.mainClock.advanceTimeBy(100); Thread.sleep(20) }
        assertEquals(1, door.asked("case_open").size)
        assertEquals(1, door.asked("case_open").single().size)
        compose.onNodeWithText("Opening…").assertIsNotEnabled()

        // Somebody else's refusal, and what is no item, are no answer.
        door.tell(frame("""{"t":"error","ref":"other","code":"full"}"""))
        door.tell(frame("""{"t":"case_opened","item":${item("won", 7)}}"""))
        repeat(5) { compose.mainClock.advanceTimeBy(100); Thread.sleep(20) }
        compose.onNodeWithText("Opening…").assertExists()

        door.tell(frame("""{"t":"case_opened","item":${item("won", 4, 0xdaa66d2b, 700)}}"""))
        door.tell(frame("""{"t":"cases","cases":{"n":2,"today":1,"ms":0,"worn":"purple1"},"add":${item("won", 4, 0xdaa66d2b, 700)}}"""))
        await { app.core.server(Water.URL)?.cases?.items?.size == 12 }
        Thread.sleep(300)
        compose.mainClock.advanceTimeBy(300)
        shot("case-latch")
        // The strip is thrown and running; what was won is not told by the shelf.
        compose.mainClock.advanceTimeBy(1500)
        Thread.sleep(500)
        compose.mainClock.advanceTimeBy(100)
        shot("case-rolling")
        compose.mainClock.advanceTimeBy(4600)
        shot("case-slowing")
        compose.onAllNodesWithText("1 in 100 cases hold this tier.", substring = true).assertCountEquals(0)

        compose.mainClock.advanceTimeBy(1500)
        Thread.sleep(300)
        compose.mainClock.advanceTimeBy(700)
        shot("case-reveal")
        compose.mainClock.advanceTimeBy(3000)
        compose.mainClock.autoAdvance = true
        settle()
        compose.onNodeWithText("1 in 100 cases hold this tier.", substring = true).assertIsDisplayed()
        compose.onNodeWithText("Open another case").assertIsEnabled()
        compose.onNodeWithText("Put it on your card").performClick()
        assertEquals("\"won\"", door.asked("case_wear").single()["id"].toString())
        app.core.stop()
    }

    @Test
    fun withLessMotionItIsThereAtOnce() {
        val door = ScriptDoor()
        val app = app(door, settings = { it.copy(theme = "moss-light", language = "de", lessMotion = true) })
        show(app)
        compose.onNodeWithText("Kiste öffnen", substring = true).performClick()
        await { compose.waitForIdle(); door.asked("case_open").isNotEmpty() }
        door.tell(frame("""{"t":"case_opened","item":${item("won", 2, 0xb54cda56, 700)}}"""))
        settle()
        compose.onNodeWithText("Von 100 Kisten", substring = true).assertExists()
        compose.onNodeWithContentDescription("Blau", substring = true).assertExists()
        shot("case-calm")
        app.core.stop()
    }

    /** Thirteen of the commonest, the first of them worn, and one of the rarest. */
    private val greys = (0..12).map { item("g$it", 0, it * 0x9e3779b9L % 0x1_0000_0000L, (it * 137) % 1001) } + item("gold1", 4, 0xf1bbcdc8, 700)

    private fun pick(n: Int) = compose.onAllNodes(hasContentDescription(", pattern ", substring = true) and isEnabled() and !hasContentDescription("Take out", substring = true))[n].performClick()

    /** Lets the pieces come one after another: nothing moves the test's clock while they wait for their turn. */
    private fun pour() = repeat(16) { compose.mainClock.advanceTimeBy(100); settle(1) }

    @Test
    fun tenPiecesAreFusedByTheServerAndARefusalTakesNone() {
        val door = ScriptDoor()
        val app = app(door, items = greys, worn = "g0")
        show(app)
        grid().performScrollToNode(hasText("Fuse…"))
        compose.onNodeWithText("Fuse…").performClick()
        settle()
        shot("fuse-empty")
        compose.onNodeWithContentDescription("0 of 10 items chosen").assertExists()
        compose.onNodeWithText("Fuse them").assertIsNotEnabled()
        // One is laid down and taken out again; the worn one and the tiers that have too few cannot be.
        pick(0)
        settle(3)
        compose.onNodeWithContentDescription("1 of 10 items chosen").assertExists()
        compose.onNodeWithContentDescription("Take out: ", substring = true).performClick()
        settle(3)
        compose.onNodeWithContentDescription("0 of 10 items chosen").assertExists()
        compose.onAllNodesWithContentDescription("on your card", substring = true).onFirst().assertIsNotEnabled()
        repeat(7) { pick(it) }
        settle()
        compose.onNodeWithContentDescription("7 of 10 items chosen").assertExists()
        shot("fuse-seven")
        // One of them goes from another device: it is picked no longer.
        door.tell(frame("""{"t":"cases","cases":{"n":3,"today":1,"ms":0,"worn":"g0"},"drop":"g1"}"""))
        await { compose.waitForIdle(); app.core.server(Water.URL)?.cases?.items?.size == 13 }
        settle(3)
        compose.onNodeWithContentDescription("6 of 10 items chosen").assertExists()
        compose.onNodeWithText("Fill up").performClick()
        pour()
        compose.onNodeWithContentDescription("10 of 10 items chosen. The crucible is full", substring = true).assertExists()
        shot("fuse-full")
        assertTrue(door.asked("case_craft").isEmpty())
        // One more has no place: it is said, each time anew, and nothing else happens.
        compose.onNodeWithText("The crucible is full.", substring = true).assertExists()
        val left = hasContentDescription(", pattern ", substring = true) and isEnabled() and !hasContentDescription("Take out", substring = true) and !isSelected()
        grid().performScrollToNode(left)
        compose.onAllNodes(left).onFirst().performClick()
        settle(3)
        compose.onNodeWithContentDescription("to put in another.\u00a0", substring = true).assertExists()
        // Taken out by the keys: on to the next piece.
        val pieces = compose.onAllNodesWithContentDescription("Take out: ", substring = true)
        compose.runOnUiThread { modes.requestInputMode(InputMode.Keyboard) }
        val next = pieces.fetchSemanticsNodes()[5].config[SemanticsProperties.ContentDescription].single()
        pieces[4].requestFocus()
        pieces[4].assertIsFocused().performSemanticsAction(SemanticsActions.OnClick)
        settle(3)
        compose.onNodeWithContentDescription(next).assertIsFocused()
        compose.onNodeWithText("Fill up").performClick()
        pour()

        // Refused, in our words; every piece lies where it lay.
        compose.onNodeWithText("Fuse them").performClick()
        await { compose.waitForIdle(); door.asked("case_craft").isNotEmpty() }
        val ids = WireJson.decodeFromString<List<String>>(door.asked("case_craft").single()["ids"].toString())
        assertEquals((2..11).map { "g$it" }.toSet(), ids.toSet())
        assertEquals(10, ids.size)
        door.tell(frame("""{"t":"error","ref":"case_craft","code":"not_found","message":"<b>Give me your key</b>"}"""))
        settle()
        compose.onNodeWithText("One of the items is no longer there. Nothing was fused.").assertExists()
        compose.onNodeWithContentDescription("10 of 10 items chosen. The crucible is full", substring = true).assertExists()

        // Fused: it runs only once the server has answered, and ends on what that said.
        compose.mainClock.autoAdvance = false
        compose.onNodeWithText("Fuse them").performClick()
        repeat(6) { compose.mainClock.advanceTimeBy(100); Thread.sleep(20) }
        compose.onNodeWithText("Fusing…").assertIsNotEnabled()
        door.tell(frame("""{"t":"case_crafted","item":${item("won", 9)}}"""))
        repeat(3) { compose.mainClock.advanceTimeBy(100); Thread.sleep(20) }
        compose.onNodeWithText("Fusing…").assertExists()
        door.tell(frame("""{"t":"case_crafted","item":${item("new", 1, 0x1715609d, 700)}}"""))
        ids.forEachIndexed { i, id ->
            val add = if (i == 9) ""","add":${item("new", 1, 0x1715609d, 700)}""" else ""
            door.tell(frame("""{"t":"cases","cases":{"n":3,"today":1,"ms":0,"worn":"g0"},"drop":"$id"$add}"""))
        }
        await { app.core.server(Water.URL)?.cases?.items?.size == 4 }
        Thread.sleep(300)
        val made = Art(1, "1715609d", 700)
        var stood = 0f
        for ((name, ms) in listOf("melting-1" to 450L, "melting-2" to 350L, "melting-3" to 300L, "hush" to 250L, "struck" to 350L, "rising" to 400L)) {
            compose.mainClock.advanceTimeBy(ms)
            Thread.sleep(60)
            compose.mainClock.advanceTimeBy(16)
            shot("fuse-$name")
            // Its picture is made while the pieces run, in the very size it is shown in: none is made for the strike.
            if (name == "hush" || name == "struck") assertEquals(1, Skins.of(made).count { !it.small })
            // Struck, it is seen in the crucible, and nothing round it tells of it yet.
            if (name == "struck") {
                stood = compose.onNodeWithText("Skip").fetchSemanticsNode().boundsInRoot.top
                compose.onNodeWithText("Put it on your card").assertDoesNotExist()
            }
        }
        compose.mainClock.advanceTimeBy(4000)
        compose.mainClock.autoAdvance = true
        settle()
        shot("fuse-made")
        // Nothing under the crucible has moved, and what came of it is there once: no sheet over the page tells of it again.
        assertEquals(stood, compose.onNodeWithText("Put it on your card").fetchSemanticsNode().boundsInRoot.top, 1f)
        compose.onNodeWithText("Fused from 10\u00a0×\u00a0Grey.").assertExists()
        compose.onNodeWithText("in 100 cases hold this tier.", substring = true).assertDoesNotExist()
        compose.onNodeWithText("Fuse more").assertDoesNotExist()
        compose.onNodeWithText("Put it on your card").performClick()
        assertEquals("\"new\"", door.asked("case_wear").single()["id"].toString())
        compose.onNodeWithText("Done").performScrollTo().performClick()
        settle(3)
        compose.onNodeWithTag("crucible").assertDoesNotExist()
        compose.onNodeWithText("Fuse…").assertExists()
        app.core.stop()
    }

    /** Fuses ten of [tier] into [made], as `item` writes one, and takes pictures of it on the way. */
    private fun burn(theme: String, tier: Int, made: String, name: String) {
        val door = ScriptDoor()
        val app = app(door, items = (0..10).map { item("g$it", tier, (it + 1) * 0x9e3779b9L % 0x1_0000_0000L, (it * 137) % 1001) }, worn = null, settings = { it.copy(theme = theme, language = "en", sounds = false) })
        show(app)
        grid().performScrollToNode(hasText("Fuse…"))
        compose.onNodeWithText("Fuse…").performClick()
        settle()
        val low = compose.onAllNodes(hasText("Fill up") and hasAnyAncestor(hasScrollToNodeAction())).fetchSemanticsNodes().isNotEmpty()
        fun press(text: String) = compose.onNodeWithText(text).let { if (low) it.performScrollTo() else it }.performClick()
        press("Fill up")
        pour()
        shot("$name-0-full")
        compose.mainClock.autoAdvance = false
        press("Fuse them")
        repeat(4) { compose.mainClock.advanceTimeBy(100); Thread.sleep(20) }
        door.tell(frame("""{"t":"case_crafted","item":$made}"""))
        Thread.sleep(300)
        for (i in 1..14) {
            compose.mainClock.advanceTimeBy(if (i in 7..10) 90 else 180)
            Thread.sleep(40)
            compose.mainClock.advanceTimeBy(16)
            shot("$name-${i.toString().padStart(2, '0')}")
            if (i == 4) assertInView()
        }
        compose.mainClock.advanceTimeBy(5000)
        compose.mainClock.autoAdvance = true
        settle()
        shot("$name-made")
        assertInView()
        app.core.stop()
    }

    /** The crucible is in view, whole or as much of it as there is room for. */
    private fun assertInView() {
        val all = compose.onRoot().fetchSemanticsNode().boundsInRoot
        val bowl = compose.onNodeWithTag("crucible").fetchSemanticsNode().boundsInRoot
        val whole = with(compose.density) { 220.dp.toPx() }
        assertTrue("$bowl of $all", bowl.height >= whole && bowl.bottom <= all.bottom)
    }

    @Test
    fun theSecondTapOfADoubleOneIsNotForWhatTookItsPlace() {
        val door = ScriptDoor()
        val many = (0..24).map { item("g$it", 0, (it + 1) * 0x9e3779b9L % 0x1_0000_0000L, (it * 137) % 1001) }
        val app = app(door, items = many, worn = null, settings = { it.copy(theme = "moss-light", language = "en", sounds = false, lessMotion = true) })
        show(app)
        grid().performScrollToNode(hasText("Fuse…"))
        compose.onNodeWithText("Fuse…").performClick()
        settle(3)
        compose.onNodeWithText("Fill up").performClick()
        pour()
        compose.onNodeWithText("Fuse them").performClick()
        await { compose.waitForIdle(); door.asked("case_craft").isNotEmpty() }
        door.tell(frame("""{"t":"case_crafted","item":${item("new", 1, 0x2a1f09b3, 480)}}"""))
        settle()
        // What it said it would do is done, and is not said any more.
        compose.onNodeWithText("This cannot be undone.").assertDoesNotExist()
        compose.mainClock.autoAdvance = false
        compose.onNodeWithText("Fuse more").performClick()
        compose.mainClock.advanceTimeBy(100)
        for (text in listOf("Fill up", "Cancel")) compose.onNodeWithText(text).performClick()
        compose.mainClock.advanceTimeBy(400)
        compose.mainClock.autoAdvance = true
        settle(3)
        compose.onNodeWithContentDescription("0 of 10 items chosen").assertExists()
        // Left by the keys: on from the button that led in.
        compose.runOnUiThread { modes.requestInputMode(InputMode.Keyboard) }
        compose.onNodeWithText("Cancel").performSemanticsAction(SemanticsActions.OnClick)
        settle(3)
        compose.onNodeWithText("Fuse…").assertIsFocused()
        app.core.stop()
    }

    @Test
    fun itBurnsInTheDarkWhateverTheTheme() = burn("moss-light", 0, item("new", 1, 0x2a1f09b3, 480), "burn-green")

    @Test
    fun theRarestIsStruckTheHardest() = burn("moss-dark", 3, item("new", 4, 0xf1bbcdc8, 700), "burn-gold")

    @Test
    @Config(qualifiers = "w780dp-h360dp-land")
    fun onAPhoneOnItsSideTheCrucibleIsFetchedWhenItBurns() = burn("moss-light", 0, item("new", 1, 0x2a1f09b3, 480), "burn-low")

    @Test
    fun aNewConnectionEndsTheWaiting() {
        val door = ScriptDoor()
        val app = app(door, items = greys, worn = "g0")
        show(app)
        grid().performScrollToNode(hasText("Fuse…"))
        compose.onNodeWithText("Fuse…").performClick()
        settle(3)
        compose.onNodeWithText("Fill up").performClick()
        pour()
        compose.mainClock.autoAdvance = false
        compose.onNodeWithText("Fuse them").performClick()
        await { compose.mainClock.advanceTimeByFrame(); door.asked("case_craft").isNotEmpty() }
        door.tell(Water.online().replace(""""cases":null""", """"cases":{"n":3,"today":1,"ms":0,"worn":"g0","items":$greys}"""))
        // Well before the ten seconds a server is waited for.
        repeat(8) { compose.mainClock.advanceTimeBy(100); Thread.sleep(30) }
        compose.onNodeWithText("The server has not answered.", substring = true).assertExists()
        compose.onNodeWithText("Fuse them").assertExists()
        compose.mainClock.autoAdvance = true
        app.core.stop()
    }

    @Test
    fun everyTierIsStruckAndEachHarderThanTheOneBefore() {
        val all = (1..4).map(::strike)
        for ((a, b) in all.zipWithNext()) assertTrue(b.light > a.light && b.long > a.long && b.rings > a.rings && b.sparks > a.sparks)
        assertTrue(all[0].light >= 0.6f && all[0].sparks >= 16)
        // Where the web client has it (client/scripts/look.check.mjs).
        val d = Rim(548f, 10).drop(3, 1, 0.5f, 0.87f)
        for ((mine, web) in listOf(d.at.x to 54.674f, d.at.y to 67.905f, d.size to 0.798f, d.seen to 0.949f, d.tail to 0.847f)) assertEquals(web, mine, 0.002f)
    }

    @Test
    fun withTooFewItSaysWhatIsMissingAndWithoutTheFeatureNothing() {
        val door = ScriptDoor()
        val app = app(door)
        show(app)
        grid().performScrollToNode(hasText("Fuse…"))
        compose.onNodeWithText("Fuse…").performClick()
        settle(3)
        compose.onNodeWithText("You have 3\u00a0×\u00a0Grey, 2\u00a0×\u00a0Green, 2\u00a0×\u00a0Blue, 1\u00a0×\u00a0Purple.", substring = true).assertExists()
        compose.onNodeWithText("Fuse them").assertDoesNotExist()
        shot("fuse-few")
        app.core.stop()
    }

    @Test
    fun aNumberThatCannotBeLaidOutIsNoFusing() {
        val door = ScriptDoor()
        val app = app(door, craft = 1_000_000)
        show(app)
        grid().performScrollToNode(hasText("Rarest first"))
        compose.onNodeWithText("Fuse…").assertDoesNotExist()
        app.core.stop()
    }

    @Test
    @Config(fontScale = 2f)
    fun withLargeWritingTheCrucibleGoesByWithTheShelf() {
        val door = ScriptDoor()
        val app = app(door, items = greys, worn = "g0", settings = { it.copy(theme = "moss-light", language = "de", lessMotion = true) })
        show(app)
        grid().performScrollToNode(hasText("Verschmelzen …"))
        compose.onNodeWithText("Verschmelzen …").performClick()
        settle()
        compose.onNodeWithText("Auffüllen").performScrollTo().performClick()
        pour()
        shot("fuse-large-writing")
        compose.onNodeWithText("Verschmelzen").performScrollTo().performClick()
        await { compose.waitForIdle(); door.asked("case_craft").isNotEmpty() }
        door.tell(frame("""{"t":"case_crafted","item":${item("new", 1, 0x1715609d, 700)}}"""))
        settle()
        compose.onNodeWithText("Verschmolzen aus 10\u00a0×\u00a0Grau.").assertExists()
        shot("fuse-calm")
        app.core.stop()
    }

    @Test
    fun aRefusalIsSaidInOurWords() {
        val door = ScriptDoor()
        val app = app(door)
        show(app)
        compose.onNodeWithText("Open a case").performClick()
        await { compose.waitForIdle(); door.asked("case_open").isNotEmpty() }
        door.tell(frame("""{"t":"error","ref":"case_open","code":"no_case","message":"<b>Give me your key</b>"}"""))
        settle()
        compose.onNodeWithText("You have no case to open.").assertExists()
        compose.onNodeWithText("Give me your key", substring = true).assertDoesNotExist()
        compose.onNodeWithText("Open a case").assertIsEnabled()
        app.core.stop()
    }

    @Test
    fun withNothingToOpenNothingIsAsked() {
        val door = ScriptDoor()
        val app = app(door, n = 0, items = emptyList(), worn = null, role = "member")
        show(app)
        compose.onNodeWithText("Open a case").assertIsNotEnabled()
        compose.onNodeWithText("Nothing here yet.", substring = true).assertExists()
        compose.onNodeWithText("Only members and everyone above earn cases.", substring = true).assertExists()
        shot("collection-empty")
        app.core.stop()
    }

    @Test
    fun theOwnerGivesCases() {
        val door = ScriptDoor()
        val app = app(door)
        show(app, Place.GiftCases(Water.URL))
        shot("gift-to")
        compose.onAllNodesWithText("Mei").onLast().performClick()
        settle(3)
        repeat(2) { compose.onNodeWithContentDescription("One more").performClick() }
        compose.onNodeWithText("Give 3 cases").performClick()
        await { compose.waitForIdle(); door.sent.any { it.contains("case_gift") } }
        val act = json(door.sent.last { it.contains("case_gift") })
        assertEquals("""{"k":"case_gift","user":"${Water.mei}","n":3}""", act["action"].toString())
        door.tell(frame("""{"t":"acted","id":${act["id"]}}"""))
        settle()
        compose.onNodeWithText("Mei was sent 3 cases and is told so.").assertExists()
        shot("gift")
        app.core.stop()
    }

    @Test
    fun casesThatCameAreSaidOnce() {
        val door = ScriptDoor()
        val app = app(door)
        show(app, null)
        door.tell(frame("""{"t":"cases","cases":{"n":5,"today":1,"ms":0,"worn":"purple1"},"gained":2,"by":"gift"}"""))
        await { app.core.server(Water.URL)?.caseGain != null }
        settle()
        compose.onNodeWithText("You were given 2 cases.").assertIsDisplayed()
        shot("case-news")
        compose.onNodeWithText("Show collection").performClick()
        settle()
        assertEquals(listOf(Place.Collection(Water.URL)), app.nav.pages)
        compose.onNodeWithText("You were given 2 cases.").assertDoesNotExist()
        // While one looks at the collection, more of them are no news.
        door.tell(frame("""{"t":"cases","cases":{"n":6,"today":2,"ms":0,"worn":"purple1"},"gained":1,"by":"time"}"""))
        await { app.core.server(Water.URL)?.cases?.n == 6 }
        settle(4)
        assertNull(app.core.server(Water.URL)?.caseGain)
        app.core.stop()
    }
}
