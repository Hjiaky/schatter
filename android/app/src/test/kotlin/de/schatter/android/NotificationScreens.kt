package de.schatter.android

import android.app.Application
import android.graphics.Bitmap
import android.graphics.Canvas
import androidx.compose.ui.semantics.SemanticsProperties
import androidx.compose.ui.test.SemanticsMatcher
import androidx.compose.ui.test.assertIsSelected
import androidx.compose.ui.test.hasText
import androidx.compose.ui.test.junit4.createComposeRule
import androidx.compose.ui.test.onNodeWithText
import androidx.compose.ui.test.onRoot
import androidx.compose.ui.test.performClick
import androidx.compose.ui.test.performScrollTo
import androidx.test.core.app.ApplicationProvider
import com.github.takahirom.roborazzi.captureRoboImage
import de.schatter.android.platform.Faces
import de.schatter.android.platform.InboxEntry
import de.schatter.android.platform.InboxKind
import de.schatter.android.ui.Place
import de.schatter.android.ui.Root
import org.junit.Assert.assertEquals
import org.junit.Assert.assertTrue
import org.junit.Rule
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.RobolectricTestRunner
import org.robolectric.annotation.Config
import org.robolectric.annotation.GraphicsMode
import java.io.File

/** The bell, the levels and the settings of notifications: what pressing does, and pictures to look at (screenshots/). */
@RunWith(RobolectricTestRunner::class)
@GraphicsMode(GraphicsMode.Mode.NATIVE)
@Config(sdk = [36], qualifiers = "w411dp-h891dp-xhdpi", application = Application::class)
class NotificationScreens {
    @get:Rule(order = Apps.FIRST) val apps = Apps()
    @get:Rule val compose = createComposeRule()
    private val door = ScriptDoor()
    private lateinit var app: AppState

    private fun show(theme: String = "moss-dark", language: String = "en", before: (AppState) -> Unit) {
        app = apps.add(Water.app(ApplicationProvider.getApplicationContext(), door))
        app.store.set { it.copy(theme = theme, language = language) }
        before(app)
        compose.setContent { Root(app) }
        settle()
    }

    private fun settle() {
        compose.mainClock.advanceTimeBy(1000)
        compose.waitForIdle()
    }

    private fun shot(name: String) = compose.onRoot().captureRoboImage("screenshots/$name.png")

    private fun fill(app: AppState) {
        val now = System.currentTimeMillis()
        fun add(kind: InboxKind, from: String, msg: String, text: String, channel: String = Water.GENERAL, emoji: String = "", ago: Long = 0, read: Boolean = false) =
            app.inbox.add(InboxEntry(kind, Water.URL, channel, msg, from, emoji, text, now - ago * 60_000, read))
        add(InboxKind.POKE, Water.jonas, "p1", "", "", ago = 3000, read = true)
        add(InboxKind.REACTION, Water.mei, "m4", "On my way, joining from the phone", emoji = "⛵", ago = 1700, read = true)
        add(InboxKind.POKE, Water.mei, "p2", "The tide is turning, look at the harbour", "", ago = 40)
        add(InboxKind.DM, Water.olivia, "m5", "Did you see what the wind did to the sail? It is torn from top to bottom, and we wanted to be out on Friday. Can you bring the needle?", Water.DM, ago = 12)
        add(InboxKind.MENTION, Water.olivia, "m6", "@Gus are you joining? We are in Lounge.", Water.BOATS)
    }

    @Test fun theBell() {
        show { fill(it); it.nav.to(Place.Inbox) }
        shot("inbox")
        assertEquals(3, app.inbox.unread)
        compose.onNodeWithText("Mark all as read").performClick()
        assertEquals(0, app.inbox.unread)
        settle()
        compose.onNodeWithText("Olivia wrote to you").performClick()
        settle()
        assertEquals(emptyList<Place>(), app.nav.pages)
        assertEquals(Water.DM, app.nav.channels[Water.URL])
        assertTrue(app.nav.dms)
    }

    @Test fun theBellLightAndGerman() = show("moss-light", "de") { fill(it); it.nav.to(Place.Inbox) }.also { shot("inbox-de") }

    @Test fun theBellWithNothingBehindIt() = show { it.nav.to(Place.Inbox) }.also { shot("inbox-empty") }

    @Test fun levels() {
        show { it.nav.up(Place.Notifications(Water.URL, null)) }
        compose.onNodeWithText("Only when I am mentioned").assertIsSelected()
        compose.onNodeWithText("Nothing").performClick()
        assertTrue(door.sent.last(), "\"notify_set\"" in door.sent.last() && "\"scope\":\"server\"" in door.sent.last() && "\"level\":\"none\"" in door.sent.last())
        // What is marked is what the server keeps: it has not answered yet.
        compose.onNodeWithText("Only when I am mentioned").assertIsSelected()
        compose.onNodeWithText("# boats").performScrollTo().performClick()
        settle()
        shot("levels")
        val here = hasText("Every message") and SemanticsMatcher.expectValue(SemanticsProperties.Selected, false)
        compose.onAllNodes(here)[1].performScrollTo().performClick()
        assertTrue(door.sent.last(), "\"scope\":\"${Water.BOATS}\"" in door.sent.last() && "\"level\":\"all\"" in door.sent.last())
    }

    @Test fun levelsOfOneChannel() {
        show("moss-light", "de") { it.nav.up(Place.Notifications(Water.URL, Water.BOATS)) }
        shot("levels-channel")
        compose.onNodeWithText("Wie beim Server").assertIsSelected()
    }

    @Test fun levelsOfAConversation() {
        show { it.nav.up(Place.Notifications(Water.URL, Water.DM)) }
        compose.onNodeWithText("Every message").assertIsSelected()
        compose.onNodeWithText("Nothing").performClick()
        assertTrue("\"scope\":\"${Water.DM}\"" in door.sent.last())
        shot("levels-dm")
    }

    @Test fun thisPhone() {
        show { it.store.set { s -> s.copy(stayConnected = true) }; it.nav.up(Place.Notify) }
        shot("notify")
        compose.onNodeWithText("Show what the message says in the notification").performClick()
        assertEquals(false, app.store.settings.value.notifyPreview)
        compose.onNodeWithText("Stay connected while the app is closed").performClick()
        assertEquals(false, app.store.settings.value.stayConnected)
    }

    @Test fun whileAway() {
        show { it.nav.up(Place.WhileAway) }
        shot("while-away")
        compose.onNodeWithText("Stay connected").performClick()
        settle()
        assertTrue(app.store.settings.value.stayConnected)
        assertEquals(listOf<Place>(Place.Notify), app.nav.sheets)
    }

    @Test fun whileAwayGerman() = show("moss-light", "de") { it.nav.up(Place.WhileAway) }.also { shot("while-away-de") }

    /** Drawn without Compose, for the shade: the same as beside a message. */
    @Test fun faces() {
        show { }
        val server = app.core.server(Water.URL)
        val faces = Faces(app.core, app.scope) { }
        val all = listOf(Water.gus, Water.olivia, Water.mei, Water.tide).map { faces.of(server, it, true) } + faces.of(server, Water.olivia, false)
        val out = Bitmap.createBitmap(all.sumOf { it.width + 8 }, all[0].height, Bitmap.Config.ARGB_8888)
        all.fold(0f) { x, it -> Canvas(out).drawBitmap(it, x, 0f, null); x + it.width + 8 }
        File("screenshots/faces.png").apply { parentFile?.mkdirs() }.outputStream().use { out.compress(Bitmap.CompressFormat.PNG, 100, it) }
    }
}
