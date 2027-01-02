package de.schatter.android

import android.content.Context
import androidx.compose.runtime.getValue
import androidx.compose.runtime.key
import androidx.compose.runtime.mutableIntStateOf
import androidx.compose.runtime.setValue
import androidx.compose.ui.test.assertCountEquals
import androidx.compose.ui.test.assertIsEnabled
import androidx.compose.ui.test.assertIsNotEnabled
import androidx.compose.ui.test.hasContentDescription
import androidx.compose.ui.test.hasText
import androidx.compose.ui.test.junit4.v2.createComposeRule
import androidx.compose.ui.test.onAllNodesWithTag
import androidx.compose.ui.test.onAllNodesWithText
import androidx.compose.ui.test.onNodeWithTag
import androidx.compose.ui.test.onNodeWithText
import androidx.compose.ui.test.performClick
import androidx.compose.ui.test.performScrollTo
import androidx.compose.ui.test.performTextInput
import androidx.compose.ui.test.performTextReplacement
import androidx.test.core.app.ApplicationProvider
import de.schatter.android.core.WireJson
import de.schatter.android.core.text
import de.schatter.android.platform.wordsOf
import de.schatter.android.ui.Nav
import de.schatter.android.ui.Place
import de.schatter.android.ui.Root
import de.schatter.android.ui.Words
import de.schatter.android.ui.t
import kotlinx.serialization.json.JsonArray
import kotlinx.serialization.json.JsonObject
import kotlinx.serialization.json.JsonPrimitive
import kotlinx.serialization.json.jsonObject
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNotNull
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Rule
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.RobolectricTestRunner
import org.robolectric.annotation.Config
import org.robolectric.annotation.GraphicsMode

/**
 * Encrypted channels: above all that nothing takes the place of one that went, so that the line
 * somebody is writing is never sent into another one; and what the presses ask of the core.
 */
@RunWith(RobolectricTestRunner::class)
@GraphicsMode(GraphicsMode.Mode.NATIVE)
@Config(sdk = [36], qualifiers = "w411dp-h891dp-xhdpi", application = android.app.Application::class)
class EncryptedTest {
    @get:Rule(order = Apps.FIRST) val apps = Apps()
    @get:Rule val compose = createComposeRule()
    private val context = ApplicationProvider.getApplicationContext<Context>()
    private val door = ScriptDoor()
    private lateinit var app: AppState
    /** Another number, and the screen is made anew, as when Android restores an activity. */
    private var round by mutableIntStateOf(0)

    private fun start(known: String = Harboured.known(Harboured.channel()), open: Boolean = true, state: String = Harboured.state(known)) {
        app = Water.app(context, door)
        app.store.set { it.copy(language = "en") }
        Words.use("en")
        door.tell(state)
        door.tell(Harboured.log())
        until { app.core.server(Water.URL)?.logs?.containsKey(Harboured.ID) == true }
        if (open) app.open(Water.URL, Harboured.ID)
        compose.setContent { key(round) { Root(app) } }
        compose.waitForIdle()
    }

    private fun tell(vararg updates: String) {
        updates.forEach(door::tell)
        val mark = (++marks).toFloat()
        door.tell("""{"area":"voice","t":"link","rtt":$mark}""")
        compose.waitUntil(5000) { app.core.link.value.rtt == mark }
        compose.waitForIdle()
    }
    private var marks = 0

    private fun sent(area: String, t: String): List<JsonObject> =
        synchronized(door.sent) { door.sent.toList() }.map { WireJson.parseToJsonElement(it).jsonObject }.filter { it.text("area") == area && it.text("t") == t }

    private fun there(text: String) = compose.onAllNodes(hasText(text, substring = true)).fetchSemanticsNodes().isNotEmpty()
    private fun noField() {
        compose.onAllNodesWithTag("composer").assertCountEquals(0)
        compose.onAllNodesWithTag("send").assertCountEquals(0)
    }
    private fun field() = compose.onAllNodesWithTag("composer").assertCountEquals(1)

    private val gone = Harboured.state(Harboured.known(Harboured.channel(missing = true)), row = false)
    private val takenOut = Harboured.channel("""{"is":"closed","why":{"how":"taken_out","by":"${Water.olivia}"}}""", readers = emptyList(), keeper = false)

    // ------------------------------------------------------- nothing takes its place

