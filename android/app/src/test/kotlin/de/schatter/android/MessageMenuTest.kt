package de.schatter.android

import androidx.activity.ComponentActivity
import androidx.compose.ui.test.junit4.v2.createAndroidComposeRule
import androidx.compose.ui.test.onNodeWithContentDescription
import androidx.compose.ui.test.onNodeWithText
import androidx.compose.ui.test.performClick
import de.schatter.android.core.FileRef
import de.schatter.android.core.Message
import de.schatter.android.core.Role
import de.schatter.android.core.Server
import de.schatter.android.core.WireJson
import de.schatter.android.core.text
import de.schatter.android.ui.Place
import de.schatter.android.ui.Root
import de.schatter.android.ui.chat.MessageRights
import de.schatter.android.ui.chat.copied
import de.schatter.android.ui.chat.given
import de.schatter.android.ui.chat.with
import kotlinx.serialization.json.jsonArray
import kotlinx.serialization.json.jsonObject
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Rule
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.RobolectricTestRunner
import org.robolectric.annotation.Config
import org.robolectric.annotation.GraphicsMode

/** The menu of a message offers what one may do, and does it. */
@RunWith(RobolectricTestRunner::class)
@GraphicsMode(GraphicsMode.Mode.NATIVE)
@Config(sdk = [36], qualifiers = "w411dp-h891dp-xhdpi", application = android.app.Application::class)
class MessageMenuTest {
    @get:Rule(order = Apps.FIRST) val apps = Apps()
    @get:Rule val compose = createAndroidComposeRule<ComponentActivity>()
    private val door = ScriptDoor()

    private fun server(app: AppState): Server = app.core.server(Water.URL)!!
    private fun message(app: AppState, seq: Long): Message = server(app).logs.getValue(Water.GENERAL).messages.first { it.seq == seq }
    private fun sent() = door.sent.toList().map { WireJson.parseToJsonElement(it).jsonObject }

    @Test
    fun oneIsOfferedWhatOneMayDo() {
        val app = EphemeralWater.app(door)
        val on = server(app)
        val (own, theirs) = message(app, 7) to message(app, 5)
        fun as_(role: Role, change: (Server) -> Server = { it }) = change(on.copy(me = on.me!!.copy(role = role)))
        fun Server.only(vararg can: String) = copy(channels = channels.map { it.copy(can = can.toList()) })

        assertTrue(MessageRights(on, own).edit)
        assertFalse(MessageRights(on, theirs).edit)
        // Mei is a moderator: an admin outranks them, another moderator does not.
        assertTrue(MessageRights(as_(Role.ADMIN), theirs).delete)
        assertFalse(MessageRights(as_(Role.MOD), theirs).delete)
        // With access lists it takes the right to manage messages too.
        assertFalse(MessageRights(as_(Role.ADMIN).only("send", "react"), theirs).delete)
        assertTrue(MessageRights(as_(Role.REGULAR).only("send", "manage_messages"), message(app, 3)).delete)
        assertFalse(MessageRights(as_(Role.REGULAR), theirs).delete)
        assertTrue(MessageRights(as_(Role.MEMBER).only("react"), own).delete)

        val filed = theirs.copy(files = listOf(FileRef("1", "a".repeat(64), "a.jpg")))
        assertTrue(MessageRights(on.only("send", "manage_messages"), filed).files)
        assertFalse("a list they would find empty", MessageRights(on.only("send"), filed).files)
        assertFalse(MessageRights(on.only("send", "manage_messages"), theirs).files)

        val quiet = on.only("react")
        assertEquals(listOf(true, false, false), MessageRights(quiet, own).let { listOf(it.react, it.reply, it.edit) })
        val out = on.copy(me = on.me!!.copy(mutedUntil = System.currentTimeMillis() + 60_000))
        assertEquals(listOf(false, false, false, true), MessageRights(out, own).let { listOf(it.react, it.reply, it.edit, it.copy) })
        assertFalse(MessageRights(on.copy(blocked = setOf(Water.mei)), theirs).copy)
        assertFalse(MessageRights(on.copy(status = de.schatter.android.core.Status.OFFLINE), own).delete)
    }

    @Test
    fun aTextIsCopiedAsItReads() {
        val app = EphemeralWater.app(door)
        val on = server(app)
        assertEquals("> Who is in?\nMe.\ntide --at dawn\n06:42", copied(message(app, 9).blocks, on))
        assertEquals("On my way, joining from the phone with cake", copied(message(app, 7).blocks, on))
        assertEquals("@Gus are you joining? We are in Lounge.", copied(message(app, 8).blocks, on))
    }

