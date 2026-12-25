package de.schatter.android

import android.content.Intent
import android.net.Uri
import android.util.Base64
import androidx.activity.compose.LocalActivityResultRegistryOwner
import androidx.activity.result.ActivityResultRegistry
import androidx.activity.result.ActivityResultRegistryOwner
import androidx.activity.result.contract.ActivityResultContract
import androidx.compose.runtime.CompositionLocalProvider
import androidx.compose.ui.semantics.SemanticsActions
import androidx.compose.ui.test.assertIsEnabled
import androidx.compose.ui.test.assertIsNotEnabled
import androidx.compose.ui.test.assertIsSelected
import androidx.compose.ui.test.hasContentDescription
import androidx.compose.ui.test.hasSetTextAction
import androidx.compose.ui.test.junit4.createComposeRule
import androidx.compose.ui.test.longClick
import androidx.compose.ui.test.onAllNodesWithText
import androidx.compose.ui.test.onNodeWithContentDescription
import androidx.compose.ui.test.onNodeWithText
import androidx.compose.ui.test.onRoot
import androidx.compose.ui.test.performClick
import androidx.compose.ui.test.performScrollTo
import androidx.compose.ui.test.performSemanticsAction
import androidx.compose.ui.test.performTextInput
import androidx.compose.ui.test.performTextReplacement
import androidx.compose.ui.test.performTouchInput
import androidx.core.app.ActivityOptionsCompat
import androidx.test.core.app.ApplicationProvider
import com.github.takahirom.roborazzi.captureRoboImage
import de.schatter.android.core.WireJson
import de.schatter.android.platform.OwnSound
import de.schatter.android.platform.OwnSounds
import de.schatter.android.ui.Place
import de.schatter.android.ui.Root
import de.schatter.android.ui.voice.hexColour
import de.schatter.android.ui.voice.inkOn
import de.schatter.android.ui.voice.soundName
import kotlinx.coroutines.runBlocking
import kotlinx.serialization.json.JsonObject
import kotlinx.serialization.json.jsonObject
import org.junit.After
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Rule
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.RobolectricTestRunner
import org.robolectric.Shadows.shadowOf
import org.robolectric.annotation.Config
import org.robolectric.annotation.GraphicsMode
import java.io.ByteArrayInputStream

/** What the soundboard shows, and what it sends for what is pressed. */
@RunWith(RobolectricTestRunner::class)
@GraphicsMode(GraphicsMode.Mode.NATIVE)
@Config(sdk = [36], qualifiers = "w411dp-h891dp-xhdpi", application = android.app.Application::class)
class SoundboardTest {
    @get:Rule val compose = createComposeRule()
    private val door = ScriptDoor()
    private lateinit var app: AppState
    private val file = { n: Int -> n.toString().padStart(64, '0') }

    private fun sound(n: Int, name: String, color: String, role: String = "member") =
        """{"id":"s$n","name":"$name","color":"$color","role":"$role","file":"${file(n)}"}"""

    private val sounds = listOf(
        sound(1, "Fog horn", "#b4553d"), sound(2, "Applause", "#c08a2e"), sound(3, "Sad trombone", "#5f7a3a"),
        sound(4, "Bell buoy at the harbour mouth", "#3f7d74"), sound(5, "Gull", "#f2e6c8"), sound(6, "Order!", "#7a5a9c", "mod"),
        sound(7, "Rain", "url(x)"),
    )

    private fun board(list: List<String> = sounds, slots: String = """{"member":0,"mod":4,"admin":8}""") =
        Water.online().replace(Regex(""""soundboard":\{.*?"sounds":\[]}"""), """"soundboard":{"slots":$slots,"sounds":$list}""")

    private fun call(status: String = "connected") =
        """{"area":"voice","t":"call","status":"$status","server":"${Water.URL}","channel":"${Water.LOUNGE}","muted":false,"deafened":false,"watching":[]}"""

    private fun voice(more: String = "") =
        Water.state("""[{"user":"${Water.gus}","channel":"${Water.LOUNGE}"$more},{"user":"${Water.olivia}","channel":"${Water.LOUNGE}"}]""")

