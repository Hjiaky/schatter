package de.schatter.android

import android.Manifest
import android.media.AudioDeviceInfo
import android.media.AudioManager
import androidx.compose.ui.semantics.SemanticsActions
import androidx.compose.ui.semantics.SemanticsProperties
import androidx.compose.ui.test.SemanticsMatcher
import androidx.compose.ui.test.assertIsNotEnabled
import androidx.compose.ui.test.getBoundsInRoot
import androidx.compose.ui.test.getUnclippedBoundsInRoot
import androidx.compose.ui.test.hasContentDescription
import androidx.compose.ui.test.junit4.v2.createComposeRule
import androidx.compose.ui.test.onAllNodesWithContentDescription
import androidx.compose.ui.test.onNodeWithContentDescription
import androidx.compose.ui.test.onNodeWithText
import androidx.compose.ui.test.performClick
import androidx.compose.ui.test.performSemanticsAction
import androidx.compose.ui.test.performTouchInput
import androidx.test.core.app.ApplicationProvider
import de.schatter.android.core.WireJson
import de.schatter.android.platform.Settings
import de.schatter.android.ui.Nav
import de.schatter.android.ui.Place
import de.schatter.android.ui.Root
import kotlinx.serialization.json.JsonObject
import kotlinx.serialization.json.jsonObject
import kotlinx.serialization.json.jsonPrimitive
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Rule
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.RobolectricTestRunner
import org.robolectric.Shadows.shadowOf
import org.robolectric.annotation.Config
import org.robolectric.annotation.GraphicsMode
import org.robolectric.shadows.AudioDeviceInfoBuilder
import org.robolectric.util.ReflectionHelpers

/** People in voice, and updates of a call, for the tests and the pictures of the voice stage. */
object Voices {
    fun allowMicrophone() = shadowOf(ApplicationProvider.getApplicationContext<android.app.Application>()).grantPermissions(Manifest.permission.RECORD_AUDIO)

    private fun audio() = ApplicationProvider.getApplicationContext<android.app.Application>().getSystemService(AudioManager::class.java)

    /** What the call can be heard at, for a call that starts after this. */
    fun devices(vararg types: Int) = shadowOf(audio()).setAvailableCommunicationDevices(types.mapIndexed(::device))

    /** Robolectric gives every device the same id, and no name. */
    private fun device(at: Int, type: Int): AudioDeviceInfo = AudioDeviceInfoBuilder.newBuilder().setType(type).build().also {
        val handle = Class.forName("android.media.AudioHandle").getDeclaredConstructor(Int::class.java).apply { isAccessible = true }.newInstance(at + 1)
        val port = ReflectionHelpers.getField<Any>(it, "mPort")
        Class.forName("android.media.AudioPort").getDeclaredField("mHandle").apply { isAccessible = true }.set(port, handle)
        Class.forName("android.media.AudioPort").getDeclaredField("mName").apply { isAccessible = true }.set(port, "Olivia’s buds")
    }

    fun heardAt(): Int? = audio().communicationDevice?.type

    fun phoneRings(on: Boolean) { audio().mode = if (on) AudioManager.MODE_RINGTONE else AudioManager.MODE_NORMAL }

    /** [Water.state] of a server that has a soundboard, which that one leaves out. */
    fun state(voice: List<String>, change: (String) -> String = { it }) = change(Water.state(voice.toString()).replace("\"soundboard\",", "\"sound\","))

    fun one(user: String, channel: String = Water.LOUNGE, more: String = "") = """{"user":"$user","channel":"$channel"$more}"""

    fun call(status: String = "connected", channel: String = Water.LOUNGE, muted: Boolean = false, deafened: Boolean = false, why: String? = null) =
        """{"area":"voice","t":"call","status":"$status","server":"${Water.URL}","channel":"$channel","muted":$muted,"deafened":$deafened,"watching":[]${if (why == null) "" else ""","why":"$why""""}}"""

