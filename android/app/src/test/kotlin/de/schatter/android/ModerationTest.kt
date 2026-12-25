package de.schatter.android

import androidx.compose.ui.test.assertIsDisplayed
import androidx.compose.ui.test.assertIsEnabled
import androidx.compose.ui.test.hasText
import androidx.compose.ui.test.junit4.ComposeContentTestRule
import androidx.compose.ui.test.junit4.createComposeRule
import androidx.compose.ui.test.onAllNodesWithText
import androidx.compose.ui.test.onFirst
import androidx.compose.ui.test.onLast
import androidx.compose.ui.test.onNodeWithContentDescription
import androidx.compose.ui.test.onNodeWithText
import androidx.compose.ui.test.performClick
import androidx.compose.ui.test.performScrollTo
import androidx.compose.ui.test.performTextInput
import androidx.test.core.app.ApplicationProvider
import de.schatter.android.core.Role
import de.schatter.android.core.Server
import de.schatter.android.core.WireJson
import de.schatter.android.core.text
import de.schatter.android.ui.Place
import de.schatter.android.ui.Root
import de.schatter.android.ui.Words
import de.schatter.android.ui.server.Measure
import de.schatter.android.ui.server.canBan
import de.schatter.android.ui.server.canModerate
import de.schatter.android.ui.server.canSetRole
import de.schatter.android.ui.server.describe
import de.schatter.android.ui.server.fieldsOf
import de.schatter.android.ui.server.olderFrom
import de.schatter.android.ui.server.plain
import de.schatter.android.ui.server.readAct
import de.schatter.android.ui.server.reasonOf
import de.schatter.android.ui.server.roleSteps
import kotlinx.serialization.json.JsonObject
import kotlinx.serialization.json.JsonPrimitive
import kotlinx.serialization.json.jsonObject
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Before
import org.junit.Rule
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.RobolectricTestRunner
import org.robolectric.annotation.Config
import org.robolectric.annotation.GraphicsMode
import java.io.File
import java.util.TimeZone
import kotlin.concurrent.thread

/** A server with moderation in it, that answers what a page of it asks. */
internal object Harbour {
    const val ROPES = "0000000000000000000000000000000a"
    val nico = "1".repeat(64)
    val ada = "2".repeat(64)
    val spam = "3".repeat(64)
    val old = "4".repeat(64)
    /** Far enough off that no test sees its end. */
    val later = System.currentTimeMillis() + 3 * 86_400_000L

    fun me(role: String) = Water.member(Water.gus, "Gus", role)

    /** Still Water with the features of moderation, two guests, someone in a time-out and a group. */
    fun state(role: String = "admin", guests: Boolean = true): String = Water.state(me = me(role))
        .replace(Water.FEATURES, """["act","mod","regular","guests","bot","cases","acl","files"]""")
        .replace(""""limits":{""", """"guests":$guests,"limits":{"reason":200,""")
        .replace(""""groups":[]""", """"groups":[{"id":"$ROPES","name":"Ropes","color":"#5b8c5a"}]""")
        .replace(
            Water.member(Water.jonas, "Jonas", online = false),
            Water.member(Water.jonas, "Jonas", online = false, more = ""","muted_until":$later""") + "," +
                Water.member(nico, "Nico", "member") + "," + Water.member(ada, "Ada", "member", online = false),
        )
        .replace(""""former":{}""", """"former":{"$old":"Old Tom"}""")

    fun frame(frame: String) = """{"area":"server","t":"frame","server":"${Water.URL}","frame":$frame}"""

    fun entry(seq: Long, actor: String, act: String, verified: String = "true", at: Long = Water.AT + seq * 60_000) =
        """{"seq":$seq,"id":"e$seq","actor":"$actor","ts":$at,"at":$at,"act":${JsonPrimitive(act)},"sig":null,"verified":$verified}"""

