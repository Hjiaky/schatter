package de.schatter.android

import android.content.pm.ActivityInfo
import androidx.activity.ComponentActivity
import androidx.compose.foundation.Canvas
import androidx.compose.runtime.Composable
import androidx.compose.runtime.CompositionLocalProvider
import androidx.compose.runtime.DisposableEffect
import androidx.compose.ui.Modifier
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.geometry.Size
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.semantics.SemanticsActions
import androidx.compose.ui.test.junit4.v2.createAndroidComposeRule
import androidx.compose.ui.test.onNodeWithContentDescription
import androidx.compose.ui.test.onNodeWithText
import androidx.compose.ui.test.onRoot
import androidx.compose.ui.test.performClick
import androidx.compose.ui.test.performSemanticsAction
import androidx.compose.ui.test.performTouchInput
import androidx.compose.ui.test.click
import com.github.takahirom.roborazzi.captureRoboImage
import de.schatter.android.platform.ScreenDecoder
import de.schatter.android.ui.Place
import de.schatter.android.ui.Root
import de.schatter.android.ui.voice.LocalPane
import de.schatter.android.ui.voice.LocalPictures
import de.schatter.android.ui.voice.Lens
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Rule
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.RobolectricTestRunner
import org.robolectric.annotation.Config
import org.robolectric.annotation.GraphicsMode

/** The page of a watched screen, with pictures that a decoder of a test takes. */
@RunWith(RobolectricTestRunner::class)
@GraphicsMode(GraphicsMode.Mode.NATIVE)
@Config(sdk = [36], qualifiers = "w411dp-h891dp-xhdpi", application = android.app.Application::class)
class ScreenTest {
    @get:Rule(order = Apps.FIRST) val apps = Apps()
    @get:Rule val compose = createAndroidComposeRule<ComponentActivity>()

    private val door = ScriptDoor()
    private val given = Given()
    private lateinit var app: AppState

    private fun sharing(vararg who: Pair<String, String>, watchers: List<String> = listOf(Water.gus)) =
        who.joinToString(",", "[", "]") { (user, more) ->
            """{"user":"$user","channel":"${Water.LOUNGE}","screen":true,"viewers":${watchers.map { "\"$it\"" }}$more}"""
        }

    private fun call(watching: List<String>, status: String = "connected") =
        """{"area":"voice","t":"call","status":"$status","server":"${Water.URL}","channel":"${Water.LOUNGE}","muted":false,"deafened":false,"watching":${watching.map { "\"$it\"" }}}"""

    private val title = ""","title":"Chart plotter – North Sea""""

    private fun open(voice: String = sharing(Water.olivia to title), watching: List<String> = listOf(Water.olivia), theme: String = "moss-dark") {
        app = Water.app(compose.activity, door)
        app.store.set { it.copy(theme = theme) }
        door.tell(Water.state(voice))
        door.tell(call(watching))
        compose.waitUntil(5000) { app.core.call.value.on }
        app.nav.to(Place.Screen(Water.olivia))
        compose.setContent {
            CompositionLocalProvider(LocalPictures provides given, LocalPane provides { d, m -> FakePane(d, m) }) { Root(app) }
        }
        compose.waitForIdle()
    }

    private fun picture(width: Int = 1920, height: Int = 1080, user: String = Water.olivia) {
        given.add(Coded.vp8(width, height), user = user)
        compose.waitUntil(5000) { given.left == 0 }
        // The thread that decodes says so a moment later.
        Thread.sleep(100)
        compose.waitForIdle()
    }

