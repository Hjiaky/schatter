package de.schatter.android

import android.app.Application
import android.os.Looper
import androidx.compose.foundation.background
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.padding
import androidx.compose.runtime.mutableStateOf
import androidx.compose.ui.Modifier
import androidx.compose.ui.semantics.SemanticsActions
import androidx.compose.ui.test.assertIsDisplayed
import androidx.compose.ui.test.junit4.v2.createComposeRule
import androidx.compose.ui.test.onNodeWithContentDescription
import androidx.compose.ui.test.onNodeWithText
import androidx.compose.ui.test.onRoot
import androidx.compose.ui.test.performClick
import androidx.compose.ui.test.performSemanticsAction
import androidx.test.core.app.ApplicationProvider
import com.github.takahirom.roborazzi.captureRoboImage
import de.schatter.android.ui.Words
import de.schatter.android.ui.files.Player
import de.schatter.android.ui.theme.*
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Before
import org.junit.Rule
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.RobolectricTestRunner
import org.robolectric.Shadows.shadowOf
import org.robolectric.annotation.Config
import org.robolectric.annotation.GraphicsMode
import org.robolectric.shadows.ShadowMediaPlayer
import org.robolectric.shadows.util.DataSource
import java.io.File
import java.io.IOException

/** The player of a sound or film. The phone's own is stood in for: what it decodes is not tried here. */
@RunWith(RobolectricTestRunner::class)
@GraphicsMode(GraphicsMode.Mode.NATIVE)
@Config(sdk = [36], qualifiers = "w411dp-h891dp-xhdpi", application = Application::class)
class PlayerTest {
    @get:Rule val compose = createComposeRule()

    private val context = ApplicationProvider.getApplicationContext<Application>()
    private val made = mutableListOf<android.media.MediaPlayer>()
    private var broken = 0

    @Before
    fun start() {
        Words.load(context.assets)
        ShadowMediaPlayer.setCreateListener { player, _ -> made += player }
    }

    private fun file(name: String, length: Int): File = File(context.cacheDir, name).also {
        ShadowMediaPlayer.addMediaInfo(DataSource.toDataSource(it.path), ShadowMediaPlayer.MediaInfo(length, 0))
    }

    @Test
    fun oneIsHeardAtATime() {
        val song = file("song", 187_000)
        val film = file("film", 65_000)
        val shown = mutableStateOf(listOf(song))
        compose.setContent {
            SchatterTheme("moss-dark") {
                Column(Modifier.fillMaxSize().background(look.surface).padding(S4), Arrangement.spacedBy(S4)) {
                    for (f in shown.value) Player(f, f.name, film = f == film) { broken++ }
                }
            }
        }
        compose.waitForIdle()
        shadowOf(Looper.getMainLooper()).idle()
        // It plays as soon as it is there.
        compose.onNodeWithContentDescription("Pause song").assertIsDisplayed()
        assertTrue(made[0].isPlaying)
        compose.onNodeWithText("0:00 / 3:07", substring = true).assertIsDisplayed()

        shown.value = listOf(song, film)
        compose.waitForIdle()
        shadowOf(Looper.getMainLooper()).idle()
        compose.waitForIdle()
        assertTrue(made[1].isPlaying)
        assertFalse(made[0].isPlaying)
        compose.onNodeWithContentDescription("song, 0:00").performSemanticsAction(SemanticsActions.SetProgress) { it(90f) }
        compose.waitForIdle()
        compose.onNodeWithText("1:30 / 3:07").assertIsDisplayed()
        compose.onRoot().captureRoboImage("screenshots/player.png")
        compose.onNodeWithContentDescription("Play song").performClick()
        compose.waitForIdle()
        assertTrue(made[0].isPlaying)
        assertFalse(made[1].isPlaying)

        // Off the screen, off the ear.
        shown.value = emptyList()
        compose.waitForIdle()
        assertEquals(ShadowMediaPlayer.State.END, shadowOf(made[0]).state)
        assertEquals(0, broken)
    }

    @Test
    fun whatCannotBePlayedIsSaid() {
        val bad = File(context.cacheDir, "bad")
        ShadowMediaPlayer.addException(DataSource.toDataSource(bad.path), IOException("no"))
        compose.setContent { SchatterTheme("moss-dark") { Player(bad, "bad", film = true) { broken++ } } }
        compose.waitForIdle()
        assertEquals(1, broken)
    }
}
