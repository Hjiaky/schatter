package de.schatter.android

import android.Manifest
import android.app.Application
import android.graphics.Bitmap
import android.graphics.Canvas
import android.graphics.LinearGradient
import android.graphics.Paint
import android.graphics.Shader
import androidx.compose.foundation.background
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.runtime.CompositionLocalProvider
import androidx.compose.ui.Modifier
import androidx.compose.ui.test.junit4.v2.createComposeRule
import androidx.compose.ui.test.onRoot
import androidx.compose.ui.test.performTouchInput
import androidx.compose.ui.test.swipeUp
import androidx.compose.ui.unit.Density
import androidx.compose.ui.platform.LocalDensity
import androidx.test.core.app.ApplicationProvider
import com.github.takahirom.roborazzi.captureRoboImage
import de.schatter.android.core.InFile
import de.schatter.android.platform.OwnPictures
import de.schatter.android.platform.Settings
import de.schatter.android.ui.LocalApp
import de.schatter.android.ui.Place
import de.schatter.android.ui.Root
import de.schatter.android.ui.settings.VoicePage
import de.schatter.android.ui.theme.Accent
import de.schatter.android.ui.theme.SchatterTheme
import de.schatter.android.ui.theme.Themes
import de.schatter.android.ui.theme.look
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.runBlocking
import org.junit.Rule
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.RobolectricTestRunner
import org.robolectric.Shadows.shadowOf
import org.robolectric.annotation.Config
import org.robolectric.annotation.GraphicsMode
import java.io.ByteArrayOutputStream

/** Pictures of the settings, in screenshots/settings/: for a person to look at, nothing is compared. */
@RunWith(RobolectricTestRunner::class)
@GraphicsMode(GraphicsMode.Mode.NATIVE)
@Config(sdk = [36], qualifiers = "w411dp-h891dp-xhdpi", application = Application::class)
class SettingsShots {
    @get:Rule(order = Apps.FIRST) val apps = Apps()
    @get:Rule val compose = createComposeRule()
    private lateinit var door: ScriptDoor
    private val context = ApplicationProvider.getApplicationContext<Application>()

    /** [down]: how often the page is pulled up by a screen first. */
    private fun shot(name: String, tab: String, down: Int = 0, scale: Float = 1f, before: (AppState) -> Unit = {}, settings: (Settings) -> Settings = { it }) {
        door = ScriptDoor()
        val app = Water.app(context, door)
        app.store.set { settings(it.copy(theme = "moss-dark")) }
        app.nav.to(Place.Settings(tab))
        before(app)
        if (tab == "identity") app.nav.to(Place.Settings("identity/${app.identities.value.last().id}"))
        compose.setContent {
            CompositionLocalProvider(LocalDensity provides Density(LocalDensity.current.density, scale)) { Root(app) }
        }
        compose.mainClock.advanceTimeBy(1000)
        compose.waitForIdle()
        Thread.sleep(300) // The patch notes and licences are read on another thread.
        repeat(down) { compose.onRoot().performTouchInput { swipeUp(bottom - 100, top + 200, 600) }; compose.waitForIdle() }
        compose.onRoot().captureRoboImage("screenshots/settings/$name.png")
    }

    /** With a picture and a card, on the server, and a second identity. */
    private fun dressed(app: AppState) = runBlocking {
        app.keepIdentity(app.core.newIdentity("Gus at work").getOrThrow())
        val gus = app.identities.value.first()
        fun lake(w: Int, h: Int) = ByteArrayOutputStream().also {
            val b = Bitmap.createBitmap(w, h, Bitmap.Config.ARGB_8888)
            Canvas(b).drawPaint(Paint().apply { shader = LinearGradient(0f, 0f, w / 3f, h.toFloat(), 0xffe8a35c.toInt(), 0xff27506b.toInt(), Shader.TileMode.CLAMP) })
            b.compress(Bitmap.CompressFormat.JPEG, 90, it)
        }.toByteArray()
        app.ownPictures.set(gus.id, OwnPictures.AVATAR, lake(256, 256))
        app.ownPictures.set(gus.id, OwnPictures.CARD, lake(900, 300))
        door.tell(Water.state(me = Water.member(gus.id, "Gus", "admin")))
        door.tell(Water.ready())
        while (app.core.server(Water.URL)?.me?.id != gus.id) Thread.sleep(5)
    }

    @Test
    fun exportOfAnIdentity() = shot("export", "profile", before = { it.nav.to(Place.Settings("profile")); it.nav.up(Place.ExportIdentity(it.identities.value.first()) {}) })