    /** The files the phone's own chooser hands over, one after another. */
    private val chosen = ArrayDeque<Uri>()
    private val chooser = object : ActivityResultRegistryOwner {
        override val activityResultRegistry = object : ActivityResultRegistry() {
            override fun <I, O> onLaunch(requestCode: Int, contract: ActivityResultContract<I, O>, input: I, options: ActivityOptionsCompat?) {
                assertEquals("audio/*", input)
                dispatchResult(requestCode, android.app.Activity.RESULT_OK, Intent().setData(chosen.removeFirst()))
            }
        }
    }

    private fun choose(name: String, type: String, data: ByteArray) {
        val context = ApplicationProvider.getApplicationContext<android.app.Application>()
        val uri = Uri.parse("content://files.example/$name")
        shadowOf(context.contentResolver).registerInputStreamSupplier(uri) { ByteArrayInputStream(data) }
        org.robolectric.Robolectric.setupContentProvider(Files::class.java, "files.example").type = type
        chosen += uri
    }

    /** Another app's files: what they are called and what they are. */
    class Files : android.content.ContentProvider() {
        var type = ""
        override fun onCreate() = true
        override fun getType(uri: Uri) = type
        override fun query(uri: Uri, p: Array<out String>?, s: String?, a: Array<out String>?, o: String?) =
            android.database.MatrixCursor(arrayOf("_display_name")).apply { addRow(arrayOf(uri.lastPathSegment)) }
        override fun insert(uri: Uri, values: android.content.ContentValues?) = null
        override fun update(uri: Uri, v: android.content.ContentValues?, s: String?, a: Array<out String>?) = 0
        override fun delete(uri: Uri, s: String?, a: Array<out String>?) = 0
    }

    private fun open(vararg updates: String, own: List<OwnSound> = emptyList(), theme: String = "moss-dark", microphone: Boolean = true) {
        if (microphone) shadowOf(ApplicationProvider.getApplicationContext<android.app.Application>()).grantPermissions(android.Manifest.permission.RECORD_AUDIO)
        app = Water.app(ApplicationProvider.getApplicationContext(), door)
        app.store.set { it.copy(theme = theme) }
        runBlocking { own.forEach { app.sounds.add(it, byteArrayOf(1)) } }
        updates.forEach(::tell)
        app.nav.up(Place.Soundboard(Water.URL))
        compose.setContent { CompositionLocalProvider(LocalActivityResultRegistryOwner provides chooser) { Root(app) } }
        compose.mainClock.advanceTimeBy(1000)
        compose.waitForIdle()
    }

    /** A call that is left on would go on playing beside the tests that come after. */
    @After fun hangUp() = tell(call("idle"))

    /** Tells the app something and waits until it was taken. */
    private fun tell(update: String) {
        door.tell(update)
        door.tell("""{"area":"server","t":"frame","server":"${Water.URL}","frame":{"t":"notify","scope":"mark","level":"${++marks}"}}""")
        val until = System.currentTimeMillis() + 5000
        while (app.core.server(Water.URL)?.prefs?.get("mark") != "$marks") {
            check(System.currentTimeMillis() < until) { "not taken: $update" }
            shadowOf(android.os.Looper.getMainLooper()).idle()
            Thread.sleep(2)
        }
        shadowOf(android.os.Looper.getMainLooper()).idle()
    }
    private var marks = 0

    private fun sent(area: String, t: String): List<JsonObject> =
        synchronized(door.sent) { door.sent.map { WireJson.parseToJsonElement(it).jsonObject } }.filter { it.s("area") == area && it.s("t") == t }
    private fun asked(t: String) = sent("server", "ask").map { it.getValue("request").jsonObject }.filter { it.s("t") == t }
    private fun JsonObject.s(key: String) = (this[key] as? kotlinx.serialization.json.JsonPrimitive)?.content

    private fun shot(name: String) {
        compose.waitForIdle()
        compose.onRoot().captureRoboImage("screenshots/$name.png")
    }

