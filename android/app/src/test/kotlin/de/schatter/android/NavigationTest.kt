package de.schatter.android

import android.app.Application
import android.os.Looper
import androidx.activity.BackEventCompat
import androidx.activity.ComponentActivity
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.semantics.SemanticsActions
import androidx.compose.ui.test.SemanticsMatcher
import androidx.compose.ui.test.TouchInjectionScope
import androidx.compose.ui.test.assertIsDisplayed
import androidx.compose.ui.test.hasClickAction
import androidx.compose.ui.test.hasText
import androidx.compose.ui.test.junit4.v2.createAndroidComposeRule
import androidx.compose.ui.test.onNodeWithContentDescription
import androidx.compose.ui.test.onNodeWithText
import androidx.compose.ui.test.onRoot
import androidx.compose.ui.test.performClick
import androidx.compose.ui.test.performSemanticsAction
import androidx.compose.ui.test.performTextInput
import androidx.compose.ui.test.performTouchInput
import de.schatter.android.core.Channel
import de.schatter.android.core.ChannelKind
import de.schatter.android.core.Status
import de.schatter.android.core.WireJson
import de.schatter.android.core.text
import de.schatter.android.ui.Nav.Drawer
import de.schatter.android.ui.Place
import de.schatter.android.ui.Root
import de.schatter.android.ui.shell.codeOf
import de.schatter.android.ui.shell.placeFor
import kotlinx.serialization.json.JsonObject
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

/** The ways through the app: what a finger does, and what the server is asked for. */
@RunWith(RobolectricTestRunner::class)
@Config(sdk = [36], qualifiers = "w411dp-h891dp-xhdpi", application = Application::class)
class NavigationTest {
    @get:Rule val compose = createAndroidComposeRule<ComponentActivity>()
    private val door = ScriptDoor()
    private lateinit var app: AppState

    private fun start(role: String = "admin", before: () -> Unit = {}) {
        app = Harbour.app(compose.activity.applicationContext, door, role)
        app.store.set { it.copy(language = "en") }
        before()
        compose.setContent { Root(app) }
        compose.waitForIdle()
    }

    private fun touch(what: TouchInjectionScope.() -> Unit) {
        compose.onRoot().performTouchInput(what)
        compose.waitForIdle()
    }

    private val drawer get() = compose.runOnIdle { app.nav.drawer }
    private fun sent(t: String) = door.sent.map { WireJson.parseToJsonElement(it).jsonObject }.filter { it.text("t") == t }
    private fun row(name: String) = compose.onNode(hasText(name) and hasClickAction())

    /** From [from] by [by] of the width, in steps of 16 ms. */
    private fun TouchInjectionScope.pull(from: Float, by: Float, millis: Long, y: Float = 0.3f, lift: Boolean = true) {
        down(Offset(width * from, height * y))
        val steps = (millis / 16).toInt()
        repeat(steps) { moveBy(Offset(width * by / steps, 0f), 16) }
        if (lift) up()
    }

    // ---------------------------------------------------------------- drawers

    @Test fun a_pull_from_the_middle_of_the_chat_opens_the_list_and_one_back_shuts_it() {
        start()
        touch { pull(0.4f, 0.55f, 600) }
        assertEquals(Drawer.NAV, drawer)
        row("boats").assertIsDisplayed()
        touch { pull(0.8f, -0.6f, 600) }
        assertEquals(Drawer.NONE, drawer)
        // And on: the members come from the other side. Over a message that pull answers it.
        touch { pull(0.8f, -0.5f, 600, y = 0.03f) }
        assertEquals(Drawer.MEMBERS, drawer)
        touch { pull(0.4f, 0.55f, 600) }
        assertEquals("one pull moves one drawer", Drawer.NONE, drawer)
    }

    @Test fun it_follows_the_finger_and_settles_by_where_it_is_or_how_it_was_thrown() {
        start()
        touch { pull(0.4f, 0.2f, 600, lift = false) }
        // Under the finger, though nothing is decided.
        row("boats").assertExists()
        assertEquals(Drawer.NONE, drawer)
        touch { advanceEventTime(200); up() }
        assertEquals("let go before the half", Drawer.NONE, drawer)
        touch { pull(0.4f, 0.2f, 64) }
        assertEquals("thrown", Drawer.NAV, drawer)
        touch { pull(0.8f, -0.2f, 64) }
        assertEquals("thrown back", Drawer.NONE, drawer)
    }

    @Test fun a_pull_down_scrolls_and_opens_nothing() {
        start()
        touch { down(Offset(width * 0.4f, height * 0.3f)); repeat(20) { moveBy(Offset(width * 0.01f, height * 0.02f), 16) }; up() }
        assertEquals(Drawer.NONE, drawer)
    }

