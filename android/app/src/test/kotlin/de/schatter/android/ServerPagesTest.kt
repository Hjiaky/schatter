package de.schatter.android

import androidx.compose.ui.test.SemanticsNodeInteraction
import androidx.compose.ui.test.assertIsNotEnabled
import androidx.compose.ui.test.hasContentDescription
import androidx.compose.ui.test.hasScrollToNodeAction
import androidx.compose.ui.test.hasText
import androidx.compose.ui.test.junit4.v2.createComposeRule
import androidx.compose.ui.test.onLast
import androidx.compose.ui.test.onNodeWithText
import androidx.compose.ui.test.performClick
import androidx.compose.ui.test.performScrollTo
import androidx.compose.ui.test.performScrollToNode
import androidx.compose.ui.test.performTextReplacement
import androidx.test.core.app.ApplicationProvider
import de.schatter.android.core.WireJson
import de.schatter.android.core.text
import de.schatter.android.ui.Place
import de.schatter.android.ui.Root
import kotlinx.serialization.json.JsonObject
import kotlinx.serialization.json.jsonObject
import org.junit.Assert.assertEquals
import org.junit.Assert.assertTrue
import org.junit.Rule
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.RobolectricTestRunner
import org.robolectric.annotation.Config
import org.robolectric.annotation.GraphicsMode

/** A server for its settings: more it can do, two groups, someone of one's choice in front of the phone. */
object Pages {
    const val SAILORS = "00000000000000000000000000000011"
    const val COOKS = "00000000000000000000000000000012"

    fun state(role: String = "owner", guests: Boolean = true, less: List<String> = emptyList()): String {
        val features = listOf("mod", "guests", "table_switch", "table", "cases_switch", "sound").filter { it !in less }.joinToString("") { "\"$it\"," }
        return Water.state(me = Water.member(Water.gus, "Gus", role, more = ""","groups":["$SAILORS"]"""))
            .replace("\"features\":[", "\"guests\":$guests,\"features\":[$features")
            .replace("\"groups\":[],", """"groups":[{"id":"$SAILORS","name":"Sailors","color":"#4a7fb5"},{"id":"$COOKS","name":"Cooks","color":"#c9773a"}],""")
    }

    fun frame(json: String) = """{"area":"server","t":"frame","server":"${Water.URL}","frame":$json}"""
    fun acl(channel: String, lists: String = "{}") = frame("""{"t":"acl","channel":"$channel","lists":$lists}""")
    fun invites(now: Long) = frame(
        """{"t":"invites","invites":[
        {"code":"nZ4kR8vQ2mXw7LtB","created_by":"${Water.olivia}","created_at":${now - 90_000_000},"uses":3,"expires_at":${now + 500_000_000}},
        {"code":"pQ7sT1uV5yHc9DfG","created_by":"${Water.mei}","created_at":${now - 4_000_000},"max_uses":10,"uses":1},
        {"code":"bR2nM6jK3xEa8WzY","created_by":"${Water.jonas}","created_at":${now - 90_000_000},"uses":0,"expires_at":${now - 1000}}]}""",
    )
}

/** What the pages of a server's settings send, and how they take the answer. */
@RunWith(RobolectricTestRunner::class)
@GraphicsMode(GraphicsMode.Mode.NATIVE)
@Config(sdk = [36], qualifiers = "w411dp-h891dp-xhdpi", application = android.app.Application::class)
class ServerPagesTest {
    @get:Rule(order = Apps.FIRST) val apps = Apps()
    @get:Rule val compose = createComposeRule()
    private val door = ScriptDoor()
    private lateinit var app: AppState

    private fun open(place: Place, state: String = Pages.state()) {
        app = Water.app(ApplicationProvider.getApplicationContext(), door)
        app.store.set { it.copy(language = "en") }
        // No one's name in the chat below the page.
        door.tell(Water.log(messages = emptyList()))
        door.tell(state)
        until { app.core.server(Water.URL)?.groups?.size == 2 }
        app.nav.to(place)
        compose.setContent { Root(app) }
    }