    /** A press as it is made, wherever it is scrolled to. */
    private fun press(text: String) = compose.onNodeWithText(text).performClick()
    private fun field(name: String) = compose.onNode(hasSetTextAction() and hasContentDescription(name))
    private fun confirm() = compose.onAllNodesWithText("Delete").let { it[it.fetchSemanticsNodes().size - 1] }.performClick()

    private val mine = listOf(OwnSound("a1", "Kettle", "#44689c"), OwnSound("a2", "Door", "#a14a78"))

    @Test fun aPressPlaysIntoTheCallAndStops() {
        open(board(), voice(), call(), own = mine)
        compose.onNodeWithText("Plays to everyone in Lounge").assertExists()
        shot("soundboard")
        press("Fog horn")
        val play = sent("sounds", "play").single()
        assertEquals(Water.URL, play.s("server"))
        assertEquals(file(1), play.s("file"))
        assertEquals("0.6", play.s("volume"))
        tell("""{"area":"sounds","t":"playing","key":"${play.s("key")}"}""")
        compose.waitForIdle()
        compose.onNodeWithText("Playing: Fog horn").assertExists()
        compose.onNodeWithText("Fog horn").assertIsSelected()
        shot("soundboard-playing")
        press("Stop")
        assertEquals(1, sent("sounds", "stop").size)
        tell("""{"area":"sounds","t":"playing","key":null}""")
        compose.waitForIdle()
        compose.onNodeWithText("Playing: Fog horn").assertDoesNotExist()

        press("Kettle")
        assertEquals(app.sounds.path(mine[0]), sent("sounds", "play").last().s("path"))
        tell("""{"area":"sounds","t":"failed","key":"x"}""")
        assertEquals("voice.soundboard.failed", app.nav.remark)
    }

    @Test fun outsideACallNothingPlays() {
        open(board(), own = mine, theme = "moss-light")
        compose.onNodeWithText("Join a voice channel here", substring = true).assertExists()
        compose.onNodeWithText("Fog horn").assertIsNotEnabled()
        compose.onNodeWithText("Kettle").assertIsNotEnabled()
        shot("soundboard-light")
        tell(voice())
        tell(call("connecting"))
        compose.waitForIdle()
        compose.onNodeWithText("Fog horn").assertIsNotEnabled()
        tell(call())
        compose.waitForIdle()
        compose.onNodeWithText("Fog horn").assertIsEnabled()
    }

    @Test fun withoutAMicrophoneNothingWouldBeSent() {
        open(board(), voice(), call(), microphone = false)
        compose.onNodeWithText("The microphone is not allowed", substring = true).assertExists()
        compose.onNodeWithText("Fog horn").assertIsNotEnabled()
    }

    @Test fun oneWhoIsSilencedIsToldAndWhatPlaysStops() {
        open(board(), voice(), call())
        tell("""{"area":"sounds","t":"playing","key":"${Water.URL} ${file(1)}"}""")
        assertEquals(0, sent("sounds", "stop").size)
        tell(voice(""","gagged":true"""))
        assertEquals(1, sent("sounds", "stop").size)
        compose.waitForIdle()
        compose.onNodeWithText("Nobody hears you here right now", substring = true).assertExists()
        compose.onNodeWithText("Fog horn").assertIsNotEnabled()
        // The same with the end of the call.
        tell(voice())
        tell("""{"area":"sounds","t":"playing","key":null}""")
        tell("""{"area":"sounds","t":"playing","key":"${Water.URL} ${file(1)}"}""")
        assertEquals(1, sent("sounds", "stop").size)
        tell(call("idle"))
        assertEquals(2, sent("sounds", "stop").size)
    }