    @Test
    fun whoeverIsWritingWhenItGoesHasNoFieldUntilTheyPickAChannel() {
        start()
        compose.onNodeWithTag("composer").performTextInput("the safe is open")
        tell(gone)
        noField()
        assertTrue(there(t("encrypted.missing", "name" to "harbour")))
        // Nobody else was opened, in the core as on the screen.
        assertEquals(Harboured.ID, app.channelOf(app.core.server(Water.URL)!!))
        assertTrue(sent("chat", "open").none { it.text("channel") == Water.GENERAL })

        // Nor after the screen was turned or made anew, or the connection came back.
        compose.runOnIdle { round++ }
        compose.waitForIdle()
        noField()
        tell(Water.online(), gone)
        noField()

        // Picked by hand, another channel has its own field, and nothing in it.
        compose.runOnIdle { app.open(Water.URL, Water.GENERAL) }
        field()
        assertEquals("", app.compose(Water.URL, Water.GENERAL).field.text.toString())
        assertTrue(sent("chat", "say").isEmpty())
        // What was written lies nowhere open.
        app.composers.of(Water.URL, Harboured.ID).keep()
        assertFalse(context.getSharedPreferences("composer", Context.MODE_PRIVATE).all.toString().contains("safe"))
    }

    @Test
    fun whicheverWayItGoes() {
        start()
        val ways = listOf(
            "taken out" to Harboured.state(Harboured.known(takenOut), row = false),
            "gone without a trace" to Harboured.state(Harboured.known(), row = false),
            "the server has none any more" to Harboured.state(Harboured.known(Harboured.channel(missing = true)), row = false, mls = false),
            "this phone does not open them" to Harboured.state(Harboured.known(devices = "", trouble = "locked"), row = false),
            "not listed yet" to Harboured.state(Harboured.known(Harboured.channel("""{"is":"waiting","keeper":false}""")), row = false),
            "said to be another kind" to Harboured.state(Harboured.known(takenOut), row = false)
                .replace("\"channels\":[{\"id\":\"${Water.GENERAL}\"", "\"channels\":[{\"id\":\"${"c5".repeat(12)}\",\"name\":\"harbour\",\"kind\":\"text\"},{\"id\":\"${Water.GENERAL}\""),
        )
        for ((way, state) in ways) {
            tell(Harboured.state(Harboured.known(Harboured.channel())))
            field()
            tell(state)
            noField()
            compose.onAllNodesWithTag("encrypted-left").assertCountEquals(1)
            assertEquals(way, Harboured.ID, app.channelOf(app.core.server(Water.URL)!!))
        }
        assertTrue(there(t("encrypted.left", "name" to "harbour")))
        // It is back: so is the field, for the same channel.
        tell(Harboured.state(Harboured.known(Harboured.channel())))
        field()
        compose.onNodeWithTag("composer").performTextInput("back")
        compose.onNodeWithTag("send").performClick()
        assertEquals(listOf(Harboured.ID), sent("chat", "say").map { it.text("channel") })
    }

    /** The system ended the app, and it is started again: before the server has said which channels there are, and after. */
    @Test
    fun anAppThatWasEndedComesBackToItAndToNoOther() {
        start()
        app.nav.drawer = Nav.Drawer.NONE
        val again = ScriptDoor()
        val next = Water.app(context, again)
        assertEquals(Harboured.ID, next.channelOf(next.core.server(Water.URL)!!))
        app = next
        compose.runOnIdle { round++ }
        compose.waitForIdle()
        noField()
        // What is not known yet is said as that.
        again.tell(Harboured.state(Harboured.known(devices = ""), row = false))
        until { next.core.server(Water.URL)?.has("mls") == true }
        compose.waitForIdle()
        noField()
        assertTrue(there(t("encrypted.waiting")))
        again.tell(Harboured.state(Harboured.known(), row = false))
        until { next.core.server(Water.URL)!!.enc.devices.isNotEmpty() }
        compose.waitForIdle()
        noField()
        assertTrue("with the name it had", there(t("encrypted.left", "name" to "harbour")))
        assertTrue(again.sent.none { "\"say\"" in it || Water.GENERAL in it })
    }

    @Test
    fun aNotificationLeadsToTheOneItIsFromOrToNone() {
        start(open = false)
        compose.runOnIdle { app.open(Water.URL, Water.GENERAL) }
        field()
        tell(gone)
        field()
        compose.runOnIdle { app.notifier.open(Water.URL, Harboured.ID, null) }
        compose.waitForIdle()
        noField()
        compose.onAllNodesWithTag("encrypted-left").assertCountEquals(1)
    }

