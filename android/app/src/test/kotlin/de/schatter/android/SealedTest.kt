package de.schatter.android

import androidx.compose.ui.test.assertCountEquals
import androidx.compose.ui.test.junit4.v2.createComposeRule
import androidx.compose.ui.test.onAllNodesWithText
import androidx.compose.ui.test.onNodeWithText
import androidx.compose.ui.test.onRoot
import androidx.compose.ui.test.performClick
import androidx.test.core.app.ApplicationProvider
import com.github.takahirom.roborazzi.captureRoboImage
import de.schatter.android.core.Seal
import de.schatter.android.platform.wordsOf
import de.schatter.android.ui.Place
import de.schatter.android.ui.Root
import de.schatter.android.ui.Words
import de.schatter.android.ui.t
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Rule
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.RobolectricTestRunner
import org.robolectric.RuntimeEnvironment
import org.robolectric.annotation.Config
import org.robolectric.annotation.GraphicsMode

/**
 * What is said of a conversation that is sealed, of one that is not, and of what came another way
 * than the rest; the pictures are screenshots/sealed-*.png. That it is sealed is the core's doing
 * (android/rust/tests/sealed.rs).
 */
@RunWith(RobolectricTestRunner::class)
@GraphicsMode(GraphicsMode.Mode.NATIVE)
@Config(sdk = [36], qualifiers = "w411dp-h891dp-xhdpi", application = android.app.Application::class)
class SealedTest {
    @get:Rule(order = Apps.FIRST) val apps = Apps()
    @get:Rule val compose = createComposeRule()

    private fun said(seq: Int, author: String, content: String, seal: String, more: String = "") =
        Water.message(seq, author, content, ""","seal":"$seal"$more""").replace(Water.GENERAL, Water.DM)

    private val messages = listOf(
        said(11, Water.olivia, "The old way, for all to read.", "plain"),
        said(12, Water.olivia, "The spare key is under the **blue pot**.", "open"),
        said(13, Water.gus, "Which blue pot?", "open", ""","meta":"{\"re\":\"${"12".padStart(32, '0')}\"}""""),
        said(14, Water.olivia, "", "shut"),
        said(15, Water.gus, "Say that again?", "open", ""","meta":"{\"re\":\"${"14".padStart(32, '0')}\"}""""),
    )

    private fun show(theme: String, language: String, sealed: Boolean): AppState {
        val door = ScriptDoor()
        val app = Water.app(ApplicationProvider.getApplicationContext(), door)
        app.store.set { it.copy(theme = theme, language = language) }
        Words.use(app.store.settings.value.language)
        if (sealed) door.tell("""{"area":"server","t":"state","server":"${Water.URL}","sealed":["${Water.DM}"]}""")
        door.tell(Water.log(Water.DM, if (sealed) messages else messages.take(1)))
        compose.waitUntil(5000) { app.core.server(Water.URL)?.logs?.containsKey(Water.DM) == true && (Water.DM in app.core.server(Water.URL)!!.sealed) == sealed }
        app.openDm(Water.URL, Water.olivia)
        compose.setContent { Root(app) }
        compose.mainClock.advanceTimeBy(1000)
        compose.waitForIdle()
        return app
    }

    private fun here(words: String) = compose.onAllNodesWithText(words, substring = true, useUnmergedTree = true)

    @Test
    fun aSealedConversationSaysSoAndMarksWhatCameAnotherWay() {
        val app = show("moss-dark", "en", true)
        compose.onRoot().captureRoboImage("screenshots/sealed-dark.png")
        here(t("chat.sealed.on")).assertCountEquals(1)
        here(t("chat.dm.sealed")).assertCountEquals(1)
        // One of the five came in the clear, and one does not open: it, and what answers it, say so.
        here(t("chat.sealed.clear")).assertCountEquals(1)
        here(t("chat.sealed.shut")).assertCountEquals(2)
        val server = app.core.server(Water.URL)!!
        val shut = server.logs[Water.DM]!!.messages[3]
        assertEquals(Seal.SHUT, shut.seal)
        assertEquals(t("chat.sealed.shut"), server.wordsOf(shut, 200))
        // The head leads to the card, which has the key to compare.
        compose.onNodeWithText(t("chat.sealed.on"), useUnmergedTree = true).performClick()
        compose.waitForIdle()
        assertTrue(app.nav.sheets.last() is Place.Person)
        here(Water.olivia).assertCountEquals(1)
    }

    @Test
    fun oneThatIsNotSaysWhy() {
        show("moss-light", "de", false)
        compose.onRoot().captureRoboImage("screenshots/sealed-not-light-de.png")
        here(t("chat.sealed.off")).assertCountEquals(1)
        here(t("chat.sealed.offWhy", "name" to "Olivia")).assertCountEquals(1)
        here(t("chat.sealed.clear")).assertCountEquals(0)
        assertFalse(t("chat.dm.notice").isEmpty())
    }

    @Test
    fun light() {
        show("moss-light", "de", true)
        compose.onRoot().captureRoboImage("screenshots/sealed-light-de.png")
    }

    @Test
    fun large() {
        RuntimeEnvironment.setFontScale(1.6f)
        show("moss-dark", "de", true)
        compose.onRoot().captureRoboImage("screenshots/sealed-large-de.png")
    }
}