    @Test fun theVolumeIsKeptAndReachesWhatPlays() {
        open(board(), voice(), call())
        compose.onNodeWithContentDescription("Soundboard volume").performSemanticsAction(SemanticsActions.SetProgress) { it(0.25f) }
        assertEquals(0.25f, app.store.settings.value.soundVolume)
        assertEquals("0.25", sent("sounds", "volume").last().s("volume"))
        compose.onNodeWithContentDescription("Soundboard volume").performTouchInput {
            down(center); moveTo(centerRight); up()
        }
        assertEquals(1f, app.store.settings.value.soundVolume)
        assertEquals("1.0", sent("sounds", "volume").last().s("volume"))
        press("Gull")
        assertEquals("1.0", sent("sounds", "play").single().s("volume"))
    }

    @Test fun searchingLeavesWhatIsLookedFor() {
        open(board(), voice(), call(), own = mine)
        field("Find a sound").performTextInput("bell")
        compose.onNodeWithText("Bell buoy at the harbour mouth").assertExists()
        compose.onNodeWithText("Fog horn").assertDoesNotExist()
        compose.onNodeWithText("Kettle").assertDoesNotExist()
    }

    @Test fun anAdminChangesASoundOfTheServer() {
        open(board(), voice(), call())
        press("Edit")
        press("Fog horn")
        assertEquals("a press opens it now", 0, sent("sounds", "play").size)
        compose.onNodeWithText("Save").assertIsNotEnabled()
        shot("soundboard-editor")
        field("Name").performTextReplacement(" ")
        compose.onNodeWithText("A name needs at least one character.").assertExists()
        compose.onNodeWithText("Save").assertIsNotEnabled()
        field("Name").performTextReplacement("Fog\u0007 horn  2")
        compose.onNodeWithContentDescription("#44689c").performClick()
        press("Admins")
        compose.onNodeWithText("Save").performScrollTo().performClick()
        val update = asked("sound_update").single()
        assertEquals(listOf("s1", "Fog horn 2", "#44689c", "admin"), listOf("id", "name", "color", "role").map { update.s(it) })

        // A long press is the way in too; deleting asks first.
        compose.onNodeWithText("Applause").assertIsEnabled()
        press("Done")
        compose.onNodeWithText("Applause").performTouchInput { longClick() }
        compose.onNodeWithText("Delete").performScrollTo().performClick()
        compose.waitForIdle()
        compose.onNodeWithText("Delete this sound for everyone?").assertExists()
        assertEquals(0, asked("sound_delete").size)
        confirm()
        assertEquals("s2", asked("sound_delete").single().s("id"))
        assertEquals("${Water.URL} ${file(2)}", sent("sounds", "forget").single().s("key"))
    }

    @Test fun aSoundIsAddedFromAFile() {
        open(board(), voice(), call())
        val data = byteArrayOf(1, 2, 3, 4)
        choose("Ship\u202E's  bell.final.ogg", "audio/ogg", data)
        compose.onNodeWithContentDescription("Add a server sound").performScrollTo().performClick()
        compose.waitUntil(5000) { idle(); asked("sound_add").isNotEmpty() }
        val add = asked("sound_add").single()
        // A direction mark is nothing a server takes in a name.
        assertEquals(listOf("Sound", "#6b6257", "member"), listOf("name", "color", "role").map { add.s(it) })
        assertEquals(data.toList(), Base64.decode(add.s("data"), Base64.DEFAULT).toList())
        // What the server says to it is shown.
        tell("""{"area":"server","t":"frame","server":"${Water.URL}","frame":{"t":"error","code":"bad_request","message":"The soundboard is full (48 sounds)."}}""")
        compose.waitForIdle()
        compose.onNodeWithText("The soundboard is full (48 sounds).").assertExists()

        choose("long.wav", "audio/wav", ByteArray(256 * 1024 + 1))
        compose.onNodeWithContentDescription("Add a server sound").performScrollTo().performClick()
        compose.waitUntil(5000) { idle(); compose.onAllNodesWithText("A sound on the server may be at most 256 KB.").fetchSemanticsNodes().isNotEmpty() }
        assertEquals(1, asked("sound_add").size)
    }