    val bans = """{"t":"bans","bans":[
        {"user":"$spam","name":"Cheap Sails","by":"${Water.mei}","at":${Water.AT},"until":null,"reason":"Advertising in every channel"},
        {"user":"$old","name":"Old Tom","by":"${Water.olivia}","at":${Water.AT},"until":$later,"reason":null}]}"""

    val audit = """{"t":"audit","more":true,"next":3,"entries":[
        ${entry(9, Water.mei, """{"k":"ban","user":"$spam","reason":"Advertising in every channel","purge":3153600000}""")},
        ${entry(8, Water.olivia, """{"k":"role","user":"${Water.mei}","role":"mod"}""")},
        ${entry(7, Water.mei, """{"k":"timeout","user":"${Water.jonas}","until":$later,"reason":"Let it rest until Friday"}""", "false")},
        ${entry(6, Water.gus, """{"k":"acl_set","channel":"${Water.BOATS}","perm":"send","subjects":["r:mod","g:$ROPES","u:${Water.jonas}"]}""")},
        ${entry(5, Water.olivia, """{"k":"channel_update","id":"${Water.BOATS}","topic":"What floats"}""", "null")},
        ${entry(4, Water.olivia, """{"k":"lighthouse","on":true}""")}]}"""

    /** Answers in the door's name, as [answer] says: requests by their `t`, actions as `act`. */
    fun answer(door: ScriptDoor, answer: (String, JsonObject) -> String?) = thread(isDaemon = true) {
        var at = 0
        while (true) {
            while (at < door.sent.size) {
                val cmd = WireJson.parseToJsonElement(door.sent[at++]).jsonObject
                val said = when (cmd.text("t")) {
                    "ask" -> cmd.getValue("request").jsonObject.let { answer(it.text("t")!!, it) }
                    "act" -> answer("act", cmd.getValue("action").jsonObject) ?: """{"t":"acted","id":"${cmd.text("id")}"}"""
                    else -> null
                }
                if (said != null) door.tell(frame(said.replace("\$ref", cmd.text("id") ?: "")))
            }
            Thread.sleep(2)
        }
    }

    fun usual(t: String, @Suppress("UNUSED_PARAMETER") request: JsonObject): String? = when (t) {
        "bans_get" -> bans
        "audit_get" -> audit
        "member_info" -> """{"t":"member_info","info":{"user":"${request.text("user")}","name":"Someone","status":"member","joined_at":${Water.AT - 30 * 86_400_000L},"invite":"i1","invited_by":"${Water.olivia}"}}"""
        else -> null
    }

    fun app(door: ScriptDoor, role: String = "admin", guests: Boolean = true, answer: (String, JsonObject) -> String? = ::usual): AppState {
        val app = Water.app(ApplicationProvider.getApplicationContext(), door)
        door.tell(state(role, guests))
        val until = System.currentTimeMillis() + 5000
        while (app.core.server(Water.URL)?.members?.containsKey(nico) != true) {
            check(System.currentTimeMillis() < until) { "the members did not come" }
            Thread.sleep(5)
        }
        answer(door, answer)
        return app
    }

    fun server(role: String = "admin", guests: Boolean = true): Server = app(ScriptDoor(), role, guests).core.server(Water.URL)!!
}

/** What was sent as signed actions. */
internal fun ScriptDoor.acts(): List<JsonObject> = sent.toList().map { WireJson.parseToJsonElement(it).jsonObject }.filter { it.text("t") == "act" }.map { it.getValue("action").jsonObject }

internal fun ScriptDoor.asked(t: String): List<JsonObject> = sent.toList().map { WireJson.parseToJsonElement(it).jsonObject }.filter { it.text("t") == "ask" }.map { it.getValue("request").jsonObject }.filter { it.text("t") == t }

@RunWith(RobolectricTestRunner::class)
@GraphicsMode(GraphicsMode.Mode.NATIVE)
@Config(sdk = [36], qualifiers = "w411dp-h891dp-xhdpi", application = android.app.Application::class)
class ModerationTest {
    @get:Rule(order = Apps.FIRST) val apps = Apps()
    @get:Rule val compose = createComposeRule()
    private val door = ScriptDoor()

