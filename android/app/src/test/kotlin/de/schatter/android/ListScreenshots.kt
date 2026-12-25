package de.schatter.android

import androidx.compose.ui.test.junit4.v2.createComposeRule
import androidx.compose.ui.test.onRoot
import androidx.test.core.app.ApplicationProvider
import com.github.takahirom.roborazzi.captureRoboImage
import de.schatter.android.core.Server
import de.schatter.android.ui.Place
import de.schatter.android.ui.Root
import de.schatter.android.ui.Words
import org.junit.Rule
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.RobolectricTestRunner
import org.robolectric.annotation.Config
import org.robolectric.annotation.GraphicsMode

/** Pictures of a channel and a conversation in the states they can be in, for a person to look at. */
@RunWith(RobolectricTestRunner::class)
@GraphicsMode(GraphicsMode.Mode.NATIVE)
@Config(sdk = [36], qualifiers = "w411dp-h891dp-xhdpi", application = android.app.Application::class)
class ListScreenshots {
    @get:Rule(order = Apps.FIRST) val apps = Apps()
    @get:Rule val compose = createComposeRule()
    private val door = ScriptDoor()

    private fun shot(name: String, vararg updates: String, theme: String = "moss-dark", still: Boolean = false, until: (Server) -> Boolean, before: (AppState) -> Unit = {}) {
        val app = Water.app(ApplicationProvider.getApplicationContext(), door)
        app.store.set { it.copy(theme = theme, language = "en", lessMotion = true) }
        updates.forEach(door::tell)
        val end = System.currentTimeMillis() + 5000
        while (!until(app.core.server(Water.URL)!!)) check(System.currentTimeMillis() < end) { "it did not come" }
        before(app)
        compose.mainClock.autoAdvance = !still
        compose.setContent { Root(app) }
        compose.mainClock.advanceTimeBy(1500)
        if (!still) compose.waitForIdle()
        compose.onRoot().captureRoboImage("screenshots/list-$name.png")
        Words.use("en")
    }

    private fun state(channel: String = "", more: String = "") =
        """{"area":"server","t":"state","server":"${Water.URL}","channels":[{"id":"${Water.GENERAL}","name":"general","kind":"text","last_seq":9,"read_seq":9$channel}]$more}"""

    private val long = "Everything about the boat, the tides and who brings the cake.\\nCharts: https://example.org/tides"
    private val lost = """{"area":"chat","t":"unsent","server":"${Water.URL}","messages":[
        {"id":"a","channel":"${Water.GENERAL}","content":"","ts":${Water.AT + 600_000},"blocks":[{"t":"p","c":[{"t":"text","text":"I bring the cake."}]}],"failed":"core.conn.lostMessage"},
        {"id":"b","channel":"${Water.GENERAL}","content":"","ts":${Water.AT + 610_000},"blocks":[{"t":"p","c":[{"t":"text","text":"And plates."}]}],"failed":null}]}"""

    @Test
    fun unsentAndOffline() = shot(
        "unsent", state(""","topic":"$long","restricted":true"""), lost,
        """{"area":"server","t":"status","server":"${Water.URL}","status":"offline","tries":2,"changed":false}""",
        until = { it.unsent.size == 2 && !it.ready },
    )

    @Test fun light() = shot("light", lost, theme = "moss-light", until = { it.unsent.size == 2 })

    @Test
    fun topic() = shot("topic", state(""","topic":"$long""""), until = { it.channels.size == 1 }) { it.nav.up(Place.Topic(Water.URL, Water.GENERAL)) }

    @Test
    fun conversation() = shot("dm", Water.log(Water.DM, listOf(Water.message(1, Water.olivia, "Are you coming on Friday?"))), until = { Water.DM in it.logs }) { it.open(Water.URL, Water.DM) }

    @Test
    fun guest() = shot(
        "guest", """{"area":"server","t":"state","server":"${Water.URL}","me":${Water.member(Water.gus, "Gus", "member")},"info":{"id":"${"f".repeat(64)}","name":"Still Water","features":${Water.FEATURES},"guests":true}}""",
        Water.log(messages = Water.talk.take(3)), until = { it.isGuest && it.logs.getValue(Water.GENERAL).messages.size == 3 },
    )

    @Test fun empty() = shot("empty", Water.log(messages = emptyList()), until = { it.logs.getValue(Water.GENERAL).messages.isEmpty() })

    @Test
    fun loading() = shot(
        "loading", Water.log(messages = emptyList()).replace("\"loaded\":true", "\"loaded\":false"),
        until = { !it.logs.getValue(Water.GENERAL).loaded },
    )

    @Test
    fun lit() = shot("lit", still = true, until = { true }) { it.core.chat.around(Water.URL, Water.GENERAL, 4.toString().padStart(32, '0')) }
}