    @Test
    fun exportOfAnIdentityInLightAndGerman() = shot(
        "export-de-light", "profile",
        before = { it.nav.to(Place.Settings("profile")); it.nav.up(Place.ExportIdentity(it.identities.value.first()) {}) },
        settings = { it.copy(theme = "moss-light", language = "de") },
    )

    @Test
    fun passwordOfAnIdentitysFile() = shot("identity-unlock", "profile", before = { it.nav.to(Place.Settings("profile")); it.nav.up(Place.UnlockIdentity(InFile.Locked("", "Olivia")) {}) })

    @Test fun list() = shot("list", "")
    @Test fun listDressed() = shot("list-dressed", "", before = ::dressed)
    @Test fun profile() = shot("profile", "profile", before = ::dressed)
    @Test fun profileLower() = shot("profile-lower", "profile", down = 1, before = ::dressed)
    @Test fun profileEnd() = shot("profile-end", "profile", down = 4, before = ::dressed)
    @Test fun identity() = shot("identity", "identity", down = 4, before = ::dressed)

    @Test fun voice() = shot("voice", "voice")
    @Test fun voiceLower() = shot("voice-lower", "voice", down = 3)
    @Test fun voicePtt() = shot("voice-ptt", "voice") { it.copy(mode = "ptt", theme = "paper") }
    @Test fun voiceSpeaking() = voice("voice-speaking", -30f)
    @Test fun voiceQuiet() = voice("voice-quiet", -55f)

    private fun voice(name: String, level: Float) {
        shadowOf(context).grantPermissions(Manifest.permission.RECORD_AUDIO)
        val app = Water.app(context, ScriptDoor())
        compose.setContent {
            CompositionLocalProvider(LocalApp provides app) {
                SchatterTheme("moss-dark") { Box(Modifier.fillMaxSize().background(look.surface)) { VoicePage { MutableStateFlow(level) } } }
            }
        }
        compose.waitForIdle()
        compose.onRoot().captureRoboImage("screenshots/settings/$name.png")
    }

    @Test fun messages() = shot("messages", "messages")

    @Test fun lookOwn() = shot("look-own", "look", down = 1) { it.copy(accent = Accent(27.0, 0.2)) }
    @Test fun lookOwnEnd() = shot("look-own-end", "look", down = 4) { it.copy(accent = Accent(255.0, 0.16), theme = "paper") }
    @Test fun lookSystem() = shot("look-system", "look") { it.copy(theme = "system") }

    private fun look(id: String) {
        check(Themes.any { it.id == id })
        shot("look-$id", "look") { it.copy(theme = id) }
    }

    @Test fun mossDark() = look("moss-dark")
    @Test fun mossLight() = look("moss-light")
    @Test fun contrast() = look("contrast-dark")
    @Test fun slate() = look("slate")
    @Test fun paper() = look("paper")
    @Test fun plum() = look("plum")
    @Test fun tide() = look("tide")
    @Test fun dawn() = look("dawn")
    @Test fun oxblood() = look("oxblood")

    @Test fun about() = shot("about", "about")
    @Test fun aboutLower() = shot("about-lower", "about", down = 1) { it.copy(theme = "dawn") }
    @Test fun notices() = shot("notices", "notices", down = 1)

    @Test fun germanList() = shot("de-list", "") { it.copy(language = "de") }
    @Test fun germanProfile() = shot("de-profile", "profile", down = 1, before = ::dressed) { it.copy(language = "de") }
    @Test fun germanVoice() = shot("de-voice", "voice") { it.copy(language = "de") }
    @Test fun germanLook() = shot("de-look", "look") { it.copy(language = "de", theme = "slate") }
    @Test fun largeProfile() = shot("large-profile", "profile", scale = 1.8f, before = ::dressed) { it.copy(language = "de") }
    @Test fun largeIdentity() = shot("large-identity", "identity", down = 5, scale = 1.8f, before = ::dressed) { it.copy(language = "de") }
    @Test fun largeProfileEnd() = shot("large-profile-end", "profile", down = 6, scale = 1.8f, before = ::dressed) { it.copy(language = "de") }
    @Test fun largeVoice() = shot("large-voice", "voice", scale = 1.8f) { it.copy(language = "de") }
    @Test fun largeLook() = shot("large-look", "look", scale = 1.8f) { it.copy(language = "de") }
    @Test fun largeLookEnd() = shot("large-look-end", "look", down = 5, scale = 1.8f) { it.copy(language = "de", accent = Accent(300.0, 0.17)) }
    @Test fun largeAbout() = shot("large-about", "about", down = 1, scale = 1.8f) { it.copy(language = "de") }
    @Test @Config(qualifiers = "w900dp-h600dp-xhdpi") fun wide() = shot("wide", "profile", before = ::dressed)
}