    /** A still of someone in front of their camera, as a phone could have made it. */
    fun still(user: String, hue: Float, width: Int = 320, height: Int = 180): String {
        val picture = android.graphics.Bitmap.createBitmap(width, height, android.graphics.Bitmap.Config.ARGB_8888)
        val paint = android.graphics.Paint(android.graphics.Paint.ANTI_ALIAS_FLAG)
        fun colour(h: Float, s: Float, v: Float) = android.graphics.Color.HSVToColor(floatArrayOf((h + 360) % 360, s, v))
        android.graphics.Canvas(picture).run {
            drawColor(colour(hue, 0.35f, 0.7f))
            val w = width.toFloat()
            val h = height.toFloat()
            paint.color = colour(hue + 160, 0.5f, 0.35f)
            drawOval(w * 0.28f, h * 0.7f, w * 0.72f, h * 1.5f, paint)
            paint.color = colour(25f, 0.4f, 0.8f)
            drawOval(w * 0.41f, h * 0.22f, w * 0.59f, h * 0.68f, paint)
            paint.color = colour(20f, 0.4f, 0.2f)
            drawArc(w * 0.4f, h * 0.17f, w * 0.6f, h * 0.6f, 180f, 180f, true, paint)
            drawCircle(w * 0.47f, h * 0.45f, w * 0.008f, paint)
            drawCircle(w * 0.53f, h * 0.45f, w * 0.008f, paint)
        }
        val out = java.io.ByteArrayOutputStream()
        picture.compress(android.graphics.Bitmap.CompressFormat.JPEG, 80, out)
        val data = android.util.Base64.encodeToString(out.toByteArray(), android.util.Base64.NO_WRAP)
        return """{"area":"voice","t":"still","user":"$user","data":"$data"}"""
    }

    fun speaking(vararg users: String) = """{"area":"voice","t":"speaking","users":[${users.joinToString { "\"$it\"" }}]}"""

    fun link(rtt: Float, loss: Float) = """{"area":"voice","t":"link","rtt":$rtt,"loss_up":$loss,"loss_down":0.0}"""
}

/** What the voice stage, the bar, the panel and the page of the call show and send. */
@RunWith(RobolectricTestRunner::class)
@GraphicsMode(GraphicsMode.Mode.NATIVE)
@Config(sdk = [36], qualifiers = "w411dp-h891dp-xhdpi", application = android.app.Application::class)
class VoiceStageTest {
    @get:Rule(order = Apps.FIRST) val apps = Apps()
    @get:Rule val compose = createComposeRule()
    private val door = ScriptDoor()
    private lateinit var app: AppState

    private fun start(vararg updates: String, settings: (Settings) -> Settings = { it }) {
        Voices.allowMicrophone()
        app = Water.app(ApplicationProvider.getApplicationContext(), door)
        app.store.set { settings(it.copy(theme = "moss-dark", language = "en")) }
        compose.setContent { Root(app) }
        tell(*updates)
    }

    /** Tells the app, and waits until it has read it all. */
    private fun tell(vararg updates: String) {
        for (u in updates) door.tell(u)
        var done = false
        app.core.onPin = { _, _, _ -> done = true }
        door.tell(Water.online())
        compose.waitUntil(5000) { done }
        compose.waitForIdle()
    }

    /** What was sent to the call, without its area and what is said of the microphone by itself. */
    private fun sent(): List<JsonObject> {
        compose.waitForIdle()
        return synchronized(door.sent) { door.sent.map { WireJson.parseToJsonElement(it).jsonObject } }
            .filter { it["area"]?.jsonPrimitive?.content == "voice" && it["t"]?.jsonPrimitive?.content != "gate" }.map { JsonObject(it - "area") }
    }

    private fun json(text: String) = WireJson.parseToJsonElement(text).jsonObject
    private fun press(label: String) = compose.onNodeWithContentDescription(label).performClick()

    private val inLounge = Voices.state(listOf(Voices.one(Water.gus), Voices.one(Water.olivia), Voices.one(Water.mei, more = ""","muted":true""")))

    @Test
    fun joiningSendsTheChannelAndHowTheMicrophoneStarts() {
        start(Voices.state(listOf(Voices.one(Water.olivia))), settings = { it.copy(joinMuted = true) })
        compose.runOnUiThread { app.open(Water.URL, Water.LOUNGE) }
        compose.onNodeWithText("Join voice").performClick()
        assertEquals(listOf(json("""{"t":"join","server":"${Water.URL}","channel":"${Water.LOUNGE}","muted":true}""")), sent())
    }