    @Test fun back_shuts_the_drawer_before_anything_else() {
        start { app.nav.drawer = Drawer.NAV }
        compose.runOnUiThread { compose.activity.onBackPressedDispatcher.onBackPressed() }
        assertEquals(Drawer.NONE, drawer)
        // With a menu over it that goes first.
        compose.runOnUiThread { app.nav.drawer = Drawer.NAV; app.nav.up(Place.UserMenu) }
        compose.waitForIdle()
        compose.runOnUiThread { compose.activity.onBackPressedDispatcher.onBackPressed() }
        compose.waitForIdle()
        assertEquals(Drawer.NAV, drawer)
        assertTrue(app.nav.sheets.isEmpty())
    }

    @Test fun a_back_gesture_that_was_not_meant_leaves_it_open() {
        start { app.nav.drawer = Drawer.NAV }
        val back = compose.activity.onBackPressedDispatcher
        compose.runOnUiThread {
            back.dispatchOnBackStarted(BackEventCompat(0f, 0f, 0f, BackEventCompat.EDGE_LEFT))
            back.dispatchOnBackProgressed(BackEventCompat(50f, 0f, 0.6f, BackEventCompat.EDGE_LEFT))
        }
        compose.waitForIdle()
        compose.runOnUiThread { back.dispatchOnBackCancelled() }
        compose.waitForIdle()
        assertEquals(Drawer.NAV, drawer)
        row("boats").assertIsDisplayed()
    }

    @Test fun a_tap_beside_the_drawer_shuts_it() {
        start { app.nav.drawer = Drawer.NAV }
        touch { down(Offset(width * 0.95f, height * 0.5f)); up() }
        assertEquals(Drawer.NONE, drawer)
    }

    @Test @Config(qualifiers = "w1280dp-h800dp-land-mdpi")
    fun with_room_the_columns_stay_and_the_members_fold() {
        start()
        row("boats").assertIsDisplayed()
        compose.onNodeWithContentDescription("Open navigation").assertDoesNotExist()
        // In the voice channel and among the members.
        val people = { compose.onAllNodes(hasText("Olivia") and hasClickAction()).fetchSemanticsNodes().size }
        val before = people()
        compose.runOnUiThread { app.nav.drawer = Drawer.MEMBERS }
        compose.waitForIdle()
        assertEquals(before - 1, people())
        assertEquals(Drawer.NONE, drawer)
        assertTrue(app.store.settings.value.membersFolded)
        touch { pull(0.4f, 0.4f, 300) }
        assertEquals(Drawer.NONE, drawer)
    }

    // --------------------------------------------------------- rail and lists

    @Test fun a_channel_opens_by_a_tap_a_voice_channel_too_and_nobody_is_put_into_a_call() {
        start { app.nav.drawer = Drawer.NAV }
        row("Lounge").performClick()
        compose.waitForIdle()
        assertEquals(Drawer.NONE, drawer)
        assertEquals(Water.LOUNGE, app.channelOf(app.core.server(Water.URL)!!))
        assertTrue(sent("join").isEmpty())
    }

    @Test fun the_rail_says_what_waits_and_a_long_press_opens_the_menu_without_going_there() {
        start { app.nav.drawer = Drawer.NAV }
        compose.onNodeWithContentDescription("Still Water, 2 mentions").assertIsDisplayed()
        compose.onNodeWithContentDescription("Direct messages, 1 mention").assertIsDisplayed()
        compose.onNodeWithContentDescription("Server 1").performTouchInput { down(center); advanceEventTime(1000); up() }
        compose.waitForIdle()
        assertEquals(listOf(Place.ServerMenu("https://s1.example")), app.nav.sheets)
        assertEquals(Water.URL, app.nav.server)
    }

    @Test fun a_server_is_come_back_to_at_a_channel_and_the_conversations_at_the_last_one() {
        start { app.open(Water.URL, Water.BOATS); app.open(Water.URL, Water.DM) }
        val water = { app.core.server(Water.URL)!! }
        assertTrue(app.nav.dms)
        compose.runOnUiThread { app.show(Water.URL) }
        assertEquals(Water.BOATS, app.channelOf(water()))
        // Something new is in it: it is not opened, and so read, before one chose to look.
        compose.runOnUiThread { app.openDms() }
        assertNull(app.channelOf(water()))
        compose.waitForIdle()
        compose.onNodeWithText("Pick a conversation on the left.").assertIsDisplayed()
    }