    /** Where it cannot be written in though it is listed, there is no field either, and why is said. */
    @Test
    fun aFieldIsThereOnlyWhereWhatIsWrittenCanGo() {
        start()
        fun standing(access: String, keeper: Boolean = true) = Harboured.state(Harboured.known(Harboured.channel(access, keeper = keeper)))
        for ((state, text, writes) in listOf(
            Triple(standing("""{"is":"waiting","keeper":false}"""), t("encrypted.waiting"), true),
            Triple(standing("""{"is":"waiting","keeper":true}"""), t("encrypted.waitingKeeper"), false),
            Triple(standing("""{"is":"broken","why":"set_back"}"""), t("encrypted.broken.setBack"), false),
            Triple(standing("""{"is":"broken","why":"rules"}"""), t("encrypted.broken.rules"), false),
            Triple(standing("""{"is":"broken","why":"split"}"""), t("encrypted.broken.split"), false),
            Triple(standing("""{"is":"broken","why":"full"}"""), t("encrypted.broken.full"), false),
            Triple(standing("""{"is":"broken","why":"storage"}"""), t("android.encrypted.storage"), false),
            Triple(standing("""{"is":"something new"}"""), t("encrypted.waiting"), false),
            Triple(Harboured.state(Harboured.known(Harboured.channel(), out = "removed")), t("encrypted.ownGone"), false),
            Triple(Harboured.state(Harboured.known(Harboured.channel("""{"is":"waiting"}"""), out = "full")), t("encrypted.ownFull", "count" to 10), false),
            Triple(Harboured.state(Harboured.known(Harboured.channel()), mls = false), t("encrypted.off"), false),
        )) {
            tell(state)
            assertTrue(text, there(text))
            if (writes) field() else noField()
        }
        // What the server says of its lists holds as well, and no word of it is none.
        tell(Harboured.state(Harboured.known(Harboured.channel()), can = """["view"]"""))
        assertTrue(there(t("chat.readOnly")))
        noField()
        tell(Harboured.state(Harboured.known(Harboured.channel()), can = "[]"))
        noField()
    }

    // ------------------------------------------------------------------ what one does

    /** The newest press of a kind, answered: done, or refused with [no]. */
    private fun pressed(t: String, no: String? = null): JsonObject {
        compose.waitUntil(5000) { sent("encrypted", t).isNotEmpty() }
        val cmd = sent("encrypted", t).last()
        val id = cmd.text("id")
        if (id != null) tell(Pages.frame(if (no == null) """{"t":"acted","id":"$id"}""" else """{"t":"error","code":"enc_not_now","message":"$no","ref":"$id"}"""))
        return cmd
    }
    private fun users(cmd: JsonObject, key: String = "users") = (cmd[key] as JsonArray).map { (it as JsonPrimitive).content }
    private fun press(text: String) { compose.onNode(hasText(text)).let { runCatching { it.performScrollTo() }; it.performClick() }; compose.waitForIdle() }
    private fun pressAbout(text: String) { compose.onNode(hasContentDescription(text)).performScrollTo().performClick(); compose.waitForIdle() }
    /** The button of the question, which stands over the page. */
    private fun confirm(text: String) { compose.onAllNodes(hasText(text)).let { all -> all[all.fetchSemanticsNodes().lastIndex].performClick() }; compose.waitForIdle() }

    @Test
    fun aKeeperLetsInTakesOutAndNames() {
        start(Harboured.known(Harboured.channel(readers = Harboured.people.take(2), waiting = listOf(Water.mei))))
        compose.runOnIdle { app.nav.to(Place.Readers(Water.URL, Harboured.ID)) }
        compose.waitForIdle()
        // Somebody new, whose name is asked about first.
        pressAbout("${t("encrypted.letIn")}: Jonas")
        assertTrue(sent("encrypted", "let_in").isEmpty())
        assertTrue(there(t("encrypted.letInWhy", "name" to "Jonas")))
        confirm(t("encrypted.letIn"))
        assertEquals(listOf(Water.jonas), users(pressed("let_in")))
        pressAbout("${t("encrypted.letIn")}: Mei")
        confirm(t("encrypted.letIn"))
        assertEquals(listOf(Water.mei), users(pressed("let_in", no = "encrypted.busy")))
        assertTrue(there(t("encrypted.busy")))
        pressAbout("${t("encrypted.takeOut")}: Olivia")
        confirm(t("encrypted.takeOut"))
        assertEquals(listOf(Water.olivia), users(pressed("take_out")))
        pressAbout("${t("encrypted.keeperTake")}: Olivia")
        assertEquals(listOf(Water.gus), users(pressed("keepers")))
        press(t("encrypted.leave"))
        assertTrue(there(t("encrypted.leaveWhy")))
        confirm(t("encrypted.leave"))
        assertEquals(Harboured.ID, pressed("leave").text("channel"))
    }