    @Test
    fun joiningElsewhereSaysWhatItLeavesAndKeepsTheMicrophoneAsItIs() {
        start(inLounge, Voices.call(), settings = { it.copy(joinMuted = true) })
        compose.runOnUiThread { app.open(Water.URL, Water.QUIET) }
        compose.onNodeWithText("You are in \u2068Lounge\u2069. Joining here leaves it.").assertExists()
        compose.onNodeWithText("Join voice").performClick()
        assertEquals(listOf(json("""{"t":"join","server":"${Water.URL}","channel":"${Water.QUIET}","muted":false}""")), sent())
    }

    @Test
    fun nobodyJoinsAServerThatIsNotThere() {
        start(Voices.state(emptyList()), """{"area":"server","t":"status","server":"${Water.URL}","status":"offline","why":"core.conn.lost","tries":2,"changed":false}""")
        compose.runOnUiThread { app.open(Water.URL, Water.LOUNGE) }
        compose.onNodeWithText("Nobody is in Lounge.").assertExists()
        compose.onNodeWithText("Join voice").assertIsNotEnabled()
    }

    @Test
    fun theStageSwitchesTheMicrophoneTheSoundAndLeaves() {
        start(inLounge, Voices.call())
        compose.runOnUiThread { app.open(Water.URL, Water.LOUNGE) }
        press("Mute")
        press("Deafen")
        tell(Voices.call(muted = true, deafened = true))
        press("Unmute")
        press("Undeafen")
        press("Leave voice")
        assertEquals(
            listOf("""{"t":"mute","on":true}""", """{"t":"deafen","on":true}""", """{"t":"mute","on":false}""", """{"t":"deafen","on":false}""", """{"t":"leave"}""").map(::json),
            sent(),
        )
    }

    @Test
    fun theBarStandsOverOtherChannelsAndOpensTheCall() {
        start(inLounge)
        compose.onNodeWithText("Voice connected").assertDoesNotExist()
        tell(Voices.call())
        compose.onNodeWithText("Mic on · Lounge").assertExists()
        press("Mute")
        assertEquals(listOf(json("""{"t":"mute","on":true}""")), sent())
        compose.onNodeWithText("Voice connected").performClick()
        compose.runOnIdle { assertEquals(listOf<Place>(Place.Call), app.nav.pages) }
        // The call ends, and its page with it.
        tell(Voices.call(status = "idle", why = "voice.closed.kicked"))
        compose.runOnIdle { assertEquals(emptyList<Place>(), app.nav.pages) }
        compose.onNodeWithText("A moderator disconnected you from voice.").assertExists()
    }

    @Test
    fun theReasonNamesTheServer() {
        start(inLounge, Voices.call())
        tell(Voices.call(status = "idle", why = "voice.closed.gaveUp"))
        compose.onNodeWithText("Voice ended: Still Water is no longer connected.").assertExists()
    }

    @Test
    fun thePanelBelowTheChannels() {
        start(inLounge, Voices.call())
        compose.runOnUiThread { app.nav.drawer = Nav.Drawer.NAV }
        press("Soundboard")
        compose.runOnIdle { assertEquals(listOf<Place>(Place.Soundboard(Water.URL)), app.nav.sheets) }
        compose.runOnUiThread { app.nav.down() }
        press("Leave voice")
        assertEquals(listOf(json("""{"t":"leave"}""")), sent())
        tell(Voices.call(status = "idle", why = "voice.err.lost"))
        val why = "The voice connection was lost. Check your network and join again."
        compose.runOnUiThread { app.nav.remark = null }
        compose.onNodeWithText(why).performClick()
        compose.onNodeWithText(why).assertDoesNotExist()
    }

    @Test
    fun whoIsMutedByAModeratorIsToldSoAndHasNoSwitch() {
        start(Voices.state(listOf(Voices.one(Water.gus, more = ""","gagged":true"""))), Voices.call())
        compose.runOnUiThread { app.nav.to(Place.Call) }
        compose.onAllNodesWithContentDescription("Unmute").fetchSemanticsNodes().let { assertTrue(it.isEmpty()) }
        compose.onNode(hasContentDescription("Muted by a moderator") and SemanticsMatcher.keyIsDefined(SemanticsProperties.Disabled) and inPage()).assertExists()
    }

