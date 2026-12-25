package de.schatter.android

import androidx.compose.ui.test.junit4.v2.createComposeRule
import androidx.compose.ui.test.onRoot
import androidx.test.core.app.ApplicationProvider
import com.github.takahirom.roborazzi.captureRoboImage
import de.schatter.android.platform.Settings
import de.schatter.android.ui.Nav
import de.schatter.android.ui.Root
import org.junit.Rule
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.RobolectricTestRunner
import org.robolectric.annotation.Config
import org.robolectric.annotation.GraphicsMode

/** Pictures of the main screens, in screenshots/: for a person to look at, nothing is compared. */
@RunWith(RobolectricTestRunner::class)
@GraphicsMode(GraphicsMode.Mode.NATIVE)
@Config(sdk = [36], qualifiers = "w411dp-h891dp-xhdpi", application = android.app.Application::class)
class Screenshots {
    @get:Rule(order = Apps.FIRST) val apps = Apps()
    @get:Rule val compose = createComposeRule()

    private fun shot(name: String, settings: (Settings) -> Settings = { it.copy(theme = "moss-dark") }, before: (AppState) -> Unit = {}) {
        val app = Water.app(ApplicationProvider.getApplicationContext(), ScriptDoor())
        app.store.set(settings)
        before(app)
        compose.setContent { Root(app) }
        compose.mainClock.advanceTimeBy(1000)
        compose.waitForIdle()
        compose.onRoot().captureRoboImage("screenshots/$name.png")
    }

    @Test fun chat() = shot("chat")
    @Test fun chatLight() = shot("chat-light", { it.copy(theme = "moss-light") })
    @Test fun nav() = shot("nav") { it.nav.drawer = Nav.Drawer.NAV }
    @Test fun members() = shot("members") { it.nav.drawer = Nav.Drawer.MEMBERS }

    @Test fun welcome() {
        val context = ApplicationProvider.getApplicationContext<android.app.Application>()
        val app = apps.add(AppState(context, ScriptDoor(), OpenSeal))
        app.store.set { it.copy(theme = "moss-dark") }
        compose.setContent { Root(app) }
        compose.onRoot().captureRoboImage("screenshots/welcome.png")
    }
}