    @Before
    fun time() = TimeZone.setDefault(TimeZone.getTimeZone("UTC"))

    private fun ComposeContentTestRule.until(what: String) = waitUntil(8000) { onAllNodesWithText(what, substring = true).fetchSemanticsNodes().isNotEmpty() }
    /** What comes back from the core goes on on the main thread, which runs only when it is waited for. */
    private fun until(holds: () -> Boolean) = compose.waitUntil(8000) { compose.waitForIdle(); holds() }
    private fun press(what: String) = compose.onAllNodesWithText(what).onLast().performClick()

    private fun open(user: String? = null, app: AppState = Harbour.app(door), language: String = "en"): AppState {
        app.store.set { it.copy(language = language, theme = "moss-dark", lessMotion = true) }
        app.nav.to(Place.Moderation(Water.URL, user))
        compose.setContent { Root(app) }
        compose.waitForIdle()
        return app
    }

    // ------------------------------------------------------------------ the log

    /** Every action of the protocol and every mix of its fields that reads differently, with what is to be read. */
    private val examples: List<Pair<String, String>> = listOf(
        """{"k":"leave"}""" to "left the server",
        """{"k":"role","user":"${Water.mei}","role":"owner"}""" to "handed the server over to Mei",
        """{"k":"role","user":"${Water.mei}","role":"admin"}""" to "made Mei an admin",
        """{"k":"role","user":"${Water.mei}","role":"mod"}""" to "made Mei a moderator",
        """{"k":"role","user":"${Water.mei}","role":"regular"}""" to "made Mei a member",
        """{"k":"role","user":"${Water.mei}","role":"member"}""" to "made Mei a guest",
        """{"k":"role","user":"${Water.mei}","role":"harbourmaster"}""" to "changed the role of Mei",
        """{"k":"bot","user":"${Water.tide}","on":true}""" to "marked Tide as a bot",
        """{"k":"bot","user":"${Water.tide}","on":false}""" to "said Tide is not a bot",
        """{"k":"timeout","user":"${Water.jonas}","until":${Water.AT}}""" to "timed out Jonas until Dec 25, 2025, 6:40:00 PM",
        """{"k":"timeout","user":"${Water.jonas}","until":${Water.AT},"reason":"too loud"}""" to "timed out Jonas until Dec 25, 2025, 6:40:00 PM — too loud",
        """{"k":"timeout","user":"${Water.jonas}","until":null}""" to "ended the timeout of Jonas",
        """{"k":"kick","user":"${Harbour.old}"}""" to "kicked Old Tom from the server",
        """{"k":"kick","user":"${Harbour.old}","reason":"r"}""" to "kicked Old Tom from the server — r",
        """{"k":"ban","user":"${Harbour.spam}"}""" to "banned 33333333",
        """{"k":"ban","user":"${Harbour.old}","reason":"r"}""" to "banned Old Tom — r",
        """{"k":"ban","user":"${Harbour.old}","purge":3600}""" to "banned Old Tom and deleted their recent messages",
        """{"k":"ban","user":"${Harbour.old}","purge":3600,"reason":"r","block_addr":true}""" to "banned Old Tom and deleted their recent messages — r",
        """{"k":"unban","user":"${Harbour.old}"}""" to "lifted the ban on Old Tom",
        """{"k":"voice_mute","user":"${Water.mei}","on":true}""" to "muted Mei in voice",
        """{"k":"voice_mute","user":"${Water.mei}","on":false}""" to "let Mei speak again",
        """{"k":"voice_kick","user":"${Water.mei}"}""" to "disconnected Mei from voice",
        """{"k":"invite_create","max_uses":1}""" to "created an invite",
        """{"k":"invite_revoke","code":"abc"}""" to "revoked an invite",
        """{"k":"channel_create","name":"nets","kind":"text"}""" to "created the text channel nets",
        """{"k":"channel_create","name":"nets","kind":"voice"}""" to "created the voice channel nets",
        """{"k":"channel_create","name":"nets","kind":"stage"}""" to "created the channel nets",
        """{"k":"channel_delete","id":"${Water.BOATS}"}""" to "deleted a channel",
        """{"k":"channel_update","id":"${Water.BOATS}","name":"ships"}""" to "renamed a channel to ships",
        """{"k":"channel_update","id":"${Water.BOATS}","name":"ships","topic":""}""" to "renamed a channel to ships and changed its topic",
        """{"k":"channel_update","id":"${Water.BOATS}","topic":"t"}""" to "changed the topic of the channel boats",
        """{"k":"channel_update","id":"${"9".repeat(32)}","topic":"t"}""" to "changed the topic of a channel that no longer exists",
        """{"k":"channel_update","id":"${Water.BOATS}","position":3}""" to "moved the channel boats in the list",
        """{"k":"channel_update","id":"x","position":3}""" to "moved a channel that no longer exists",
        """{"k":"channel_update","id":"${Water.BOATS}","position":3,"topic":"t"}""" to "changed a channel",
        """{"k":"acl_set","channel":"${Water.BOATS}","perm":"send","subjects":["r:mod","g:${Harbour.ROPES}","u:${Water.mei}","g:gone"]}""" to
            "changed access to the channel boats — Write messages: Moderators and up, Ropes, Mei, a deleted group",
        """{"k":"acl_set","channel":"${Water.BOATS}","perm":"view","subjects":null}""" to "changed access to the channel boats — See the channel: the default again",
        """{"k":"acl_set","channel":"x","perm":"view","subjects":["r:member"]}""" to
            "changed access to a channel that no longer exists — See the channel: Everyone, guests included",
        """{"k":"acl_set","channel":"","perm":"manage_messages","subjects":null}""" to
            "changed the access defaults for all channels — Delete others' messages: Moderators and up",
        """{"k":"acl_set","channel":"","perm":"fly","subjects":null}""" to "changed an access list",
        """{"k":"group_create","name":"Crew"}""" to "created the group Crew",
        """{"k":"group_update","id":"${Harbour.ROPES}","name":"Crew"}""" to "renamed a group to Crew",
        """{"k":"group_update","id":"${Harbour.ROPES}","name":"Crew","color":"#ffffff"}""" to "renamed a group to Crew and changed its colour",
        """{"k":"group_update","id":"${Harbour.ROPES}","color":"#ffffff"}""" to "changed the colour of the group Ropes",
        """{"k":"group_update","id":"x","color":"#ffffff"}""" to "changed the colour of a group that no longer exists",
        """{"k":"group_update","id":"x"}""" to "changed a group",
        """{"k":"group_delete","id":"x"}""" to "deleted a group",
        """{"k":"group_member","group":"${Harbour.ROPES}","user":"${Water.mei}","on":true}""" to "added Mei to the group Ropes",
        """{"k":"group_member","group":"x","user":"${Water.mei}","on":true}""" to "added Mei to a group that no longer exists",
        """{"k":"group_member","group":"${Harbour.ROPES}","user":"${Water.mei}","on":false}""" to "removed Mei from the group Ropes",
        """{"k":"group_member","group":"x","user":"${Water.mei}","on":false}""" to "removed Mei from a group that no longer exists",
        """{"k":"server_update","name":"Rough Water"}""" to "renamed the server to Rough Water",
        """{"k":"server_update","invites_by":"member"}""" to "allowed every member to create invites",
        """{"k":"server_update","invites_by":"mod"}""" to "limited creating invites to moderators and up",
        """{"k":"server_update","invites_by":"mod","name":"x"}""" to "changed the server settings",
        """{"k":"tables","on":true}""" to "switched tables for games on",
        """{"k":"tables","on":false}""" to "switched tables for games off",
        """{"k":"guests","on":true}""" to "switched guest mode on",
        """{"k":"guests","on":true,"promote":true,"lobby":"Lobby"}""" to "switched guest mode on and made every guest there was a member",
        """{"k":"guests","on":false}""" to "switched guest mode off",
        """{"k":"cases","on":true}""" to "switched cases on",
        """{"k":"cases","on":false}""" to "switched cases off",
        """{"k":"cases","on":true,"group":"x"}""" to "changed the settings for cases",
        """{"k":"cases","group":"${Harbour.ROPES}"}""" to "let the group Ropes earn cases",
        """{"k":"cases","group":"x"}""" to "let a group earn cases that no longer exists",
        """{"k":"cases","group":""}""" to "let no group earn cases any more",
        """{"k":"case_gift","user":"${Water.mei}","n":3}""" to "gave Mei cases: 3",
        """{"k":"file_move","file":"f","from":"/a/b.txt","folder":"/","name":"c.txt"}""" to "moved file /a/b.txt to /c.txt",
        """{"k":"file_move","file":"f","from":"/b.txt","folder":"/a","name":"c.txt"}""" to "moved file /b.txt to /a/c.txt",
        """{"k":"file_delete","file":"f","name":"c.txt"}""" to "deleted file c.txt",
        """{"k":"message_delete","channel":"c","id":"m","author":"${Water.mei}"}""" to "deleted a message by Mei",
        """{"k":"message_delete","channel":"c","id":"m"}""" to "deleted a message by someone",
        """{"k":"lighthouse","on":true}""" to "did something this version of Schatter does not know",
    )