    /** The page lies over the bar, which says the same: the last one drawn is the page's. */
    private fun inPage() = SemanticsMatcher("60 dp large") { it.size.width >= 100 }

    @Test
    fun theVolumeOfAPersonIsKeptAndSent() {
        start(inLounge, Voices.call())
        compose.runOnUiThread { app.nav.to(Place.Call) }
        compose.onNodeWithContentDescription("Volume of Olivia: 100 %").performSemanticsAction(SemanticsActions.SetProgress) { it(1.5f) }
        assertEquals(listOf(json("""{"t":"volume","user":"${Water.olivia}","screen":false,"gain":1.5}""")), sent())
        compose.runOnIdle { assertEquals(mapOf(Water.olivia to 1.5f), app.store.settings.value.volumes) }
        // The far end of the line is twice as loud, and no more.
        compose.onNodeWithContentDescription("Volume of Olivia: 150 %").performTouchInput { down(center); moveTo(centerRight); moveBy(androidx.compose.ui.geometry.Offset(500f, 0f)); up() }
        compose.onNodeWithContentDescription("Volume of Olivia: 200 %").assertExists()
        assertEquals("2.0", sent().last()["gain"]?.jsonPrimitive?.content)
        // As they are again: the core is told, and nothing is kept.
        compose.onNodeWithContentDescription("Volume of Olivia: 200 %").performSemanticsAction(SemanticsActions.SetProgress) { it(1f) }
        assertEquals("1.0", sent().last()["gain"]?.jsonPrimitive?.content)
        compose.runOnIdle { assertEquals(emptyMap<String, Float>(), app.store.settings.value.volumes) }
    }

    @Test
    fun keptVolumesAreSentWhenACallStartsAndForWhoComesLater() {
        start(Voices.state(listOf(Voices.one(Water.olivia))), settings = { it.copy(volumes = mapOf(Water.olivia to 0.5f, Water.mei to 7f, Water.jonas to 0.1f)) })
        assertEquals(emptyList<JsonObject>(), sent())
        val olivia = json("""{"t":"volume","user":"${Water.olivia}","screen":false,"gain":0.5}""")
        tell(Voices.call())
        assertEquals(listOf(olivia), sent())
        tell(inLounge)
        val mei = json("""{"t":"volume","user":"${Water.mei}","screen":false,"gain":2.0}""")
        assertEquals(listOf(olivia, mei), sent())
        // The next call knows nothing of the one before.
        tell(Voices.call(status = "idle"))
        tell(Voices.call())
        assertEquals(setOf(olivia, mei), sent().drop(2).toSet())
    }

    @Test
    fun ofTwoPlacesToHearTheCallATapTakesTheOther() {
        Voices.devices(AudioDeviceInfo.TYPE_BUILTIN_SPEAKER, AudioDeviceInfo.TYPE_BUILTIN_EARPIECE)
        start(inLounge, Voices.call())
        compose.runOnUiThread { app.nav.to(Place.Call) }
        press("Where you hear the call: Loudspeaker")
        assertEquals(AudioDeviceInfo.TYPE_BUILTIN_EARPIECE, Voices.heardAt())
        press("Where you hear the call: Earpiece")
        assertEquals(AudioDeviceInfo.TYPE_BUILTIN_SPEAKER, Voices.heardAt())
        compose.runOnIdle { assertEquals(emptyList<Place>(), app.nav.sheets) }
        // The panel has it too.
        compose.runOnUiThread { app.nav.back(); app.nav.drawer = Nav.Drawer.NAV }
        press("Where you hear the call: Loudspeaker")
        assertEquals(AudioDeviceInfo.TYPE_BUILTIN_EARPIECE, Voices.heardAt())
    }