    private fun shot(name: String) = compose.onRoot().captureRoboImage("screenshots/screen-$name.png")
    private fun sent(t: String) = door.sent.filter { """"t":"$t"""" in it }
    private val stop get() = compose.onNodeWithContentDescription("Stop watching the screen of Olivia")
    private val open get() = app.nav.pages.isNotEmpty()
    private fun rest() { compose.mainClock.advanceTimeBy(4000); compose.waitForIdle() }

    // -------------------------------------------------------------------------------- how it looks

    @Test fun waiting() { open(); shot("waiting") }

    @Test fun upright() {
        open(sharing(Water.olivia to title, Water.mei to "", watchers = listOf(Water.gus, Water.mei, Water.jonas)))
        picture()
        shot("upright")
        compose.onNodeWithContentDescription("Watching: Gus, Mei, Jonas").performClick()
        shot("upright-viewers")
        compose.onNodeWithText("Fill").performClick()
        rest()
        shot("upright-fill")
    }

    @Config(qualifiers = "w891dp-h411dp-land-xhdpi")
    @Test fun lying() {
        open(sharing(Water.olivia to title, Water.mei to ""), theme = "moss-light")
        picture()
        shot("lying")
        rest()
        shot("lying-rest")
    }

    @Test fun tall() { open(); picture(1080, 1920); shot("tall") }

    @Test fun broken() {
        FakePane.machines = { FakeMachines().apply { onOpen = { error("no codec") } } }
        open()
        repeat(4) { picture() }
        compose.onNodeWithText("This phone cannot show the picture.").assertExists()
        shot("broken")
        FakePane.machines = ::FakeMachines
        compose.onNodeWithText("Try again").performClick()
        compose.waitForIdle()
        compose.onNodeWithText("This phone cannot show the picture.").assertDoesNotExist()
    }

    private fun size(user: String, choice: String = "auto", why: String? = null) =
        """{"area":"voice","t":"size","user":"$user","several":true,"choice":"$choice"${why?.let { ""","why":"$it"""" }.orEmpty()}}"""

    /** Where it comes in several sizes one can choose, and is told why it is the small one. */
    @Test fun itsSizeIsChosen() {
        open()
        picture()
        val choice = "Size of the picture of Olivia"
        compose.onNodeWithContentDescription(choice).assertDoesNotExist()
        assertTrue(sent("placed").last().let { """"user":"${Water.olivia}"""" in it && """"height":4""" in it })
        door.tell(size(Water.olivia, why = "line"))
        compose.waitUntil(5000) { app.core.sizes.value.isNotEmpty() }
        compose.waitForIdle()
        compose.onNodeWithContentDescription("Your connection does not carry the large picture", substring = true).assertExists()
        door.tell(size(Water.olivia, "small", why = "large"))
        compose.waitUntil(5000) { app.core.sizes.value.values.any { it.why == "large" } }
        compose.waitForIdle()
        compose.onNodeWithText("Only the large picture for now").assertExists()
        shot("size-large")
        compose.onNodeWithContentDescription(choice).performClick()
        shot("size")
        compose.onNodeWithText("Always large").performClick()
        assertTrue(""""choice":"large"""" in sent("size").single())
        compose.onNodeWithText("Always large").assertDoesNotExist()
        // What is not watched any more has none.
        door.tell(call(emptyList()))
        compose.waitUntil(5000) { app.core.sizes.value.isEmpty() }
    }

    @Test fun itsSizeInGerman() {
        open(theme = "moss-light")
        app.store.set { it.copy(language = "de") }
        picture()
        door.tell(size(Water.olivia, why = "sender"))
        compose.waitUntil(5000) { app.core.sizes.value.isNotEmpty() }
        compose.waitForIdle()
        compose.onNodeWithContentDescription("Größe des Bildes von Olivia").performClick()
        shot("size-de")
    }

    @Test fun reconnecting() {
        open()
        picture()
        door.tell(call(emptyList(), "reconnecting"))
        door.tell(Water.state())
        compose.waitUntil(5000) { app.core.call.value.watching.isEmpty() }
        rest()
        shot("reconnecting")
        assertTrue(open)
    }

    @Test fun crowded() {
        val many = (1..300).map { "%064x".format(it) }
        open(sharing(Water.olivia to ""","title":"${"W".repeat(64)}"""", Water.mei to "", Water.tide to "", many[0] to "", watchers = many), theme = "moss-light")
        picture()
        compose.onNodeWithText("300").performClick()
        shot("crowded")
    }

    // -------------------------------------------------------------------------------- how it behaves

    @Test fun openingWatchesAndLeavingStops() {
        open(watching = emptyList())
        assertEquals(1, sent("watch").size)
        assertTrue(""""user":"${Water.olivia}","on":true""" in sent("watch").single())
        stop.performClick()
        compose.waitForIdle()
        assertTrue(""""user":"${Water.olivia}","on":false""" in sent("watch").last())
        assertFalse(open)
    }

    @Test fun itEndsWithTheShare() {
        open()
        picture()
        door.tell(Water.state())
        compose.waitUntil(5000) { !open }
        assertTrue(sent("watch").isEmpty())
    }

    @Test fun itEndsWithTheCall() {
        open()
        door.tell("""{"area":"voice","t":"call","status":"idle","server":"","channel":"","muted":false,"deafened":false,"watching":[]}""")
        compose.waitUntil(5000) { !open }
    }

    @Test fun itEndsWhenItIsNotWatchedAnyMore() {
        open()
        door.tell(call(emptyList()))
        compose.waitUntil(5000) { app.core.call.value.watching.isEmpty() }
        rest()
        assertFalse(open)
    }

    @Test fun anotherShareTakesItsPlace() {
        open(sharing(Water.olivia to "", Water.mei to ""))
        picture()
        compose.onNodeWithContentDescription("Watch the screen of Mei").performClick()
        compose.waitForIdle()
        assertEquals(listOf(Water.olivia to false, Water.mei to true), sent("watch").map { (if (Water.mei in it) Water.mei else Water.olivia) to (""""on":true""" in it) })
        door.tell(call(listOf(Water.mei)))
        picture(1280, 720, Water.mei)
        assertTrue(open)
        compose.onNodeWithContentDescription("Stop watching the screen of Mei").assertExists()
    }

    @Test fun aCameraIsWatchedInItsPlace() {
        val camera = "camera:${Water.mei}"
        open(sharing(Water.olivia to title, Water.mei to ""","camera":true""").replace(""""channel":"${Water.LOUNGE}","screen":true,"viewers":["${Water.gus}"],"camera"""", """"channel":"${Water.LOUNGE}","camera""""))
        picture()
        compose.onNodeWithContentDescription("Watch the camera of Mei").performClick()
        compose.waitForIdle()
        assertEquals(listOf(Water.olivia to false, camera to true), sent("watch").map { (if (camera in it) camera else Water.olivia) to (""""on":true""" in it) })
        door.tell(call(listOf(camera)))
        val volumes = sent("volume").size
        picture(1280, 720, camera)
        compose.onNodeWithContentDescription("Stop watching the camera of Mei").assertExists()
        shot("camera")
        // It has no sound of its own to be set, and who watches is for Mei.
        compose.onNodeWithContentDescription("Mute the screen of Mei").assertDoesNotExist()
        compose.onNodeWithContentDescription("Watching", substring = true).assertDoesNotExist()
        assertEquals(volumes, sent("volume").size)
        // Off, it is over.
        door.tell(Water.state(sharing(Water.olivia to "")))
        compose.waitUntil(5000) { !open }
    }

    @Test fun itsSoundIsAsLoudAsItWasSet() {
        open()
        assertTrue(""""screen":true,"gain":1.0""" in sent("volume").last())
        compose.onNodeWithContentDescription("Volume of the screen of Olivia: 100 %").performSemanticsAction(SemanticsActions.SetProgress) { it(1.52f) }
        compose.waitForIdle()
        assertTrue(""""gain":1.5""" in sent("volume").last())
        assertEquals(1.5f, app.store.settings.value.screenVolumes[Water.olivia])
        compose.onNodeWithContentDescription("Mute the screen of Olivia").performClick()
        compose.waitForIdle()
        assertTrue(""""gain":0.0""" in sent("volume").last())
        assertEquals(1.5f, app.store.settings.value.screenVolumes[Water.olivia])
    }

    @Test fun theControlsComeAndGo() {
        open()
        rest()
        // While there is nothing to see they stay.
        stop.assertExists()
        picture()
        rest()
        stop.assertDoesNotExist()
        compose.onRoot().performTouchInput { click(center) }
        rest300()
        stop.assertExists()
        rest()
        stop.assertDoesNotExist()
    }

    private fun rest300() { compose.mainClock.advanceTimeBy(600); compose.waitForIdle() }

    @Test fun theWholeScreenIsTurnedAndGivenBack() {
        open()
        picture()
        assertTrue(compose.activity.window.decorView.let { v -> generateSequence(listOf(v)) { l -> l.flatMap { (it as? android.view.ViewGroup)?.let { g -> (0 until g.childCount).map(g::getChildAt) }.orEmpty() }.ifEmpty { null } }.flatten().any { it.keepScreenOn } })
        compose.onNodeWithContentDescription("Full screen").performClick()
        compose.waitForIdle()
        assertEquals(ActivityInfo.SCREEN_ORIENTATION_SENSOR_LANDSCAPE, compose.activity.requestedOrientation)
        compose.runOnUiThread { compose.activity.onBackPressedDispatcher.onBackPressed() }
        compose.waitForIdle()
        assertTrue(open)
        assertEquals(ActivityInfo.SCREEN_ORIENTATION_UNSPECIFIED, compose.activity.requestedOrientation)
        compose.runOnUiThread { compose.activity.onBackPressedDispatcher.onBackPressed() }
        compose.waitForIdle()
        assertFalse(open)
    }

    @Test fun aPictureStaysWithinItsEdges() {
        val box = Size(1000f, 2000f)
        val fitted = Lens.fitted(box, Size(1920f, 1080f))
        assertEquals(1000f, fitted.width, 0.1f)
        assertEquals(562.5f, fitted.height, 0.1f)
        // Whole, it cannot be moved.
        val whole = Lens().pinched(box, fitted, Offset.Zero, Offset(300f, -80f), 1f)
        assertEquals(1f, whole.zoom)
        assertEquals(0f, whole.x, 0f)
        assertEquals(0f, whole.y, 0f)
        // Filling the screen, sideways as far as it goes.
        val filled = Lens(fill = true).pinched(box, fitted, Offset.Zero, Offset(99999f, 50f), 1f)
        assertEquals((1000f * 2000f / 562.5f - 1000f) / 2, filled.x, 0.1f)
        assertEquals(0f, filled.y, 0.1f)
        // What lies between the fingers stays there.
        val near = Lens().pinched(box, fitted, Offset(200f, 0f), Offset.Zero, 2f)
        assertEquals(-200f, near.x, 0.1f)
        assertEquals(Lens.MAX_ZOOM, near.pinched(box, fitted, Offset.Zero, Offset.Zero, 1000f).zoom)
        assertEquals(1f, near.pinched(box, fitted, Offset.Zero, Offset.Zero, 0f).zoom)
        assertEquals(2f, near.pinched(box, fitted, Offset.Zero, Offset.Zero, Float.NaN).zoom)
    }
}

/** A desk to look at, where a phone's decoder would draw. */
@Composable
private fun FakePane(decoder: ScreenDecoder, modifier: Modifier) {
    DisposableEffect(decoder) { decoder.attach(FakePane.machines()); onDispose { decoder.detach() } }
    Canvas(modifier) {
        drawRect(Color(0xFF20303A))
        val u = size.width / 32
        drawRect(Color(0xFFF2F2EE), Offset(u, u), Size(18 * u, 13 * u))
        repeat(9) { drawRect(Color(0xFF8A9096), Offset(2 * u, (2.5f + it * 1.2f) * u), Size((8 + it * 5 % 8) * u, 0.5f * u)) }
        drawRect(Color(0xFF5B8C5A), Offset(20 * u, u), Size(11 * u, 8 * u))
        drawCircle(Color(0xFFE0B040), 2 * u, Offset(27 * u, 13 * u))
    }
}

private object FakePane { var machines: () -> FakeMachines = ::FakeMachines }