    @Test
    fun everyActionIsASentenceInBothLanguages() {
        val server = Harbour.server()
        val marks = setOf("signed", "badSignature", "unsigned", "older", "empty").map { "dialogs.audit.$it" }
        for (language in listOf("en", "de")) {
            Words.use(language)
            val table = WireJson.decodeFromString<Map<String, String>>(File("build/generated/assets/fromClient/words/$language.json").readText())
                .filterKeys { it.startsWith("dialogs.audit.") && it !in marks }
            val sentences = table.mapValues { (_, text) -> Regex(text.split(Regex("""\{\w+}""")).joinToString("(.+)") { Regex.escape(it) }) }
            val said = examples.map { (act, english) ->
                // Java puts a narrow space before PM.
                val text = describe(server, readAct(act)).replace('\u202F', ' ')
                if (language == "en") assertEquals(act, english, text)
                assertTrue("$act: $text", '{' !in text && sentences.values.any { it.matches(text) })
                text
            }
            // The words an access list is put back to stand inside another sentence.
            val unused = sentences.filter { (key, sentence) -> key != "dialogs.audit.aclBackToDefault" && said.none(sentence::matches) }
            assertEquals(language, emptySet<String>(), unused.keys)
        }
        Words.use("en")
    }

    /** An action added to the protocol gets a sentence here, or this fails. */
    @Test
    fun noActionOfTheProtocolIsUnknown() {
        val source = File("../../core/src/wire.rs").readText().substringAfter("pub enum Action {").substringBefore("\n}\n")
        val actions = Regex("""^ {4}([A-Z]\w+)[ ,{]""", RegexOption.MULTILINE).findAll(source).map { m ->
            m.groupValues[1].replace(Regex("(?<=.)([A-Z])"), "_$1").lowercase()
        }.toSet()
        assertTrue("$actions", actions.size > 25 && "voice_mute" in actions)
        val known = examples.filter { "does not know" !in it.second }.mapNotNull { readAct(it.first)?.text("k") }.toSet()
        assertEquals(emptySet<String>(), actions - known)
    }

