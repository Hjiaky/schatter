package de.schatter.android

import android.app.Application
import androidx.compose.runtime.CompositionLocalProvider
import androidx.compose.ui.platform.LocalDensity
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.test.hasClickAction
import androidx.compose.ui.test.hasText
import androidx.compose.ui.test.junit4.createComposeRule
import androidx.compose.ui.test.onRoot
import androidx.compose.ui.test.performTouchInput
import androidx.compose.ui.unit.Density
import androidx.test.core.app.ApplicationProvider
import com.github.takahirom.roborazzi.captureRoboImage
import de.schatter.android.core.Status
import de.schatter.android.platform.Settings
import de.schatter.android.ui.Nav
import de.schatter.android.ui.Place
import de.schatter.android.ui.Root
import org.junit.Rule
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.RobolectricTestRunner
import org.robolectric.annotation.Config
import org.robolectric.annotation.GraphicsMode

/** Pictures of the ways through the app, in screenshots/: for a person to look at, nothing is compared. */
@RunWith(RobolectricTestRunner::class)
@GraphicsMode(GraphicsMode.Mode.NATIVE)
@Config(sdk = [36], qualifiers = "w411dp-h891dp-xhdpi", application = Application::class)
class NavigationShots {
    @get:Rule val compose = createComposeRule()

    private fun shot(name: String, font: Float = 1f, settings: (Settings) -> Settings = { it.copy(theme = "moss-dark") }, before: (AppState, ScriptDoor) -> Unit = { _, _ -> }) {
        val door = ScriptDoor()
        val app = Harbour.app(ApplicationProvider.getApplicationContext(), door)
        app.store.set(settings)
        before(app, door)
        compose.setContent {
            CompositionLocalProvider(LocalDensity provides Density(LocalDensity.current.density, font)) { Root(app) }
        }
        compose.mainClock.advanceTimeBy(2500)
        compose.waitForIdle()
        compose.onRoot().captureRoboImage("screenshots/nav-$name.png")
    }

    private val open = { app: AppState, _: ScriptDoor -> app.nav.drawer = Nav.Drawer.NAV }

    @Test fun drawer() = shot("drawer", before = open)
    @Test fun light() = shot("light", settings = { it.copy(theme = "moss-light") }, before = open)
    @Test fun plum() = shot("plum-de", settings = { it.copy(theme = "plum", language = "de", dnd = true) }, before = open)
    @Test fun contrast() = shot("contrast-large", 1.6f, { it.copy(theme = "contrast-dark", language = "de") }, open)
    @Test fun inCall() = shot("call") { app, door ->
        door.tell("""{"area":"voice","t":"call","status":"connected","server":"${Water.URL}","channel":"${Water.LOUNGE}","watching":["${Water.mei}"]}""")
        door.tell("""{"area":"voice","t":"speaking","users":["${Water.olivia}"]}""")
        until { app.core.speaking.value.isNotEmpty() }
        app.nav.drawer = Nav.Drawer.NAV
    }
    @Test fun dms() = shot("dms") { app, _ -> app.showDms(); app.nav.drawer = Nav.Drawer.NAV }
    @Test fun pick() = shot("dms-pick") { app, _ -> app.showDms() }
    @Test fun server() = shot("menu-server") { app, _ -> app.nav.drawer = Nav.Drawer.NAV; app.nav.up(Place.ServerMenu(Water.URL)) }
    @Test fun channel() = shot("menu-channel") { app, _ -> app.nav.drawer = Nav.Drawer.NAV; app.nav.up(Place.ChannelMenu(Water.URL, Water.BOATS)) }
    @Test fun user() = shot("menu-user") { app, _ -> app.nav.drawer = Nav.Drawer.NAV; app.nav.up(Place.UserMenu) }
    @Test fun leave() = shot("ask-remove", settings = { it.copy(language = "de") }) { app, _ ->
        de.schatter.android.ui.Words.use("de"); app.nav.up(Place.ServerMenu(Water.URL)); de.schatter.android.ui.shell.askRemove(app, app.core.server(Water.URL)!!)
    }

    @Test fun carried() {
        shot("before-carried", before = open)
        compose.onNode(hasText("harbour-masters") and hasClickAction()).performTouchInput {
            down(center)
            advanceEventTime(1000)
            repeat(20) { moveBy(Offset(0f, -height * 1.6f / 20), 16) }
        }
        compose.mainClock.advanceTimeBy(500)
        compose.onRoot().captureRoboImage("screenshots/nav-carried.png")
    }

    @Test fun halfway() {
        shot("before-halfway")
        compose.onRoot().performTouchInput { down(Offset(width * 0.4f, height * 0.3f)); repeat(20) { moveBy(Offset(width * 0.02f, 0f), 16) } }
        compose.onRoot().captureRoboImage("screenshots/nav-halfway.png")
    }

    @Test fun away() = shot("away") { app, door ->
        door.tell(Harbour.status(Water.URL, "offline", tries = 3))
        until { app.core.server(Water.URL)?.status == Status.OFFLINE }
    }

    private fun conn(name: String, status: String, more: String, light: Boolean = false) =
        shot("conn-$name", settings = { it.copy(theme = if (light) "dawn" else "slate", language = if (light) "de" else "en") }) { app, door ->
            door.tell(Harbour.status(Harbour.NORTH, status, more = more))
            until { app.core.server(Harbour.NORTH)?.status?.name?.lowercase() == status }
            app.showOwn(Harbour.NORTH)
        }

    @Test fun connecting() = conn("connecting", "connecting", "")
    @Test fun invited() = conn("invite", "needs_invite", ""","why":"core.conn.inviteInvalid"""", light = true)
    @Test fun changed() = conn("changed", "failed", ""","why":"core.conn.identityChanged","changed":true""", light = true)
    @Test fun refused() = conn("refused", "failed", ""","why":"core.conn.rejectedLogin","detail":"You are banned until 3 January."""")
    @Test fun unreachable() = conn("unreachable", "unreachable", ""","why":"core.conn.unreachable"""")
    @Test fun version() = conn("version", "failed", ""","why":"core.conn.protocolVersion","detail":"2"""")

    @Test @Config(qualifiers = "w891dp-h411dp-land-xhdpi") fun sideways() = shot("sideways")
    @Test @Config(qualifiers = "w1280dp-h800dp-land-mdpi") fun tablet() = shot("tablet", settings = { it.copy(theme = "tide") })
    @Test @Config(qualifiers = "w800dp-h1100dp-port-mdpi") fun unfolded() = shot("unfolded", settings = { it.copy(theme = "paper") })
}
