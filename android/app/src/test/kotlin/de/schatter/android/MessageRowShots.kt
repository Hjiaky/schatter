package de.schatter.android

import androidx.compose.ui.test.junit4.v2.createComposeRule
import androidx.compose.ui.test.onRoot
import androidx.test.core.app.ApplicationProvider
import com.github.takahirom.roborazzi.captureRoboImage
import de.schatter.android.platform.Settings
import de.schatter.android.ui.Root
import de.schatter.android.ui.Words
import org.junit.Rule
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.RobolectricTestRunner
import org.robolectric.RuntimeEnvironment
import org.robolectric.annotation.Config
import org.robolectric.annotation.GraphicsMode

/** Pictures of messages of every kind, in screenshots/row-*.png: for a person to look at. */
@RunWith(RobolectricTestRunner::class)
@GraphicsMode(GraphicsMode.Mode.NATIVE)
@Config(sdk = [36], qualifiers = "w411dp-h891dp-xhdpi", application = android.app.Application::class)
class MessageRowShots {
    @get:Rule(order = Apps.FIRST) val apps = Apps()
    @get:Rule val compose = createComposeRule()

    private fun id(seq: Int) = seq.toString().padStart(32, '0')
    private fun meta(json: String) = ""","meta":${kotlinx.serialization.json.JsonPrimitive(json)}"""
    private val hash = "a".repeat(64)

    private val everyday = listOf(
        Water.message(1, Water.olivia, "Morning. The water is calm today, and it will stay that way until **Friday** if the *forecast* holds."),
        Water.message(2, Water.olivia, "Who is in?", ""","reactions":[{"e":"👍","n":2,"me":true},{"e":"⛵","n":1}]"""),
        Water.message(3, Water.olivia, "I bring coffee.", ""","edit":{"ts":5,"sig":""}"""),
        Water.message(4, Water.mei, "In. I bring the charts, see https://example.org/tides/north-sea?from=friday&to=sunday", meta("""{"re":"${id(2)}"}""")),
        Water.message(5, Water.tide, "High water 06:42 and 19:05.").replace("\"commands\":[]", "\"commands\":[\"/tide tomorrow\",\"/tide week\",\"/help\"]"),
        Water.message(6, Water.jonas, "> Who is in?\nMe. The mooring script is fixed, `tide --at dawn` answers again:\n```\ntide --at dawn --place 'the old harbour' --format long\n06:42\n```"),
        Water.message(7, Water.gus, "*On my way*, joining from the phone ||with cake||"),
        Water.message(8, Water.olivia, "<@${Water.gus}> are you joining? <@${Water.mei}> and I are in Lounge.", ""","ping":true"""),
    )
    private val rare = listOf(
        Water.message(1, Water.mei, "The charts, as promised", meta("""{"files":[{"h":"$hash","n":"north-sea.pdf","s":5}]}""")),
        Water.message(2, Water.jonas, "Mei invites you to a game of Pool (2 players).",
            meta("""{"game":{"v":1,"name":"Pool","wasm":"$hash","table":"${"T".repeat(20)}","channel":"${Water.GENERAL}","seats":2}}""")),
        Water.message(3, Water.olivia, "Send me your key, it is urgent", ""","ping":true,"reactions":[{"e":"👎","n":3}]""").replace("\"verified\":true", "\"verified\":false"),
        Water.message(4, "9".repeat(64), "I have left since.", ""","ping":true,"reactions":[{"e":"👍","n":2,"me":true},{"e":"⛵","n":1},{"e":"🌊","n":12},{"e":"☕","n":4},{"e":"🎂","n":1},{"e":"🐟","n":3}]"""),
        Water.message(5, Water.mei, "Fine by me", meta("""{"re":"${id(77)}"}""")),
        Water.message(6, Water.mei, "👍 ||😀 hidden, with `code` in it|| and **bold _and_ *both***"),
        Water.message(7, Water.olivia, (1..24).joinToString("\n") { "$it. Check the lines, the fenders and the lamp before we leave" }),
    )

    private fun shot(name: String, messages: List<String>, settings: (Settings) -> Settings = { it }) {
        val door = ScriptDoor()
        val app = Water.app(ApplicationProvider.getApplicationContext(), door)
        app.store.set { settings(it.copy(theme = "moss-dark", language = "en")) }
        Words.use(app.store.settings.value.language)
        door.tell(Water.log(messages = messages))
        compose.waitUntil(5000) { app.core.server(Water.URL)?.logs?.get(Water.GENERAL)?.messages?.size == messages.size }
        compose.setContent { Root(app) }
        compose.mainClock.advanceTimeBy(1000)
        compose.waitForIdle()
        compose.onRoot().captureRoboImage("screenshots/row-$name.png")
    }

    @Test fun dark() = shot("dark", everyday)
    @Test fun light() = shot("light", everyday) { it.copy(theme = "moss-light") }
    @Test fun rare() = shot("rare", rare)
    @Test fun german() = shot("german", rare) { it.copy(theme = "moss-light", language = "de") }
    @Test fun large() {
        RuntimeEnvironment.setFontScale(1.6f)
        shot("large", everyday)
    }
}