    @Test
    fun whatNobodyCanReadIsSaidToBeThat() {
        val server = Harbour.server()
        Words.use("en")
        val unknown = "did something this version of Schatter does not know"
        for (act in listOf(
            "", "nonsense", "[]", "null", "7", "{}", """{"k":7}""", """{"k":"kick"}""", """{"k":"kick","user":7}""", """{"k":"ban","user":{"a":1}}""",
            """{"k":"timeout","user":"${Water.mei}","until":"soon"}""", """{"k":"channel_create","kind":"text"}""", """{"k":"file_move","from":1}""",
            """{"k":"group_member","on":true}""", "[".repeat(4000), """{"k":"leave","x":"${"y".repeat(5000)}"}""",
        )) assertEquals(act.take(60), unknown, describe(server, readAct(act)))
        // Read as far as it can be, whatever stands in the rest.
        assertEquals("changed an access list", describe(server, readAct("""{"k":"acl_set","perm":["send"],"subjects":7}""")))
        assertEquals("timed out Mei until –", describe(server, readAct("""{"k":"timeout","user":"${Water.mei}","until":${Long.MAX_VALUE}}""")))
    }

    @Test
    fun aStrangersWordsStayWithinTheirSentence() {
        assertEquals("a b c", plain("a\nb\u202E\tc\u2069", 10))
        assertEquals("abc…", plain("abcdef", 3))
        // Whole characters, never half of one.
        assertEquals("😀😀…", plain("😀😀😀", 2))
        // What reads from the right is kept to itself.
        assertEquals("\u2068שלום\u2069", plain("שלום", 10))
        assertTrue(plain("x".repeat(1_000_000), 300).length == 301)
        assertEquals("one line", reasonOf("one\nline\u202E", 200))
        assertEquals("😀😀", reasonOf("😀😀😀", 2))
    }

