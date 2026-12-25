package de.schatter.android

import android.graphics.Bitmap
import android.graphics.LinearGradient
import android.graphics.Paint
import android.graphics.Shader
import androidx.compose.foundation.background
import androidx.compose.foundation.layout.Box
import androidx.compose.runtime.CompositionLocalProvider
import androidx.compose.ui.Modifier
import androidx.compose.ui.platform.LocalDensity
import androidx.compose.ui.test.hasScrollToNodeAction
import androidx.compose.ui.test.hasText
import androidx.compose.ui.test.junit4.v2.createComposeRule
import androidx.compose.ui.test.onLast
import androidx.compose.ui.test.onNodeWithText
import androidx.compose.ui.test.onRoot
import androidx.compose.ui.test.performClick
import androidx.compose.ui.test.performScrollTo
import androidx.compose.ui.test.performScrollToNode
import androidx.compose.ui.unit.Density
import androidx.test.core.app.ApplicationProvider
import com.github.takahirom.roborazzi.captureRoboImage
import de.schatter.android.core.WireJson
import de.schatter.android.core.text
import de.schatter.android.ui.LocalApp
import de.schatter.android.ui.Place
import de.schatter.android.ui.Root
import de.schatter.android.ui.server.Chosen
import de.schatter.android.ui.server.CutPage
import de.schatter.android.ui.server.rememberAsking
import de.schatter.android.ui.theme.SchatterTheme
import de.schatter.android.ui.theme.look
import kotlinx.serialization.json.jsonObject
import org.junit.Rule
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.RobolectricTestRunner
import org.robolectric.annotation.Config
import org.robolectric.annotation.GraphicsMode

/** Pictures of the pages of a server's settings, in screenshots/server-…: for a person to look at. */
@RunWith(RobolectricTestRunner::class)
@GraphicsMode(GraphicsMode.Mode.NATIVE)
@Config(sdk = [36], qualifiers = "w411dp-h891dp-xhdpi", application = android.app.Application::class)
class ServerScreens {
    @get:Rule(order = Apps.FIRST) val apps = Apps()
    @get:Rule val compose = createComposeRule()

    private class Look(val name: String, val theme: String, val language: String, val font: Float)
    private val dark = Look("dark", "moss-dark", "en", 1f)
    private val light = Look("light-de", "moss-light", "de", 1f)
    private val large = Look("large-de", "moss-dark", "de", 1.8f)

    private fun shot(name: String, look: Look, place: Place, state: String = Pages.state(), then: () -> Unit = {}) {
        val door = ScriptDoor()
        val app = Water.app(ApplicationProvider.getApplicationContext(), door)
        app.store.set { it.copy(theme = look.theme, language = look.language) }
        door.tell(state)
        compose.waitUntil(5000) { app.core.server(Water.URL)?.groups?.size == 2 }
        app.nav.to(place)
        compose.setContent {
            CompositionLocalProvider(LocalDensity provides Density(LocalDensity.current.density, look.font)) { Root(app) }
        }
        // Whatever is asked is answered once.
        val lists = mapOf(
            "" to """{"attach":["r:regular"]}""",
            Water.GENERAL to """{"send":["g:${Pages.SAILORS}","u:${Water.mei}"],"view":["r:member"]}""",
        )
        val done = mutableSetOf<String>()
        repeat(40) {
            for (cmd in synchronized(door.sent) { door.sent.toList() }) {
                val asked = WireJson.parseToJsonElement(cmd).jsonObject["request"]?.jsonObject ?: continue
                val t = asked.text("t") + asked.text("channel")
                if (!done.add(t)) continue
                when (asked.text("t")) {
                    "acl_get" -> door.tell(Pages.acl(asked.text("channel")!!, lists[asked.text("channel")] ?: "{}"))
                    "invite_list" -> door.tell(Pages.invites(System.currentTimeMillis()))
                }
            }
            Thread.sleep(5)
            compose.mainClock.advanceTimeByFrame()
            compose.waitForIdle()
        }
        then()
        compose.waitForIdle()
        compose.onRoot().captureRoboImage("screenshots/server-$name-${look.name}.png")
    }