    @Test
    fun ofMoreItAsksWhich() {
        Voices.devices(AudioDeviceInfo.TYPE_BUILTIN_SPEAKER, AudioDeviceInfo.TYPE_BUILTIN_EARPIECE, AudioDeviceInfo.TYPE_WIRED_HEADSET)
        start(inLounge, Voices.call())
        compose.runOnUiThread { app.nav.to(Place.Call) }
        press("Where you hear the call: Headphones")
        compose.onNodeWithText("Earpiece").performClick()
        assertEquals(AudioDeviceInfo.TYPE_BUILTIN_EARPIECE, Voices.heardAt())
        compose.runOnIdle { assertEquals(emptyList<Place>(), app.nav.sheets) }
        // The choice goes with the call.
        press("Where you hear the call: Earpiece")
        compose.runOnIdle { assertEquals(listOf<Place>(Place.Routes), app.nav.sheets) }
        tell(Voices.call(status = "idle"))
        compose.runOnIdle { assertEquals(emptyList<Place>(), app.nav.sheets) }
    }

    @Test
    fun aCallOnHoldSaysSoAndTheMicrophoneTakesItBack() {
        Voices.phoneRings(true)
        start(inLounge, Voices.call())
        tell(Voices.call(muted = true, deafened = true))
        compose.onNodeWithText("On hold while the phone is busy").assertExists()
        compose.onNodeWithText("Voice connected").assertDoesNotExist()
        Voices.phoneRings(false)
        press("Unmute")
        compose.onNodeWithText("On hold while the phone is busy").assertDoesNotExist()
        assertEquals(json("""{"t":"mute","on":false}"""), sent().last())
    }

    @Test
    fun pushToTalkIsHeld() {
        start(inLounge, Voices.call(), settings = { it.copy(mode = "ptt") })
        compose.runOnUiThread { app.nav.to(Place.Call) }
        val talk = compose.onNodeWithText("Hold to talk")
        talk.performTouchInput { down(center) }
        compose.onNodeWithText("The others hear you").assertExists()
        assertEquals(listOf(json("""{"t":"talk","on":true}""")), sent())
        compose.onNodeWithText("The others hear you").performTouchInput { moveBy(androidx.compose.ui.geometry.Offset(0f, -900f)) }
        assertEquals(1, sent().size)
        compose.onNodeWithText("The others hear you").performTouchInput { up() }
        assertEquals(json("""{"t":"talk","on":false}"""), sent().last())
    }

    @Test
    fun theCoreIsToldThatTheMicrophoneIsHeldOpen() {
        start(inLounge, Voices.call(), settings = { it.copy(mode = "ptt") })
        compose.waitForIdle()
        val gates = door.sent.toList().filter { "\"gate\"" in it }.map { json(it)["mode"]?.jsonPrimitive?.content }
        assertEquals("push", gates.last())
    }

    @Test
    fun whateverTakesTheFingerAwayLetsGoOfPushToTalk() {
        start(inLounge, Voices.call(), settings = { it.copy(mode = "ptt") })
        compose.runOnUiThread { app.nav.to(Place.Call) }
        compose.onNodeWithText("Hold to talk").performTouchInput { down(center) }
        compose.runOnUiThread { app.nav.back() }
        assertEquals(listOf("""{"t":"talk","on":true}""", """{"t":"talk","on":false}""").map(::json), sent())
    }

    @Test
    fun aSharedScreenIsOpenedByWhoIsInTheCall() {
        val sharing = Voices.state(listOf(Voices.one(Water.gus), Voices.one(Water.mei, more = ""","screen":true,"title":"Charts","viewers":["${Water.olivia}"]"""), Voices.one(Water.olivia)))
        start(sharing)
        compose.runOnUiThread { app.open(Water.URL, Water.LOUNGE) }
        val watch = hasContentDescription("Watch the screen of Mei", substring = true)
        compose.onNode(watch).assertDoesNotExist()
        tell(Voices.call())
        compose.onNode(watch).performClick()
        compose.runOnIdle { assertEquals(listOf<Place>(Place.Screen(Water.mei)), app.nav.pages) }
    }

    @Test
    fun aCameraIsOpenedByWhoIsInTheCall() {
        val filming = Voices.state(listOf(Voices.one(Water.gus), Voices.one(Water.mei, more = ""","camera":true""")))
        start(filming)
        compose.runOnUiThread { app.open(Water.URL, Water.LOUNGE) }
        val watch = hasContentDescription("Watch the camera of Mei")
        compose.onNode(watch).assertDoesNotExist()
        tell(Voices.call())
        compose.onNode(watch).performClick()
        compose.runOnIdle { assertEquals(listOf<Place>(Place.Screen("camera:${Water.mei}")), app.nav.pages) }
        assertEquals(json("""{"t":"watch","user":"camera:${Water.mei}","on":true}"""), sent().last())
    }

