package de.schatter.android

import android.app.Activity
import android.app.Application
import android.content.ClipboardManager
import android.content.Intent
import android.net.Uri
import android.provider.Settings.Global
import androidx.activity.ComponentActivity
import androidx.compose.runtime.Composable
import androidx.compose.ui.semantics.SemanticsActions
import androidx.compose.ui.test.assertIsNotEnabled
import androidx.compose.ui.test.hasContentDescription
import androidx.compose.ui.test.hasSetTextAction
import androidx.compose.ui.test.junit4.StateRestorationTester
import androidx.compose.ui.test.junit4.v2.createAndroidComposeRule
import androidx.compose.ui.test.onAllNodesWithText
import androidx.compose.ui.test.onLast
import androidx.compose.ui.test.onNodeWithContentDescription
import androidx.compose.ui.test.onNodeWithText
import androidx.compose.ui.test.performClick
import androidx.compose.ui.test.performScrollTo
import androidx.compose.ui.test.performSemanticsAction
import androidx.compose.ui.test.performTextReplacement
import de.schatter.android.core.InFile
import de.schatter.android.core.WireJson
import de.schatter.android.core.text
import de.schatter.android.ui.Place
import de.schatter.android.ui.Root
import de.schatter.android.ui.theme.LocalCalm
import de.schatter.android.ui.theme.SchatterTheme
import kotlinx.serialization.json.jsonObject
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
import org.robolectric.shadows.ShadowLog
import java.io.ByteArrayInputStream
import java.io.ByteArrayOutputStream

/** The pages of the settings, used as a person uses them. */
@RunWith(RobolectricTestRunner::class)
@Config(sdk = [36], qualifiers = "w411dp-h891dp-xhdpi", application = Application::class)
class SettingsPagesTest {
    @get:Rule(order = Apps.FIRST) val apps = Apps()
    @get:Rule val compose = createAndroidComposeRule<ComponentActivity>()
    private val door = ScriptDoor()
    private val app by lazy { Water.app(compose.activity, door) }
    private val place = Uri.parse("content://files/picked")

    private fun show(tab: String) {
        app.store.set { it.copy(language = "en") }
        app.nav.to(Place.Settings(tab))
        compose.setContent { Root(app) }
    }

    private fun press(text: String) = compose.onNodeWithText(text).performScrollTo().performClick()

    /** Answers what the system was asked for with [uri]. */
    private fun pick(uri: Uri?): Intent {
        compose.waitForIdle()
        val asked = shadowOf(compose.activity).nextStartedActivityForResult
        compose.runOnUiThread { shadowOf(compose.activity).receiveResult(asked.intent, if (uri == null) Activity.RESULT_CANCELED else Activity.RESULT_OK, Intent().setData(uri)) }
        return asked.intent
    }

    private fun waitFor(text: String) = compose.waitUntil(5000) { compose.onAllNodes(androidx.compose.ui.test.hasText(text, substring = true)).fetchSemanticsNodes().isNotEmpty() }

    @Test
    fun anIdentityGoesIntoTheFileThatWasChosenAndNowhereElse() {
        show("profile")
        val file = ByteArrayOutputStream()
        shadowOf(compose.activity.contentResolver).registerOutputStream(place, file)
        press("Export to a file")
        // Asked first, with what the file means, and for a password unless none is wanted.
        compose.onNodeWithText("Whoever has this file can be you on every server.", substring = true).assertExists()
        assertEquals(0, file.size())
        press("Protect the file with a password (recommended)")
        compose.onNodeWithText("Choose a place").performClick()
        waitForAsked()
        val own = app.identities.value.first()
        assertEquals("schatter-${own.id.take(8)}.schatter-identity", pick(place).getStringExtra(Intent.EXTRA_TITLE))
        waitFor("Exported.")
        assertEquals(own, (app.core.importIdentity(file.toString()).getOrThrow() as InFile.Open).own)
        assertNull(compose.activity.getSystemService(ClipboardManager::class.java).primaryClip)
        assertFalse(ShadowLog.getLogs().any { it.msg.orEmpty().contains(own.secret) })
        // Copied is the half that others may see.
        press("Copy")
        assertEquals(own.id, compose.activity.getSystemService(ClipboardManager::class.java).primaryClip!!.getItemAt(0).text.toString())
    }