    @Test fun a_screen_is_watched_from_the_list() {
        start {
            door.tell("""{"area":"voice","t":"call","status":"connected","server":"${Water.URL}","channel":"${Water.LOUNGE}"}""")
            until { app.core.call.value.on }
            app.nav.drawer = Drawer.NAV
        }
        // Not that of someone in a channel one is not in.
        compose.onNodeWithContentDescription("Watch the screen of Jonas").assertDoesNotExist()
        compose.onNodeWithContentDescription("Watch the screen of Mei").performClick()
        compose.waitForIdle()
        assertEquals(Water.mei to "true", sent("watch").single().let { it.text("user") to it.text("on") })
        assertEquals(Drawer.NONE, drawer)
        assertEquals(listOf(Place.Screen(Water.mei)), app.nav.pages)
    }

    // ------------------------------------------------------------------ menus

    @Test fun a_member_is_offered_nothing_a_server_would_refuse() {
        start("regular") { app.nav.drawer = Drawer.NAV; app.nav.up(Place.ServerMenu(Water.URL)) }
        compose.onNodeWithText("Copy address").assertExists()
        compose.onNodeWithText("Leave server").assertExists()
        for (not in listOf("New text channel", "Moderation", "Groups and access", "Server settings", "Invite people")) compose.onNodeWithText(not).assertDoesNotExist()
        compose.onNodeWithContentDescription("New text channel").assertDoesNotExist()
    }

    @Test fun a_call_is_joined_from_the_menu_as_from_its_page() {
        start("regular") { app.nav.up(Place.ChannelMenu(Water.URL, Water.QUIET)) }
        compose.onNodeWithText("Join voice").performClick()
        compose.waitForIdle()
        // The microphone is not allowed: one only listens, and is shown as that.
        assertEquals(Water.QUIET to "true", sent("join").single().let { it.text("channel") to it.text("muted") })
    }

    @Test fun marking_read_and_leaving_are_asked_of_the_server() {
        start("regular") { app.nav.up(Place.ChannelMenu(Water.URL, Water.BOATS)) }
        compose.onNodeWithText("Mark as read").performClick()
        compose.waitForIdle()
        assertEquals(listOf("7"), sent("read").map { it.text("seq") })

        compose.runOnUiThread { app.nav.up(Place.ServerMenu(Water.URL)) }
        compose.waitForIdle()
        compose.onNodeWithText("Leave server").performClick()
        compose.waitForIdle()
        assertTrue("not before it is confirmed", sent("act").isEmpty())
        compose.onNodeWithText("Leave").performClick()
        compose.waitForIdle()
        val act = sent("act").single()
        assertEquals("leave", (act["action"] as JsonObject).text("k"))
        assertTrue("on the list until the server has done it", sent("remove").isEmpty())
        door.tell("""{"area":"server","t":"frame","server":"${Water.URL}","frame":{"t":"acted","id":"${act.text("id")}"}}""")
        compose.waitUntil(5000) { shadowOf(Looper.getMainLooper()).idle(); sent("remove").size == 1 }
    }

    // ----------------------------------------------------------------- moving

    @Test fun a_channel_is_carried_to_its_new_place() {
        start { app.nav.drawer = Drawer.NAV }
        row("boats").performTouchInput {
            down(center)
            advanceEventTime(1000)
            // Over the two below it.
            repeat(20) { moveBy(Offset(0f, height * 2f / 20), 16) }
            advanceEventTime(100)
            up()
        }
        compose.waitForIdle()
        val action = sent("act").single()["action"] as JsonObject
        assertEquals("channel_update", action.text("k"))
        assertEquals(Water.BOATS, action.text("id"))
        // One past `harbour-masters`, which stands at 3.
        assertEquals("4", action.text("position"))
        assertTrue(app.nav.sheets.isEmpty())
        assertEquals(Drawer.NAV, drawer)
    }

    @Test @Config(qualifiers = "w411dp-h400dp-xhdpi")
    fun carried_to_the_end_of_a_short_window_the_list_goes_along() {
        start { app.nav.drawer = Drawer.NAV }
        row("general").performTouchInput {
            down(center)
            advanceEventTime(1000)
            repeat(20) { moveBy(Offset(0f, height * 6f / 20), 16) }
        }
        compose.mainClock.advanceTimeBy(1500)
        compose.waitForIdle()
        compose.onRoot().performTouchInput { up() }
        compose.waitForIdle()
        // `old-ropes`, the last of its kind, stands at 4 and was not in sight.
        assertEquals("5", (sent("act").single()["action"] as JsonObject).text("position"))
    }

    @Test fun let_go_where_it_was_it_opens_its_menu_and_a_tap_does_not() {
        start { app.nav.drawer = Drawer.NAV }
        row("boats").performTouchInput { down(center); advanceEventTime(1000); up() }
        compose.waitForIdle()
        assertEquals(listOf(Place.ChannelMenu(Water.URL, Water.BOATS)), app.nav.sheets)
        assertEquals("letting go is no tap", Water.GENERAL, app.channelOf(app.core.server(Water.URL)!!))
        assertTrue(sent("act").isEmpty())
    }