    private fun until(what: () -> Boolean) = compose.waitUntil(8000) { what() }

    private fun sent(): List<JsonObject> = synchronized(door.sent) { door.sent.toList() }.map { WireJson.parseToJsonElement(it).jsonObject }

    /** The next action that is sent, answered: done, or refused with [no]. */
    private fun acted(k: String, no: String? = null): JsonObject {
        fun find() = sent().lastOrNull { it.text("t") == "act" && it["action"]!!.jsonObject.text("k") == k && it.text("id") !in answered }
        until { find() != null }
        val cmd = find()!!
        val id = cmd.text("id")!!
        answered += id
        door.tell(Pages.frame(if (no == null) """{"t":"acted","id":"$id"}""" else """{"t":"error","code":"bad","message":"$no","ref":"$id"}"""))
        return cmd["action"]!!.jsonObject
    }

    private val answered = mutableSetOf<String>()

    /** Answers a question for the lists of a channel. */
    private fun lists(channel: String, lists: String = "{}", times: Int = 1) {
        until { sent().count { it.text("t") == "ask" && it["request"]!!.jsonObject.run { text("t") == "acl_get" && text("channel") == channel } } >= times }
        door.tell(Pages.acl(channel, lists))
    }

    private fun there(text: String) = compose.onAllNodes(hasText(text)).fetchSemanticsNodes().isNotEmpty()
    private fun find(text: String): SemanticsNodeInteraction { until { there(text) }; return compose.onNodeWithText(text) }
    private fun press(text: String) { find(text).performScrollTo().performClick() }
    private fun field(label: String) = compose.onNode(hasContentDescription(label))

    @Test
    fun aChannelIsMade() {
        open(Place.ChannelSettings(Water.URL, null))
        lists("")
        find("Create").assertIsNotEnabled()
        field("Name").performTextReplacement("a\u200bb")
        find("Create").assertIsNotEnabled()
        field("Name").performTextReplacement("  night   watch ")
        press("Voice")
        press("Moderators and up")
        find("Create").performClick()
        assertEquals("""{"k":"channel_create","name":"night watch","kind":"voice","view":["r:mod"]}""", acted("channel_create", "At most 500.").toString())
        find("At most 500.")
        assertEquals(1, app.nav.pages.size)
        find("Create").performClick()
        acted("channel_create")
        until { app.nav.pages.isEmpty() }
    }

    @Test
    fun whoMayIsPicked() {
        open(Place.ChannelSettings(Water.URL, Water.GENERAL))
        lists("")
        lists(Water.GENERAL, """{"send":["u:${"9".repeat(64)}"]}""")
        field("Topic").performTextReplacement("Half written")
        press("Write messages")
        // Someone who is gone is still on the list, and can be taken off it.
        find("99999999").performClick()
        find("Only these").assertIsNotEnabled()
        field("Search people, groups and roles").performTextReplacement("sail")
        until { !there("Mei") }
        find("Sailors").performClick()
        field("Search people, groups and roles").performTextReplacement("")
        compose.onAllNodes(hasScrollToNodeAction()).onLast().performScrollToNode(hasText("Mei"))
        find("Mei").performClick()
        find("Only these").performClick()
        assertEquals(
            """{"k":"acl_set","channel":"${Water.GENERAL}","perm":"send","subjects":["g:${Pages.SAILORS}","u:${Water.mei}"]}""",
            acted("acl_set").toString(),
        )
        lists(Water.GENERAL, """{"send":["g:${Pages.SAILORS}","u:${Water.mei}"]}""", times = 2)
        find("Sailors, Mei").performScrollTo().performClick()
        find("Use the default").performClick()
        assertEquals("null", acted("acl_set")["subjects"].toString())
        // What was typed before is not lost over it.
        find("Half written")
        lists(Water.GENERAL, times = 3)
        press("Everyone, guests included")
        assertEquals("""["r:member"]""", acted("acl_set")["subjects"].toString())
    }

