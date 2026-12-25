package de.schatter.android

import androidx.compose.ui.test.junit4.createComposeRule
import androidx.compose.ui.test.onAllNodesWithText
import androidx.compose.ui.test.onLast
import androidx.compose.ui.test.onRoot
import androidx.compose.ui.test.performClick
import com.github.takahirom.roborazzi.captureRoboImage
import de.schatter.android.ui.Place
import de.schatter.android.ui.Root
import org.junit.Rule
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.RobolectricTestRunner
import org.robolectric.RuntimeEnvironment
import org.robolectric.annotation.Config
import org.robolectric.annotation.GraphicsMode

/** Pictures of moderation, in screenshots/: for a person to look at, nothing is compared. */
@RunWith(RobolectricTestRunner::class)
@GraphicsMode(GraphicsMode.Mode.NATIVE)
@Config(sdk = [36], qualifiers = "w411dp-h891dp-xhdpi", application = android.app.Application::class)
class ModerationShots {
    @get:Rule(order = Apps.FIRST) val apps = Apps()
    @get:Rule val compose = createComposeRule()

    /** [press]: what is pressed one after the other, each once it is there. */
    private fun shot(name: String, user: String? = null, vararg press: String, light: Boolean = false, german: Boolean = false, large: Boolean = false, role: String = "admin", until: String? = null, wide: Boolean = false) {
        if (wide) RuntimeEnvironment.setQualifiers("w891dp-h411dp-land-xhdpi")
        if (large) RuntimeEnvironment.setFontScale(1.6f)
        val app = Harbour.app(ScriptDoor(), role)
        app.store.set { it.copy(theme = if (light) "moss-light" else "moss-dark", language = if (german) "de" else "en", lessMotion = true) }
        app.nav.to(Place.Moderation(Water.URL, user))
        compose.setContent { Root(app) }
        fun wait(what: String) = compose.waitUntil(8000) { compose.onAllNodesWithText(what, substring = true).fetchSemanticsNodes().isNotEmpty() }
        for (what in press) {
            wait(what)
            compose.onAllNodesWithText(what).onLast().performClick()
        }
        if (until != null) wait(until)
        compose.mainClock.advanceTimeBy(1000)
        compose.waitForIdle()
        compose.onRoot().captureRoboImage("screenshots/mod-$name.png")
    }

    @Test fun people() = shot("people")
    @Test fun peopleGermanLarge() = shot("people-de-large", german = true, large = true)
    @Test fun bans() = shot("bans", null, "Bans", light = true, until = "Cheap Sails")
    @Test fun bansGermanLarge() = shot("bans-de-large", null, "Sperren", german = true, large = true, until = "Cheap Sails")
    @Test fun log() = shot("log", null, "Audit log", until = "Older entries")
    @Test fun logLight() = shot("log-de-light", null, "Protokoll", light = true, german = true, until = "Ältere Einträge")
    @Test fun logGermanLarge() = shot("log-de-large", null, "Protokoll", german = true, large = true, until = "gesperrt")
    @Test fun person() = shot("person", Harbour.nico, role = "owner", until = "Member since")
    @Test fun personLight() = shot("person-de-light", Water.jonas, light = true, german = true, until = "Mitglied seit")
    @Test fun personLarge() = shot("person-de-large", Water.jonas, german = true, large = true, until = "Mitglied seit")
    @Test fun gone() = shot("gone", Harbour.spam, light = true, until = "Banned")
    @Test fun above() = shot("above", Water.olivia, until = "Member since")
    @Test fun timeout() = shot("timeout", Water.mei, "Time out…", until = "Time out Mei")
    @Test fun ban() = shot("ban", Water.mei, "Ban…", until = "Joined through")
    @Test fun banLight() = shot("ban-de-light", Water.mei, "Sperren…", light = true, german = true, until = "Beigetreten")
    @Test fun banLarge() = shot("ban-de-large", Water.mei, "Sperren…", german = true, large = true, until = "Beigetreten")
    @Test fun purge() = shot("purge-de", Water.mei, "Sperren…", "Alle", "Sperren", german = true, light = true, until = "Auch die Nachrichten")
    @Test fun wide() = shot("wide", Water.mei, "Ban…", until = "Joined through", wide = true)
    @Test fun logWide() = shot("log-wide", null, "Audit log", light = true, until = "Mei banned", wide = true)
    @Test fun role() = shot("role", Harbour.nico, "Make member", until = "Make member: Nico")
}