    /** The people, a screen and the cameras are more than the stage has room for: the cameras are not what is cut. */
    @Test
    fun theCamerasAreWholeUnderAScreen() {
        val showing = listOf(Water.mei, Water.olivia, Water.jonas, Water.tide).mapIndexed { i, user -> Voices.one(user, more = ""","camera":true""" + if (i == 0) ""","screen":true""" else "") }
        start(Voices.state(listOf(Voices.one(Water.gus)) + showing), Voices.call())
        compose.runOnUiThread { app.open(Water.URL, Water.LOUNGE) }
        val tile = compose.onNode(hasContentDescription("Watch the camera of Mei"))
        val (seen, whole) = tile.getBoundsInRoot() to tile.getUnclippedBoundsInRoot()
        assertEquals(whole.bottom, seen.bottom)
        assertEquals(whole.top, seen.top)
        assertTrue(seen.bottom > seen.top)
    }

    @Test
    fun aStillGoesWithItsCameraAndWithTheCall() {
        val filming = Voices.state(listOf(Voices.one(Water.gus), Voices.one(Water.mei, more = ""","camera":true"""), Voices.one(Water.olivia, more = ""","camera":true""")))
        val stills = arrayOf(Voices.still(Water.mei, 120f), Voices.still(Water.olivia, 200f))
        start(filming, Voices.call(), *stills)
        assertEquals(setOf(Water.mei, Water.olivia), app.core.stills.value.keys)
        tell(Voices.state(listOf(Voices.one(Water.gus), Voices.one(Water.mei, more = ""","camera":true"""), Voices.one(Water.olivia))))
        assertEquals(setOf(Water.mei), app.core.stills.value.keys)
        tell(Voices.call("idle"))
        assertEquals(emptySet<String>(), app.core.stills.value.keys)
        // Of a server that says more than there are: no more than the bound.
        tell(Voices.call(), *(1..200).map { """{"area":"voice","t":"still","user":"${"%064x".format(it)}","data":"AAAA"}""" }.toTypedArray())
        assertEquals(64, app.core.stills.value.size)
    }

    @Test
    fun aStillIsReadAgainBeforeItIsDrawn() {
        fun read(update: String) = de.schatter.android.ui.voice.stillOf(json(update)["data"]!!.jsonPrimitive.content)
        assertEquals(320, read(Voices.still(Water.mei, 0f))?.width)
        assertEquals(null, read(Voices.still(Water.mei, 0f, 400, 300)))
        for (junk in listOf("", "AAAA", "no base64 at all!", "/9j/4AAQSkZJRgABAQAAAQABAAD/")) assertEquals(null, de.schatter.android.ui.voice.stillOf(junk))
    }

    @Test
    fun whatIsWrittenThereOnlyWhereTheServerHasIt() {
        start(inLounge)
        compose.runOnUiThread { app.open(Water.URL, Water.LOUNGE) }
        compose.waitForIdle()
        assertTrue(door.sent.any { "\"open\"" in it && Water.LOUNGE in it })
        door.sent.clear()
        tell(Voices.state(listOf(Voices.one(Water.olivia))) { it.replace("\"voice_text\",", "") })
        assertTrue(door.sent.any { "\"close\"" in it && Water.LOUNGE in it })
        assertFalse(door.sent.any { "\"open\"" in it && Water.LOUNGE in it })
        compose.onNodeWithText("Join voice").assertExists()
    }

    @Test
    fun theFolkDoNotOutgrowTheStage() {
        val many = (0 until 200).map { it.toString().padStart(64, '0') }
        start(Voices.state(many.map { Voices.one(it) }), Voices.call())
        compose.runOnUiThread { app.open(Water.URL, Water.LOUNGE) }
        compose.onNodeWithText("+189").performClick()
        compose.runOnIdle { assertEquals(listOf<Place>(Place.Call), app.nav.pages) }
    }
}