    @Test fun who_may_not_move_channels_gets_the_menu_and_carries_nothing() {
        start("regular") { app.nav.drawer = Drawer.NAV }
        row("boats").performTouchInput { down(center); advanceEventTime(1000); moveBy(Offset(0f, height * 2f)); up() }
        compose.waitForIdle()
        assertEquals(1, app.nav.sheets.size)
        assertTrue(sent("act").isEmpty())
    }

    @Test fun a_screen_reader_moves_a_channel_too() {
        start { app.nav.drawer = Drawer.NAV }
        val actions = row("boats").fetchSemanticsNode().config[SemanticsActions.CustomActions]
        compose.runOnUiThread { actions.first { it.label == "Move up" }.action() }
        compose.waitForIdle()
        assertEquals("0", (sent("act").single()["action"] as JsonObject).text("position"))
        row("boats").performSemanticsAction(SemanticsActions.OnLongClick)
        compose.waitForIdle()
        assertEquals(1, app.nav.sheets.size)
    }

    @Test fun the_place_asked_for_is_the_one_the_web_client_asks_for() {
        // Places of the other kind lie in between.
        val same = listOf("a" to 0L, "b" to 2L, "c" to 5L).map { (id, at) -> Channel(id, id, ChannelKind.TEXT, at) }
        assertEquals(0L, placeFor(same, listOf("c", "a", "b"), "c"))
        assertEquals(2L, placeFor(same, listOf("a", "c", "b"), "c"))
        assertEquals(6L, placeFor(same, listOf("b", "c", "a"), "a"))
        assertNull(placeFor(same, listOf("a", "b", "c"), "b"))
        assertNull(placeFor(same, listOf("a", "b", "c"), "gone"))
    }

    // ------------------------------------------------------------- connection

    private fun north(status: String, more: String = "") {
        door.tell(Harbour.status(Harbour.NORTH, status, more = more))
        until { app.core.server(Harbour.NORTH)?.status?.name?.lowercase() == status }
        app.show(Harbour.NORTH)
    }

    @Test fun an_invite_is_taken_as_a_link_or_a_code() {
        start { north("needs_invite", ""","why":"core.conn.inviteOnly"""") }
        compose.onNode(SemanticsMatcher.keyIsDefined(SemanticsActions.SetText)).performTextInput("https://north.example/#invite=abc123")
        compose.onNodeWithText("Join").performClick()
        compose.waitForIdle()
        val add = sent("add").single()
        assertEquals(Harbour.NORTH to "abc123", add.text("address") to add.text("invite"))
        assertEquals("abc123", codeOf(" abc123 "))
        assertEquals("abc", codeOf("x#invite=abc&more"))
    }

    @Test fun another_key_is_trusted_only_by_hand() {
        start { north("failed", ""","why":"core.conn.identityChanged","changed":true""") }
        assertTrue(sent("retry").isEmpty())
        compose.onNodeWithText("Trust the new identity").performClick()
        assertEquals("true", sent("retry").single().text("trust"))
    }

    @Test fun what_was_read_stays_while_the_server_is_away() {
        start {
            door.tell(Harbour.status(Water.URL, "offline", tries = 2))
            until { app.core.server(Water.URL)?.status == Status.OFFLINE }
        }
        compose.mainClock.advanceTimeBy(2000)
        compose.onNodeWithText("Then let us not disturb it.").assertIsDisplayed()
        compose.onNodeWithText("Try now").performClick()
        assertEquals(Water.URL, sent("retry").single().text("server"))
    }

    @Test fun a_server_that_says_things_twice_or_wrong_takes_nothing_down() {
        start { app.nav.drawer = Drawer.NAV }
        val twice = """{"id":"${Water.GENERAL}","name":"general","kind":"text","mentions":-5,"position":-1}"""
        door.tell("""{"area":"server","t":"state","server":"${Water.URL}","channels":[$twice,$twice,{"id":"x","name":"${"W".repeat(5000)}","kind":"voice","mentions":2147483647},{"id":"y","name":"","kind":"voice","mentions":2147483647}],
            "dm_mentions":{"a":2147483647,"b":2147483647},
            "voice":[{"user":"nobody","channel":"x","screen":true,"title":"\u202e${"T".repeat(3000)}"},{"user":"nobody","channel":"y"}]}""")
        until { app.core.server(Water.URL)!!.channels.size == 4 }
        compose.waitForIdle()
        row("general").assertIsDisplayed()
    }
}