    private fun press(text: String) = compose.onNodeWithText(text).performScrollTo().performClick()
    private fun down(text: String) = compose.onNodeWithText(text).performScrollTo()
    private val channel = Place.ChannelSettings(Water.URL, Water.GENERAL)

    @Test fun channelDark() = shot("channel", dark, channel)
    @Test fun channelLight() = shot("channel", light, channel)
    @Test fun channelLarge() = shot("channel", large, channel)
    @Test fun accessDark() = shot("access", dark, channel) { down("Delete general") }
    @Test fun accessLight() = shot("access", light, channel) { down("general löschen") }
    @Test fun accessLarge() = shot("access", large, channel) { down("Reagieren") }
    @Test fun pickDark() = shot("pick", dark, channel) { press("Write messages") }
    @Test fun pickLarge() = shot("pick", large, channel) { press("Nachrichten schreiben") }
    @Test fun newDark() = shot("new", dark, Place.ChannelSettings(Water.URL, null))
    @Test fun newLarge() = shot("new", large, Place.ChannelSettings(Water.URL, null))
    @Test fun settingsDark() = shot("settings", dark, Place.ServerSettings(Water.URL))
    @Test fun settingsLight() = shot("settings", light, Place.ServerSettings(Water.URL))
    @Test fun settingsLarge() = shot("settings", large, Place.ServerSettings(Water.URL))
    @Test fun switchesLight() = shot("switches", light, Place.ServerSettings(Water.URL)) { down("Admins") }
    @Test fun guestsLight() = shot("guests", light, Place.ServerSettings(Water.URL), Pages.state(guests = false)) { press("Gastmodus") }
    @Test fun guestsLarge() = shot("guests", large, Place.ServerSettings(Water.URL), Pages.state(guests = false)) { press("Gastmodus") }
    @Test fun invitesDark() = shot("invites", dark, Place.Invites(Water.URL))
    @Test fun invitesLight() = shot("invites", light, Place.Invites(Water.URL))
    @Test fun invitesLarge() = shot("invites", large, Place.Invites(Water.URL))
    private val list get() = compose.onAllNodes(hasScrollToNodeAction()).onLast()
    @Test fun linkLight() = shot("link", light, Place.Invites(Water.URL)) { list.performScrollToNode(hasText("nZ4kR8vQ2mXw7LtB")); compose.onNodeWithText("nZ4kR8vQ2mXw7LtB").performClick(); list.performScrollToNode(hasText("Beliebig oft")) }
    @Test fun linkLarge() = shot("link", large, Place.Invites(Water.URL)) { list.performScrollToNode(hasText("nZ4kR8vQ2mXw7LtB")); compose.onNodeWithText("nZ4kR8vQ2mXw7LtB").performClick() }
    @Test fun groupsDark() = shot("groups", dark, Place.Groups(Water.URL))
    @Test fun groupsLarge() = shot("groups", large, Place.Groups(Water.URL))
    @Test fun groupDark() = shot("group", dark, Place.Groups(Water.URL)) { press("Sailors") }
    @Test fun groupLight() = shot("group", light, Place.Groups(Water.URL)) { press("Sailors") }
    @Test fun groupNewLarge() = shot("group-new", large, Place.Groups(Water.URL)) { compose.onNodeWithText("Neue Gruppe").performClick() }

    @Test
    fun cut() {
        val app = Water.app(ApplicationProvider.getApplicationContext(), ScriptDoor())
        val picture = Bitmap.createBitmap(800, 500, Bitmap.Config.ARGB_8888)
        android.graphics.Canvas(picture).drawPaint(Paint().apply { shader = LinearGradient(0f, 0f, 800f, 500f, 0xFF2A5A6A.toInt(), 0xFFE0B070.toInt(), Shader.TileMode.CLAMP) })
        compose.setContent {
            CompositionLocalProvider(LocalApp provides app) {
                SchatterTheme("moss-dark") {
                    Box(Modifier.background(look.surface)) { CutPage(app.core.server(Water.URL)!!, Chosen.Still(picture, false), rememberAsking()) {} }
                }
            }
        }
        compose.onRoot().captureRoboImage("screenshots/server-cut-dark.png")
    }
}