    @Test
    fun aReactionIsGivenAndTakenBack() {
        val app = EphemeralWater.app(door)
        compose.setContent { Root(app) }
        for ((label, on) in listOf("Take back 👍" to "false", "React with 🎉" to "true")) {
            app.nav.up(Place.MessageMenu(Water.URL, message(app, 4)))
            compose.waitForIdle()
            compose.onNodeWithContentDescription(label).performClick()
            compose.waitForIdle()
            assertTrue(app.nav.sheets.isEmpty())
            assertEquals(on, sent().last { it.text("t") == "react" }.text("on"))
        }
    }

    /** The error names the message, and nothing on the screen waits for it. */
    @Test
    fun whatAServerSaysAgainstAReactionIsHeard() {
        val app = EphemeralWater.app(door)
        compose.setContent { Root(app) }
        val id = message(app, 4).id
        fun refuse(ref: String?, why: String) =
            door.tell("""{"area":"server","t":"frame","server":"${Water.URL}","frame":{"t":"error","code":"rate_limited","message":"$why","ref":${ref?.let { "\"$it\"" }}}}""")
        refuse(id, "not asked for")
        // Heard by whoever listened to the one before it: that one is done with, and not taken for the answer to what follows.
        refuse(null, "Come back later.")
        compose.waitUntil(20_000) { compose.waitForIdle(); app.nav.remark == "Come back later." }
        compose.runOnIdle { app.core.chat.react(Water.URL, Water.GENERAL, id, "🎉", true) }
        // What was refused before anything was done to it is not ours to say.
        compose.waitForIdle()
        app.nav.remark = null
        refuse(id, "Slow down.")
        compose.waitUntil(20_000) { compose.waitForIdle(); app.nav.remark == "Slow down." }
    }

    @Test
    fun aReplyAndAnEditGoToTheComposer() {
        val app = EphemeralWater.app(door)
        compose.setContent { Root(app) }
        for ((what, seq) in listOf("Reply" to 5L, "Edit message" to 7L)) {
            app.nav.up(Place.MessageMenu(Water.URL, message(app, seq)))
            compose.waitForIdle()
            compose.onNodeWithText(what).performClick()
            compose.waitForIdle()
            val writing = app.compose(Water.URL, Water.GENERAL)
            assertEquals(message(app, seq).id, (if (seq == 5L) writing.replying else writing.editing)?.id)
        }
    }

    @Test
    fun deletingAsksFirst() {
        val app = EphemeralWater.app(door)
        compose.setContent { Root(app) }
        app.nav.up(Place.MessageMenu(Water.URL, message(app, 5)))
        compose.waitForIdle()
        compose.onNodeWithText("Edit message").assertDoesNotExist()
        compose.onNodeWithText("Delete message").performClick()
        compose.waitForIdle()
        assertTrue(sent().none { it.text("t") == "delete" })
        compose.onNodeWithText("Delete").performClick()
        compose.waitForIdle()
        assertEquals(message(app, 5).id, sent().single { it.text("t") == "delete" }.text("id"))
        assertTrue(app.nav.sheets.isEmpty())
    }

    @Test
    fun theMenuClosesWhenItsMessageIsDeleted() {
        val app = EphemeralWater.app(door)
        compose.setContent { Root(app) }
        app.nav.up(Place.MessageMenu(Water.URL, message(app, 5)))
        compose.waitForIdle()
        EphemeralWater.tell(app, door, listOf("""{"area":"server","t":"frame","server":"${Water.URL}","frame":{"t":"deleted","channel":"${Water.GENERAL}","id":"${message(app, 5).id}"}}"""))
        EphemeralWater.until("closed menu") { compose.waitForIdle(); app.nav.sheets.isEmpty() }
    }

    @Test
    fun whoReactedIsHeldToBounds() {
        val items = """[{"user":"a","emoji":"👍"},{"user":"a","emoji":"👍"},{"user":"b","emoji":"👍"},{"user":"b","emoji":"⛵"},
            {"user":"c"},{"emoji":"x"},7,{"user":"c","emoji":"${"x".repeat(65)}"},{"user":"c","emoji":""}]"""
        val given = given(WireJson.parseToJsonElement(items).jsonArray, emptyList())
        assertEquals(mapOf("👍" to listOf("a", "b"), "⛵" to listOf("b")), given)
        val many = (0..50).joinToString(",", "[", "]") { """{"user":"a","emoji":"e$it"}""" }
        assertEquals(20, given(WireJson.parseToJsonElement(many).jsonArray, emptyList()).size)
        assertEquals(emptyMap<String, Any>(), given(null, emptyList()))
        assertEquals(mapOf("👍" to listOf("a", "b")), given.with("b", "⛵", false))
        assertEquals(listOf("a", "b", "c"), given.with("c", "👍", true)["👍"])
        assertEquals(given, given.with("a", "👍", true).with("b", "👍", true))
    }
}