    @Test
    fun theLastKeeperStaysOneAndWhoIsNoneDoesNothing() {
        start(Harboured.known(Harboured.channel(readers = listOf(Harboured.people[0], Harboured.people[2]))))
        compose.runOnIdle { app.nav.to(Place.Readers(Water.URL, Harboured.ID)) }
        compose.waitForIdle()
        assertTrue(there(t("encrypted.keeperAlone")))
        compose.onAllNodes(hasContentDescription("${t("encrypted.keeperTake")}: Gus")).assertCountEquals(0)
        compose.onAllNodes(hasContentDescription("${t("encrypted.keeperMake")}: Mei")).assertCountEquals(1)
        tell(Harboured.state(Harboured.known(Harboured.channel(keeper = false)), role = "regular"))
        for (what in listOf("takeOut", "keeperMake", "keeperTake", "letIn")) compose.onAllNodes(hasContentDescription("${t("encrypted.$what")}: Olivia")).assertCountEquals(0)
        assertFalse(there(t("encrypted.letInWho")))
    }

    @Test
    fun anAdminOutsideSeesTheListAndNothingElse() {
        start(state = Harboured.state(Harboured.known(), can = "[]"))
        noField()
        assertTrue(there(t("encrypted.closedAdmin")))
        // Nothing of it is asked for.
        assertTrue(sent("chat", "open").none { it.text("channel") == Harboured.ID })
        compose.runOnIdle { app.nav.to(Place.Readers(Water.URL, Harboured.ID)) }
        compose.waitUntil(5000) { door.sent.any { "acl_get" in it } }
        tell(Pages.acl(Harboured.ID, """{"view":["u:${Water.olivia}","u:${Water.mei}"]}"""))
        pressAbout("${t("encrypted.takeOut")}: Mei")
        confirm(t("encrypted.takeOut"))
        compose.waitUntil(5000) { sent("server", "act").isNotEmpty() }
        val act = sent("server", "act").last()["action"]!!.jsonObject
        assertEquals("acl_set", act.text("k"))
        assertEquals(listOf("u:${Water.olivia}"), users(act, "subjects"))
        assertTrue(sent("encrypted", "take_out").isEmpty())
    }

    @Test
    fun aBrokenOneIsRepairedWithoutWhomTheKeeperLeavesOut() {
        start(Harboured.known(Harboured.channel("""{"is":"broken","why":"set_back"}""")))
        press(t("encrypted.repair"))
        press(t("encrypted.repairWithout", "name" to "Mei"))
        compose.onNodeWithTag("repair-go").performScrollTo().performClick()
        assertEquals(listOf(Water.mei), users(pressed("repair"), "without"))
        // Who is no keeper cannot.
        compose.runOnIdle { app.nav.back() }
        tell(Harboured.state(Harboured.known(Harboured.channel("""{"is":"broken","why":"set_back"}""", keeper = false))))
        assertFalse(there(t("encrypted.repair")))
    }

    @Test
    fun whoIsNewIsLookedAtBeforeAnybodyWrites() {
        start(Harboured.known(Harboured.channel("""{"is":"unproven","strangers":["${Water.jonas}"]}""")))
        noField()
        // With the start of their key: the name is the server's word.
        assertTrue(there("Jonas (dddd·dddd)"))
        press(t("encrypted.strangersFine"))
        // Exactly those who were shown are said yes to.
        assertEquals(listOf(Water.jonas), users(pressed("accept", no = "encrypted.busy")))
        assertTrue(there(t("encrypted.busy")))
    }