    @Test
    fun olderEntriesAreOnlyEverFurtherBack() {
        assertEquals(40L, olderFrom(40, 50, null))
        assertEquals(50L, olderFrom(null, 50, null))
        // The same place again, or one before it: then only what is really older.
        assertEquals(30L, olderFrom(40, 30, 40))
        assertNull(olderFrom(40, 40, 40))
        assertNull(olderFrom(90, 50, 40))
        assertNull(olderFrom(0, -3, null))
        assertNull(olderFrom(null, null, 5))
    }

    @Test
    fun aServerThatPagesForeverIsAskedOnlyWhenPressed() {
        var pages = 0
        // Says each time that there is more, at the same place, with an entry given twice.
        val app = Harbour.app(door) { t, _ ->
            if (t != "audit_get") null
            else {
                pages++
                val e = Harbour.entry(20, Water.mei, """{"k":"leave"}""")
                """{"t":"audit","more":true,"next":20,"entries":[$e,$e]}"""
            }
        }
        open(app = app)
        press("Audit log")
        compose.until("Older entries")
        compose.mainClock.advanceTimeBy(5000)
        assertEquals(1, pages)
        compose.onNodeWithText("Older entries").performClick()
        // Asked once more, for what is before; then there is nowhere further back to ask.
        until { compose.onAllNodesWithText("Older entries").fetchSemanticsNodes().isEmpty() }
        compose.mainClock.advanceTimeBy(5000)
        assertEquals(2, pages)
        assertEquals(listOf(null, "20"), door.asked("audit_get").map { it.text("before") })
        compose.onNodeWithText("left the server", substring = true).assertExists()
    }

    /** With letters so large that a page does not fit the screen. */
    @Test
    fun theLogOpensAtItsNewestEntry() {
        org.robolectric.RuntimeEnvironment.setFontScale(1.6f)
        open()
        press("Audit log")
        compose.until("Mei banned")
        compose.onNodeWithText("Mei banned", substring = true).assertIsDisplayed()
        assertTrue(compose.onNodeWithText("Mei banned", substring = true).fetchSemanticsNode().positionInRoot.y > compose.onNodeWithText("Audit log").fetchSemanticsNode().boundsInRoot.bottom)
    }