    @Test
    fun anIdentityFromAFileIsAskedAboutAndKeptBesideTheOther() {
        show("profile")
        val other = app.core.newIdentity("Olivia at sea").getOrThrow()
        shadowOf(compose.activity.contentResolver).registerInputStream(place, ByteArrayInputStream(app.core.exportIdentity(other)!!.toByteArray()))
        press("Import from a file")
        pick(place)
        waitFor("Keep the identity “Olivia at sea”?")
        assertEquals(1, app.identities.value.size)
        compose.onNodeWithText("Keep it").performClick()
        compose.waitForIdle()
        assertEquals(other, app.identities.value.last())
        // Its page: it goes to the server, and is forgotten again after a question.
        press("Olivia at sea")
        compose.onAllNodesWithText("Still Water").onLast().performScrollTo().performClick()
        assertEquals(other.id, app.goesTo(Water.URL)?.id)
        press("Forget this identity")
        compose.onNodeWithText("Remove").performClick()
        compose.waitForIdle()
        assertEquals(1, app.identities.value.size)
        assertEquals(listOf<Place>(Place.Settings("profile")), app.nav.pages)
    }

    private fun secret(label: String, text: String) = compose.onNode(hasSetTextAction() and hasContentDescription(label)).performTextReplacement(text)

    /** The key of a password is worked out on another thread; then the system is asked for a place. */
    private fun waitForAsked() = compose.waitUntil(20_000) { app.nav.sheets.isEmpty() }

    @Test
    fun aFileGoesOutUnderAPasswordAndComesInWithIt() {
        show("profile")
        val own = app.identities.value.first()
        val file = ByteArrayOutputStream()
        shadowOf(compose.activity.contentResolver).registerOutputStream(place, file)
        press("Export to a file")
        fun go(one: String, two: String) {
            secret("Password", one)
            secret("Password again", two)
            compose.onNodeWithText("Choose a place").performClick()
        }
        go("short", "short")
        waitFor("A password needs at least 8 characters.")
        go("a password of mine", "another one")
        waitFor("The two passwords are not the same.")
        // The same letters, typed as another keyboard would.
        go("Schlüssel für mich", "Schlu\u0308ssel fu\u0308r mich")
        waitForAsked()
        pick(place)
        waitFor("Exported.")
        assertFalse(file.toString().contains(own.secret))
        assertFalse(ShadowLog.getLogs().any { it.msg.orEmpty().let { m -> own.secret in m || "Schlüssel für" in m } })

        // In again: here it is known already; the wrong password is said, and tried again.
        shadowOf(compose.activity.contentResolver).registerInputStream(place, ByteArrayInputStream(file.toByteArray()))
        press("Import from a file")
        pick(place)
        waitFor("The file with “${own.name}” is protected with a password")
        secret("Password", "not that one")
        compose.onNodeWithText("Open").performClick()
        compose.waitUntil(20_000) { compose.onAllNodesWithText("This password does not open the file.").fetchSemanticsNodes().isNotEmpty() }
        secret("Password", "Schlüssel für mich")
        compose.onNodeWithText("Open").performClick()
        waitForAsked()
        waitFor("“${own.name}” is one of your identities already.")
        assertEquals(listOf(own), app.identities.value)
    }

    @Test
    fun whatWasToGoIntoAFileIsNotKeptWithTheScreen() {
        val again = StateRestorationTester(compose)
        app.store.set { it.copy(language = "en") }
        app.nav.to(Place.Settings("profile"))
        again.setContent { Root(app) }
        val file = ByteArrayOutputStream()
        shadowOf(compose.activity.contentResolver).registerOutputStream(place, file)
        press("Export to a file")
        press("Protect the file with a password (recommended)")
        compose.onNodeWithText("Choose a place").performClick()
        waitForAsked()
        // The process ends while the system asks where, and comes back with the answer: what the
        // file was to be is gone, and nothing goes out in its place.
        again.emulateSavedInstanceStateRestore()
        pick(place)
        waitFor("Your identity could not be exported to that place.")
        assertEquals(0, file.size())
    }