    @Test
    fun oneIsMadeAndShownAndNothingIsMadeInTheClearInstead() {
        start(Harboured.known())
        compose.runOnIdle { app.open(Water.URL, Water.GENERAL); app.nav.to(Place.ChannelSettings(Water.URL, null)) }
        compose.onNode(hasContentDescription(t("common.name"))).performTextReplacement("harbour")
        press("${t("encrypted.make")} (${t("encrypted.trial")})")
        for (key in listOf("makeWhy", "makePrice", "makeNotYet", "trialWhy", "makeThen")) assertTrue(key, there(t("encrypted.$key")))
        press(t("common.create"))
        // Refused, it stays on the page with the reason.
        pressed("create", no = "encrypted.busy")
        assertTrue(there(t("encrypted.busy")))
        press(t("common.create"))
        compose.waitUntil(5000) { sent("encrypted", "create").size == 2 }
        val id = sent("encrypted", "create").last().text("id")
        tell("""{"area":"encrypted","t":"made","server":"${Water.URL}","id":"$id","channel":"${Harboured.ID}"}""", Harboured.state(Harboured.known(Harboured.channel())))
        pressed("create")
        assertEquals(Harboured.ID, app.channelOf(app.core.server(Water.URL)!!))
        assertTrue(app.nav.pages.isEmpty())
        assertTrue(sent("server", "act").none { "channel_create" in it.toString() })
    }

    @Test
    fun whereThereCanBeNoneTheSwitchSaysWhy() {
        start(state = Harboured.state(Harboured.known(devices = "", trouble = "storage"), row = false), open = false)
        compose.runOnIdle { app.nav.to(Place.ChannelSettings(Water.URL, null)) }
        compose.waitForIdle()
        compose.onNodeWithText("${t("encrypted.make")} (${t("encrypted.trial")})").assertIsNotEnabled()
        assertTrue(there(t("android.encrypted.storage")))
        // A server without them is not asked about them.
        tell(Harboured.state(Harboured.known(devices = ""), row = false, mls = false))
        assertFalse(there(t("encrypted.make")))
        compose.onNode(hasContentDescription(t("common.name"))).performTextReplacement("boats")
        compose.onNodeWithText(t("common.create")).assertIsEnabled()
    }

    @Test
    fun aMissingOneIsSaidInTheListUntilItIsForgotten() {
        start(open = false)
        tell(gone)
        compose.runOnIdle { app.nav.drawer = Nav.Drawer.NAV }
        compose.waitForIdle()
        compose.onAllNodesWithTag("encrypted-missing").assertCountEquals(1)
        press(t("encrypted.missingForget"))
        assertTrue(there(t("encrypted.missingForgetWhy", "name" to "harbour")))
        assertTrue(sent("encrypted", "forget").isEmpty())
        confirm(t("encrypted.missingForget"))
        assertEquals(Harboured.ID, pressed("forget").text("channel"))
    }

    /** Taken back, or copied, and the app started again: the server lists none of them, and nobody is left waiting for it. */
    @Test
    fun aPhoneThatIsNoDeviceAnyMoreSaysSoWhereItsChannelsWere() {
        start(state = Harboured.state(Harboured.known(Harboured.channel("""{"is":"waiting","keeper":false}"""), devices = "", out = "removed"), row = false))
        noField()
        assertTrue(there(t("encrypted.ownGone")))
        assertFalse(there(t("encrypted.waiting")))
        compose.runOnIdle { app.nav.drawer = Nav.Drawer.NAV }
        compose.waitForIdle()
        compose.onAllNodesWithTag("encrypted-removed").assertCountEquals(1)
        // In use a second time it says that, and not that somebody removed it.
        tell(Harboured.state(Harboured.known(Harboured.channel(), devices = "", out = "copied"), row = false))
        assertTrue(there(t("encrypted.copied")))
        assertFalse(there(t("encrypted.ownGone")))
        compose.onAllNodesWithTag("encrypted-removed").assertCountEquals(1)
        tell(Harboured.state(Harboured.known(Harboured.channel(), out = "copied")))
        compose.runOnIdle { app.nav.drawer = Nav.Drawer.NONE }
        noField()
        assertTrue(there(t("encrypted.copied")))
        // Used again, the word goes.
        tell(Harboured.state(Harboured.known(Harboured.channel())))
        compose.onAllNodesWithTag("encrypted-removed").assertCountEquals(0)
        field()
    }