    @Test
    fun theLogSaysWhoseSignatureHolds() {
        open()
        press("Audit log")
        compose.until("Older entries")
        compose.onNode(hasText("Mei timed out Jonas", substring = true) and hasText("signature does not match", substring = true)).assertExists()
        compose.onNode(hasText("Olivia changed the topic", substring = true) and hasText("not signed", substring = true)).assertExists()
        compose.onNode(hasText("Olivia made Mei a moderator") and hasText("· signed", substring = true)).assertExists()
        compose.onNodeWithText("does not know", substring = true).assertExists()
        // Who is banned is no member: their name is asked for.
        assertTrue(door.asked("members_get").any { Harbour.spam in it.toString() })
    }

    // ------------------------------------------------------------------- people

    @Test
    fun guestsAndTimeOutsAreListedAndCanBeChanged() {
        open()
        compose.onNodeWithText("People · 2").assertExists()
        compose.onAllNodesWithText("Make member").onFirst().performClick()
        until { door.acts().isNotEmpty() }
        // Those who are here come first.
        assertEquals("""{"k":"role","user":"${Harbour.nico}","role":"regular"}""", door.acts()[0].toString())
        compose.onNodeWithText("End timeout").performScrollTo().performClick()
        until { door.acts().size == 2 }
        assertEquals("""{"k":"timeout","user":"${Water.jonas}","until":null}""", door.acts()[1].toString())
    }

    @Test
    fun aBanIsLiftedAfterAQuestion() {
        open()
        press("Bans")
        compose.until("Cheap Sails")
        compose.onNodeWithText("by Mei, until lifted — Advertising in every channel").assertExists()
        compose.onAllNodesWithText("Lift").onFirst().performClick()
        compose.until("Lift the ban on Cheap Sails?")
        assertTrue(door.acts().isEmpty())
        press("Lift")
        until { door.acts().isNotEmpty() && door.asked("bans_get").size == 2 }
        assertEquals("""{"k":"unban","user":"${Harbour.spam}"}""", door.acts().single().toString())
    }

    @Test
    fun aListOfBansWithTheSamePersonTwiceDoesNoHarm() {
        val b = """{"user":"${Harbour.spam}","name":"A\nB","by":"","at":-1,"until":${Long.MIN_VALUE}}"""
        open(app = Harbour.app(door) { t, _ -> if (t == "bans_get") """{"t":"bans","bans":[$b,$b,7,{"user":null}]}""" else null })
        press("Bans")
        compose.until("A B")
        assertEquals(1, compose.onAllNodesWithText("Lift").fetchSemanticsNodes().size)
    }

    // --------------------------------------------------------------- one person

    @Test
    fun aTimeOutIsSentAsChosen() {
        val app = open(Water.mei)
        press("Time out…")
        compose.until("Time out Mei")
        compose.onNodeWithText("1 week").performClick()
        compose.onNodeWithContentDescription("Reason", substring = true).performTextInput("Let it rest")
        val before = System.currentTimeMillis()
        press("Time out")
        until { door.acts().isNotEmpty() }
        val act = door.acts().single()
        assertEquals(listOf("timeout", Water.mei, "Let it rest"), listOf("k", "user", "reason").map { act.text(it) })
        assertTrue(act.text("until")!!.toLong() - before in 604_800_000L..604_860_000L)
        until { compose.onAllNodesWithText("Time out Mei").fetchSemanticsNodes().isEmpty() }
        assertNull(app.nav.remark)
    }

    @Test
    fun aBanThatDeletesAsksOnceMore() {
        open(Water.mei)
        press("Ban…")
        compose.until("Joined through an invite by Olivia")
        compose.onNodeWithText("All time").performScrollTo().performClick()
        compose.onNodeWithText("Also refuse their network address", substring = true).performScrollTo().performClick()
        press("Ban")
        compose.until("Delete their messages as well?")
        assertTrue(door.acts().isEmpty())
        press("Ban")
        until { door.acts().isNotEmpty() }
        assertEquals("""{"k":"ban","user":"${Water.mei}","purge":3153600000,"block_addr":true}""", door.acts().single().toString())
    }