    @Test
    fun aFileThatIsNoIdentityIsRefused() {
        show("profile")
        for (bad in listOf("{}", "x".repeat(70_000), "\u0000")) {
            shadowOf(compose.activity.contentResolver).registerInputStream(place, ByteArrayInputStream(bad.toByteArray()))
            press("Import from a file")
            pick(place)
            waitFor("This is not a Schatter identity file.")
        }
        press("Import from a file")
        pick(null)
        assertEquals(1, app.identities.value.size)
    }

    @Test
    fun aNameNoServerTakesCannotBeSaved() {
        show("profile")
        compose.onNodeWithText("Save").assertDoesNotExist()
        compose.onNode(hasSetTextAction() and hasContentDescription("Name")).performTextReplacement("x".repeat(33))
        compose.onNodeWithText("This name is too long: at most 32 characters.").assertExists()
        compose.onNodeWithText("Save").assertIsNotEnabled()
        compose.onNode(hasSetTextAction() and hasContentDescription("Name")).performTextReplacement(" Gustav ")
        press("Save")
        assertEquals("Gustav", app.identities.value.first().name)
        compose.onNodeWithText("Save").assertDoesNotExist()
    }

    @Test
    fun aSliderMovesForAScreenReaderToo() {
        show("voice")
        compose.onNodeWithContentDescription("Open the microphone above").performScrollTo().performSemanticsAction(SemanticsActions.SetProgress) { it(-30.4f) }
        assertEquals(-30f, app.store.settings.value.gateThreshold)
        val told = door.sent.toList().map { WireJson.parseToJsonElement(it).jsonObject }.last { it.text("t") == "gate" }
        assertEquals("-30.0", told.text("threshold"))
        press("Push to talk")
        assertEquals("ptt", app.store.settings.value.mode)
        compose.onNodeWithContentDescription("Open the microphone above").assertDoesNotExist()
    }

    @Test
    fun aLookIsChosenAndWorn() {
        show("look")
        press("Plum")
        compose.onNodeWithContentDescription("Teal").performScrollTo().performClick()
        assertEquals("plum" to 190.0, app.store.settings.value.let { it.theme to it.accent?.hue })
        compose.onNodeWithContentDescription("Colour").performScrollTo().performSemanticsAction(SemanticsActions.SetProgress) { it(300f) }
        assertEquals(300.0, app.store.settings.value.accent!!.hue, 0.0)
        press("Deutsch")
        compose.onNodeWithText("Aussehen").assertExists()
    }

    @Test
    fun initialsStandWhereFacesAreOff() {
        app.store.set { it.copy(faces = false) }
        compose.setContent { Root(app) }
        app.nav.drawer = de.schatter.android.ui.Nav.Drawer.MEMBERS
        compose.waitForIdle()
        assertTrue(compose.onAllNodes(androidx.compose.ui.test.hasText("O")).fetchSemanticsNodes().isNotEmpty())
        app.store.set { it.copy(faces = true) }
        compose.waitForIdle()
        assertTrue(compose.onAllNodes(androidx.compose.ui.test.hasText("O")).fetchSemanticsNodes().isEmpty())
    }

    @Test
    fun thePhonesOwnSwitchStopsMotion() {
        var calm = false
        @Composable fun Probe() { calm = LocalCalm.current }
        compose.setContent { SchatterTheme { Probe() } }
        compose.waitForIdle()
        assertFalse(calm)
        val resolver = compose.activity.contentResolver
        Global.putFloat(resolver, Global.ANIMATOR_DURATION_SCALE, 0f)
        resolver.notifyChange(Global.getUriFor(Global.ANIMATOR_DURATION_SCALE), null)
        compose.waitForIdle()
        assertTrue(calm)
    }

    @Test
    fun thePatchNotesOpenOneAtATime() {
        show("about")
        waitFor("0.1.14")
        compose.onNodeWithText("Rust client is there to be downloaded", substring = true).assertDoesNotExist()
        press("0.1.14")
        compose.onNodeWithText("Rust client is there to be downloaded", substring = true).assertExists()
    }
}