    @Test
    fun aNewDeviceIsSaidUntilItIsPutAwayAndAnOldOneRemoved() {
        start()
        // The settings are an identity's, so the server has to know this one.
        fun tell(state: String) = this.tell(state.replace(Water.gus, app.identities.value[0].id))
        val fresh = Harboured.device('9', "web")
        tell(Harboured.state(Harboured.known(Harboured.channel(), devices = Harboured.device('1', "android", ""","here":true""") + "," + fresh, new = "\"${"9".repeat(64)}\"")))
        assertTrue(there(t("encrypted.ownNew", "kind" to t("encrypted.kind.web"))))
        // Told again without it, the word stays until somebody read it.
        tell(Harboured.state(Harboured.known(Harboured.channel(), devices = Harboured.device('1', "android", ""","here":true""") + "," + fresh)))
        press(t("encrypted.own"))
        assertFalse(there(t("encrypted.ownNew", "kind" to t("encrypted.kind.web"))))
        assertTrue(there(t("encrypted.ownThis")))
        pressAbout("${t("encrypted.ownRemove")}: ${t("encrypted.kind.web")} 9999·9999")
        assertTrue(there(t("encrypted.ownRemoveWhy")))
        confirm(t("encrypted.ownRemove"))
        assertEquals("9".repeat(64), pressed("remove_device").text("key"))
        // And this one, taken back from another, is used again by a press.
        tell(Harboured.state(Harboured.known(Harboured.channel(), out = "removed")))
        press(t("encrypted.ownAgain"))
        pressed("renew")
    }

    // ---------------------------------------------------------------- what is shown

    @Test
    fun whatIsClosedIsOneRowAndSaysWhy() {
        start()
        assertTrue(there(t("encrypted.before_other", "count" to 3)))
        assertTrue(there(t("encrypted.line.letIn", "name" to "Olivia", "who" to "Gus")))
        assertTrue(there(t("encrypted.line.keeper", "name" to "Olivia", "who" to "Gus")))
        compose.onAllNodes(hasContentDescription(t("encrypted.shut.author"), substring = true)).assertCountEquals(1)
        val server = app.core.server(Water.URL)!!
        // What a notification or a quote would say.
        assertEquals(t("encrypted.shut.author"), server.wordsOf(server.logs[Harboured.ID]!!.messages[5], 200))
        // One that waits for its key is not one that failed.
        tell("""{"area":"chat","t":"unsent","server":"${Water.URL}","messages":[{"id":"u1","channel":"${Harboured.ID}","content":"soon","ts":${Water.AT}}]}""")
        assertFalse(there(t("encrypted.sendWait")))
        tell(Harboured.state(Harboured.known(Harboured.channel("""{"is":"waiting"}"""))))
        assertTrue(there(t("encrypted.sendWait")))
        assertFalse(there(t("chat.sendAgain")))
    }

    @Test
    fun theSettingsOfOneHaveNoListOfWhoSeesIt() {
        start()
        compose.runOnIdle { app.nav.to(Place.ChannelSettings(Water.URL, Harboured.ID)) }
        compose.waitUntil(5000) { door.sent.any { "acl_get" in it } }
        tell(Pages.acl("", "{}"))
        compose.waitUntil(5000) { door.sent.count { "acl_get" in it } >= 2 }
        tell(Pages.acl(Harboured.ID, """{"view":["u:${Water.gus}"]}"""))
        assertTrue(there(t("encrypted.readers")))
        assertTrue(there(t("dialogs.perm.send")))
        for (no in listOf("dialogs.perm.view", "dialogs.perm.attach", "dialogs.perm.mentionEveryone", "dialogs.visible.label")) assertFalse(no, there(t(no)))
    }

    /** A server may list one as a voice channel: nobody is asked for the microphone, and nothing is joined. */
    @Test
    fun thereAreNoCallsInOne() {
        start(open = false)
        compose.runOnIdle { app.joinVoice(Water.URL, Harboured.ID) }
        compose.waitForIdle()
        assertTrue(there(t("android.encrypted.noCalls")))
        assertTrue(sent("voice", "join").isEmpty())
    }

    @Test
    fun theKeyIsGivenToTheCoreBesideTheRest() {
        var given: de.schatter.android.core.DeviceKey? = null
        val door = object : ScriptDoor() {
            override fun start(config: String, device: de.schatter.android.core.DeviceKey?): String? { given = device; assertFalse("key" in config); return null }
        }
        app = Water.app(context, door)
        assertNotNull(given)
        assertEquals(32, given!!.key.size)
        assertTrue(given!!.folder.startsWith(context.noBackupFilesDir.path))
        assertNull(app.broken)
    }
}