    @Test
    fun aChannelIsRenamedAndDeleted() {
        open(Place.ChannelSettings(Water.URL, Water.BOATS))
        lists("")
        lists(Water.BOATS)
        field("Topic").performTextReplacement("Moored")
        press("Save")
        assertEquals("""{"k":"channel_update","id":"${Water.BOATS}","topic":"Moored"}""", acted("channel_update").toString())
        press("Delete boats")
        find("Delete").performClick()
        acted("channel_delete")
        assertEquals(1, app.nav.pages.size)
        // Gone from the list: the page goes too, and only that.
        door.tell(Pages.state().replace(Regex("""\{"id":"${Water.BOATS}"[^}]*},"""), ""))
        until { app.nav.pages.isEmpty() }
    }

    @Test
    fun whoIsNoAdminAnymoreIsShownOut() {
        open(Place.ChannelSettings(Water.URL, ""))
        lists("")
        find("Access defaults for all channels")
        door.tell(Pages.state("regular"))
        until { app.nav.pages.isEmpty() }
    }

    @Test
    fun anAdminIsShownOnlyWhatIsTheirs() {
        open(Place.ServerSettings(Water.URL), Pages.state("admin"))
        press("Tables for games")
        assertEquals("""{"k":"tables","on":false}""", acted("tables").toString())
        for (text in listOf("Choose a picture", "Guest mode", "Cases", "Name")) assertTrue(text, !there(text))
    }

    @Test
    fun guestModeIsAskedAboutBothWays() {
        open(Place.ServerSettings(Water.URL), Pages.state(guests = false))
        press("Guest mode")
        press("Create a lobby")
        find("Switch on").performClick()
        assertEquals("""{"k":"guests","on":true}""", acted("guests").toString())
        door.tell(Pages.state(guests = true))
        until { app.core.server(Water.URL)?.info?.guests == true }
        press("Guest mode")
        find("Switch off").performClick()
        assertEquals("""{"k":"guests","on":false}""", acted("guests").toString())
    }

    @Test
    fun anInviteIsMadeAndTakenBack() {
        open(Place.Invites(Water.URL))
        until { sent().any { it["request"]?.jsonObject?.text("t") == "invite_list" } }
        door.tell(Pages.invites(System.currentTimeMillis()))
        find("nZ4kR8vQ2mXw7LtB")
        find("In a day").performClick()
        find("Once").performClick()
        find("Create link").performClick()
        until { sent().any { it["action"]?.jsonObject?.text("k") == "invite_create" } }
        door.tell(Pages.frame("""{"t":"invite","code":"fresh-1"}"""))
        assertEquals("""{"k":"invite_create","max_uses":1,"expires_in":86400}""", acted("invite_create").toString())
        find("${Water.URL}/#invite=fresh-1")
        // Other options: that link was for the ones before.
        find("Ten times").performClick()
        until { !there("${Water.URL}/#invite=fresh-1") }
        compose.onAllNodes(hasScrollToNodeAction()).onLast().performScrollToNode(hasText("nZ4kR8vQ2mXw7LtB"))
        compose.onAllNodes(hasText("Revoke"))[0].performClick()
        assertEquals("nZ4kR8vQ2mXw7LtB", acted("invite_revoke").text("code"))
        until { !there("nZ4kR8vQ2mXw7LtB") }
    }

    @Test
    fun aGroupIsMadeAndFilled() {
        open(Place.Groups(Water.URL))
        find("New group").performClick()
        field("Name").performTextReplacement("Pilots")
        field("Blue").performScrollTo().performClick()
        find("Create").performClick()
        assertEquals("""{"k":"group_create","name":"Pilots","color":"#4a7fb5"}""", acted("group_create").toString())
        find("Cooks").performClick()
        compose.onAllNodes(hasScrollToNodeAction()).onLast().performScrollToNode(hasText("Jonas"))
        find("Jonas").performClick()
        assertEquals("""{"k":"group_member","group":"${Pages.COOKS}","user":"${Water.jonas}","on":true}""", acted("group_member", "No.").toString())
        // The answer is taken a moment after it was told.
        until { runCatching { compose.onAllNodes(hasScrollToNodeAction()).onLast().performScrollToNode(hasText("No.")) }.isSuccess }
    }
}