    @Test fun onesOwnSoundsStayOnThePhone() {
        open(board(), voice(), call())
        choose("Kettle.mp3", "audio/mpeg", byteArrayOf(7, 8))
        val add = compose.onNodeWithContentDescription("Add a sound of mine")
        add.performClick()
        compose.waitUntil(5000) { idle(); app.sounds.list.value.isNotEmpty() }
        val kettle = app.sounds.list.value.single()
        assertEquals("Kettle" to "#b4553d", kettle.name to kettle.color)
        assertEquals(listOf<Byte>(7, 8), java.io.File(app.sounds.path(kettle)).readBytes().toList())
        assertEquals("nothing goes to the server", 0, asked("sound_add").size)
        choose("letter.pdf", "application/pdf", byteArrayOf(1))
        add.performClick()
        compose.waitUntil(5000) { idle(); compose.onAllNodesWithText("A sound is an audio file.").fetchSemanticsNodes().isNotEmpty() }
        choose("day.flac", "audio/flac", ByteArray(OwnSounds.MAX_BYTES + 1))
        add.performClick()
        compose.waitUntil(5000) { idle(); compose.onAllNodesWithText("The sound is too large: at most 5 MB.").fetchSemanticsNodes().isNotEmpty() }
        assertEquals(1, app.sounds.list.value.size)

        // It is there again for the next start, and gone when it was deleted.
        val dir = ApplicationProvider.getApplicationContext<android.app.Application>().filesDir.resolve("sounds")
        assertEquals(listOf(kettle), OwnSounds(dir).list.value)
        compose.onNodeWithText("Kettle").performTouchInput { longClick() }
        compose.onNodeWithText("Delete").performScrollTo().performClick()
        compose.waitForIdle()
        confirm()
        compose.waitUntil(5000) { idle(); app.sounds.list.value.isEmpty() }
        assertEquals(emptyList<OwnSound>(), OwnSounds(dir).list.value)
        compose.waitUntil(5000) { idle(); !java.io.File(app.sounds.path(kettle)).exists() }
        assertEquals(app.sounds.path(kettle), sent("sounds", "forget").single().s("key"))
    }

    @Test fun whoMayNotAddIsOfferedNothingToAdd() {
        val member = Water.member(Water.gus, "Gus", "member")
        open(board(listOf(sounds[0])), Water.state(me = member))
        compose.onNodeWithContentDescription("Add a server sound").assertDoesNotExist()
        compose.onNodeWithContentDescription("Add a sound of mine").assertDoesNotExist()
        compose.onNodeWithText("Your role keeps no sounds of its own on this server.").assertExists()
        compose.onNodeWithText("Edit").assertDoesNotExist()
        compose.onNodeWithText("Fog horn").assertIsNotEnabled()
        shot("soundboard-member")
    }

    @Test fun theOwnerSaysHowManyEachRoleKeeps() {
        open(board(), Water.state(me = Water.member(Water.gus, "Gus", "owner")), own = mine)
        press("Edit")
        field("Members").performScrollTo().performTextReplacement("99x")
        shot("soundboard-slots")
        compose.onNodeWithText("Save").performScrollTo().performClick()
        val slots = asked("sound_slots").single()
        assertEquals(listOf("64", "4", "8"), listOf("member", "mod", "admin").map { slots.s(it) })
    }

    @Test fun aColourAndANameAreHeldToWhatTheyMayBe() {
        assertNull(hexColour("url(x)"))
        assertNull(hexColour("#12345"))
        assertNull(hexColour(null))
        assertEquals(androidx.compose.ui.graphics.Color.White, inkOn(hexColour("#44689c")!!))
        assertFalse(inkOn(hexColour("#F2E6C8")!!) == androidx.compose.ui.graphics.Color.White)
        // Words are loaded with the app.
        open(board())
        assertEquals("Ship bell", soundName("Ship\n bell.ogg", 32))
        assertEquals("Sound", soundName(".ogg", 32))
        assertEquals("Sound", soundName("", 32))
        assertEquals("⛵⛵", soundName("⛵⛵⛵.mp3", 2))
        assertTrue(soundName("🎺🎺🎺", 2) == "🎺🎺")
    }

    private fun idle() = shadowOf(android.os.Looper.getMainLooper()).idle()
}
