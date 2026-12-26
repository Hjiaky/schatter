package de.schatter.android

import androidx.compose.ui.test.junit4.v2.createComposeRule
import androidx.compose.ui.test.onNodeWithContentDescription
import androidx.compose.ui.test.onNodeWithText
import androidx.compose.ui.test.onRoot
import androidx.compose.ui.test.performClick
import androidx.compose.ui.test.performTextInput
import com.github.takahirom.roborazzi.captureRoboImage
import de.schatter.android.EphemeralWater.file
import de.schatter.android.EphemeralWater.id
import de.schatter.android.EphemeralWater.item
import de.schatter.android.EphemeralWater.list
import de.schatter.android.core.Message
import de.schatter.android.ui.Place
import de.schatter.android.ui.Root
import org.junit.Rule
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.RobolectricTestRunner
import org.robolectric.annotation.Config
import org.robolectric.annotation.GraphicsMode

/** Pictures of ephemeral messages and of what a long press brings up, in screenshots/: for a person to look at. */
@RunWith(RobolectricTestRunner::class)
@GraphicsMode(GraphicsMode.Mode.NATIVE)
@Config(sdk = [36], qualifiers = "w411dp-h891dp-xhdpi", application = android.app.Application::class)
class EphemeralScreenshots {
    @get:Rule(order = Apps.FIRST) val apps = Apps()
    @get:Rule val compose = createComposeRule()
    private val door = ScriptDoor()

    private fun shot(name: String, vararg updates: String, theme: String = "moss-dark", language: String = "en", then: (AppState) -> Unit = {}) {
        val app = EphemeralWater.app(door, updates.toList())
        app.store.set { it.copy(theme = theme, language = language) }
        compose.setContent { Root(app) }
        then(app)
        compose.waitForIdle()
        // Pictures are decoded on a thread of their own.
        repeat(20) { Thread.sleep(20); compose.waitForIdle() }
        compose.mainClock.advanceTimeBy(1000)
        compose.waitForIdle()
        compose.onRoot().captureRoboImage("screenshots/$name.png")
    }

    private fun message(app: AppState, seq: Long): Message =
        app.core.server(Water.URL)!!.logs.getValue(Water.GENERAL).messages.first { it.seq == seq }

    private val code = item(1, Water.olivia, "The door code is **4711**. Say it to nobody.")
    private val sent = item(2, Water.gus, "", 3600, file("charts.pdf", 6_100_000, "application/pdf", got = 2_300_000), ""","to":3,"sending":true""")
        .replaceFirst("\"sending\":false", "\"x\":0")

    private fun boat(): String {
        val boat = EphemeralWater.boat()
        door.files[id(3) to 0] = boat
        return item(3, Water.mei, "", 52, listOf(
            file("boat.png", boat.size, "image/png"),
            file("engine-log.txt", 48_000, whole = false, got = 30_000),
            file("old.bin", 900, whole = false, more = ""","why":"chat.eph.senderGone""""),
        ).joinToString(","))
    }

    @Test fun received() = shot("eph-received", list(code))
    @Test fun receivedLight() = shot("eph-received-light", list(code, sent), theme = "moss-light")
    @Test fun files() = shot("eph-files", list(boat()))
    @Test fun failed() = shot("eph-failed", list(item(4, Water.gus, "Gleich weg.", more = ""","failed":"core.conn.brokeOff"""")), language = "de")

    @Test fun picture() = shot("eph-picture", list(boat())) { it.nav.to(Place.EphemeralPicture(Water.URL, id(3), 0)) }

    @Test fun writing() = shot("eph-writing") {
        it.nav.up(Place.Ephemeral(Water.URL, Water.GENERAL))
        compose.waitForIdle()
        compose.onNodeWithContentDescription("Ephemeral message to #general").performTextInput("The key is under the mat.")
    }

    @Test fun writingDm() = shot("eph-writing-dm", theme = "moss-light", language = "de") { it.nav.up(Place.Ephemeral(Water.URL, Water.DM)) }

    @Test fun menu() = shot("menu-theirs") { it.nav.up(Place.MessageMenu(Water.URL, message(it, 4))) }
    @Test fun menuOwn() = shot("menu-own", theme = "moss-light", language = "de") { it.nav.up(Place.MessageMenu(Water.URL, message(it, 7))) }
    @Test fun menuSelecting() = shot("menu-selecting") {
        it.nav.up(Place.MessageMenu(Water.URL, message(it, 9)))
        compose.waitForIdle()
        compose.onNodeWithText("Select text").performClick()
    }
    @Test fun menuUnsigned() = shot(
        "menu-unsigned", Water.log(messages = listOf(Water.message(1, Water.mei, "I never said this.").replace("\"verified\":true", "\"verified\":false"))),
    ) { it.nav.up(Place.MessageMenu(Water.URL, message(it, 1))) }

    @Test fun reactions() = shot("reactions") {
        it.nav.up(Place.Reactions(Water.URL, message(it, 4)))
        compose.waitForIdle()
        val items = listOf(Water.gus to "👍", Water.mei to "👍", Water.jonas to "⛵").joinToString(",") { (u, e) -> """{"user":"$u","emoji":"$e","ts":0,"sig":""}""" }
        EphemeralWater.tell(it, door, listOf("""{"area":"server","t":"frame","server":"${Water.URL}","frame":{"t":"reactions","id":"${message(it, 4).id}","items":[$items]}}"""))
    }
}
