package de.schatter.android

import android.app.Application
import androidx.compose.ui.test.junit4.createComposeRule
import androidx.compose.ui.test.onNodeWithText
import androidx.compose.ui.test.onRoot
import androidx.compose.ui.test.performClick
import androidx.test.core.app.ApplicationProvider
import com.github.takahirom.roborazzi.captureRoboImage
import de.schatter.android.platform.Seal
import de.schatter.android.platform.Settings
import de.schatter.android.ui.Place
import de.schatter.android.ui.Root
import de.schatter.android.ui.setup.begin
import org.junit.Rule
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.RobolectricTestRunner
import org.robolectric.RuntimeEnvironment
import org.robolectric.annotation.Config
import org.robolectric.annotation.GraphicsMode

/** Pictures of the first start and of every state of a connection, in screenshots/setup-*.png, for a person to look at. */
@RunWith(RobolectricTestRunner::class)
@GraphicsMode(GraphicsMode.Mode.NATIVE)
@Config(sdk = [36], qualifiers = "w411dp-h891dp-xhdpi", application = Application::class)
class SetupScreens {
    @get:Rule val compose = createComposeRule()
    private val context = ApplicationProvider.getApplicationContext<Application>()
    private val door = ScriptDoor()

    private val dark = { s: Settings -> s.copy(theme = "moss-dark", language = "en") }
    private val light = { s: Settings -> s.copy(theme = "moss-light", language = "en") }
    private val german = { s: Settings -> s.copy(theme = "moss-light", language = "de") }

    private fun shot(name: String, look: (Settings) -> Settings, app: AppState) {
        app.store.set(look)
        compose.setContent { Root(app) }
        compose.mainClock.advanceTimeBy(3000)
        compose.waitForIdle()
        compose.onRoot().captureRoboImage("screenshots/setup-$name.png")
    }

    private fun nobody() = AppState(context, door, OpenSeal)
    private fun large() = RuntimeEnvironment.setFontScale(1.8f)

    @Test fun welcome() = shot("welcome", dark, nobody())
    @Test fun welcomeLight() = shot("welcome-light", light, nobody())
    @Test fun welcomeGerman() { large(); shot("welcome-german-large", german, nobody()) }

    private fun unreadable(): AppState {
        nobody().begin("Gus")
        return AppState(context, door, object : Seal {
            override fun seal(text: String) = text
            override fun open(sealed: String) = error("shut")
        })
    }
    @Test fun unreadableDark() = shot("unreadable", dark, unreadable())
    @Test fun unreadableGerman() { large(); shot("unreadable-german-large", german, unreadable()) }

    private fun adding(): AppState = nobody().apply {
        begin("Gus")
        setIdentities(identities.value + core.newIdentity("Mei").getOrThrow())
        nav.shared = "https://chat.example/#invite=q7Zk2"
    }
    @Test fun add() = shot("add", dark, adding())
    @Test fun addGerman() { large(); shot("add-german-large", german, adding()) }
    @Test fun addOne() = shot("add-empty", light, nobody().apply { begin("Gus"); nav.up(Place.AddServer) })

    /** With a camera, which no test has, and no leave to use it. */
    private fun camera(app: AppState) = app.also {
        org.robolectric.Shadows.shadowOf(context.packageManager).setSystemFeature(android.content.pm.PackageManager.FEATURE_CAMERA_ANY, true)
    }
    @Test fun addWithCamera() { large(); shot("add-camera-german-large", german, camera(adding())) }
    @Test fun scanning() {
        val app = camera(nobody().apply { begin("Gus"); nav.up(Place.AddServer) })
        app.store.set(dark)
        compose.setContent { Root(app) }
        compose.mainClock.advanceTimeBy(1000)
        compose.onNodeWithText(de.schatter.android.ui.t("android.scan.start")).performClick()
        compose.mainClock.advanceTimeBy(1000)
        compose.onRoot().captureRoboImage("screenshots/setup-scan.png")
    }

    private fun state(name: String, look: (Settings) -> Settings, status: String, more: String = "", over: Boolean = false) {
        val app = if (over) Water.app(context, door) else nobody().apply { begin("Gus"); join("https://chat.example") }
        door.tell("""{"area":"server","t":"status","server":"https://chat.example","status":"$status","tries":3,"changed":${name.startsWith("changed")}$more}""")
        val until = System.currentTimeMillis() + 5000
        while (app.core.server("https://chat.example")?.tries != 3) check(System.currentTimeMillis() < until).also { Thread.sleep(5) }
        shot(name, look, app)
    }
    private val changed = ""","why":"core.conn.identityChanged""""

    @Test fun none() = shot("none", dark, nobody().apply { begin("Gus") })
    @Test fun connecting() = state("connecting", dark, "connecting")
    @Test fun offline() = state("offline", dark, "offline")
    @Test fun unreachable() = state("unreachable", light, "unreachable", ""","why":"core.conn.unreachable"""")
    @Test fun invite() = state("invite", dark, "needs_invite", ""","why":"core.conn.inviteOnly"""")
    @Test fun refused() = state("refused", light, "failed", ""","why":"core.conn.rejectedLogin","detail":"You are banned from this server until Friday."""")
    @Test fun changed() = state("changed", dark, "failed", changed)
    @Test fun changedLight() = state("changed-light", light, "failed", changed, over = true)
    @Test fun changedGerman() { large(); state("changed-german-large", german, "failed", changed) }
    @Test fun awayOverAChat() = state("line", dark, "offline", over = true)
}