    @Test
    fun whatTheServerRefusesIsSaidAndCanBeTriedAgain() {
        val app = open(Water.mei, Harbour.app(door) { t, r -> if (t == "act") """{"t":"error","code":"forbidden","message":"You may not do that.","ref":"${'$'}ref"}""" else Harbour.usual(t, r) })
        press("Kick from server…")
        compose.until("Kick Mei from server")
        press("Kick from server")
        compose.until("You may not do that.")
        assertEquals("You may not do that.", app.nav.remark)
        compose.onAllNodesWithText("Kick from server").onLast().assertIsEnabled()
    }

    @Test
    fun aRoleIsGivenAfterSayingWhatItMeans() {
        open(Harbour.nico)
        compose.onNodeWithText("Make moderator").performScrollTo().performClick()
        compose.until("Make moderator: Nico")
        assertTrue(door.acts().isEmpty())
        press("Make moderator")
        until { door.acts().isNotEmpty() }
        assertEquals("""{"k":"role","user":"${Harbour.nico}","role":"mod"}""", door.acts().single().toString())
    }

    @Test
    fun nothingIsOfferedAboutSomeoneAboveOrOneself() {
        open(Water.olivia)
        compose.onNodeWithText("You can only act on people with a lower role than yours.").assertExists()
        compose.onNodeWithText("Ban…").assertDoesNotExist()
    }

    @Test
    fun aMemberSeesNoModeration() {
        open(app = Harbour.app(door, "regular"))
        compose.onNodeWithText("Only moderators can do this.").assertExists()
        assertTrue(door.asked("bans_get").isEmpty() && door.asked("audit_get").isEmpty())
    }

    @Test
    fun whoMayDoWhatToWhom() {
        val all = listOf(Water.gus, Water.olivia, Water.mei, Water.jonas, Harbour.nico)
        fun may(role: String) = Harbour.server(role).let { s -> all.filter { canModerate(s, it) } to all.associateWith { u -> roleSteps(s, u).map { it.role } }.filterValues { it.isNotEmpty() } }
        assertEquals(listOf<String>() to emptyMap<String, List<Role>>(), may("regular"))
        assertEquals(listOf(Water.jonas, Harbour.nico) to mapOf(Water.jonas to listOf(Role.MEMBER), Harbour.nico to listOf(Role.REGULAR)), may("mod"))
        assertEquals(
            listOf(Water.mei, Water.jonas, Harbour.nico) to mapOf(
                Water.mei to listOf(Role.REGULAR), Water.jonas to listOf(Role.MEMBER, Role.MOD), Harbour.nico to listOf(Role.REGULAR, Role.MOD),
            ),
            may("admin"),
        )
        val owner = Harbour.server("owner")
        assertEquals(listOf(Role.ADMIN, Role.REGULAR), roleSteps(owner, Water.mei).map { it.role })
        assertFalse(canSetRole(owner, Water.mei, Role.OWNER) || canSetRole(owner, Water.gus, Role.MOD) || canBan(owner, Water.gus))
        // Someone who is no member ranks lowest, but has no role to change.
        assertTrue(canBan(owner, Harbour.spam))
        assertFalse(canSetRole(owner, Harbour.spam, Role.MOD))
        // What each step will mean has words.
        for (s in listOf(owner, Harbour.server("owner", guests = false))) for (u in all) for (step in roleSteps(s, u)) {
            assertTrue(step.what, Words.find(step.what) != null && Words.find(step.label) != null)
        }
    }

    @Test
    fun whatIsSignedHoldsNothingThatWasNotChosen() {
        assertEquals("""{"user":"u"}""", fieldsOf(Measure.KICK, "u", 3600, 60, true, "  ", 1000).toString())
        assertEquals("""{"user":"u"}""", fieldsOf(Measure.BAN, "u", 0, 0, false, "", 1000).toString())
        assertEquals("""{"user":"u","until":61000,"reason":"r"}""", fieldsOf(Measure.TIMEOUT, "u", 60, 60, true, " r ", 1000).toString())
    }
}
