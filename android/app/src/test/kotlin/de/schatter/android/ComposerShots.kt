package de.schatter.android

import android.content.Context
import androidx.compose.foundation.text.input.setTextAndPlaceCursorAtEnd
import androidx.compose.runtime.CompositionLocalProvider
import androidx.compose.ui.platform.LocalDensity
import androidx.compose.ui.test.assertIsDisplayed
import androidx.compose.ui.test.junit4.v2.createComposeRule
import androidx.compose.ui.test.onNodeWithContentDescription
import androidx.compose.ui.test.onNodeWithTag
import androidx.compose.ui.test.onNodeWithText
import androidx.compose.ui.test.onRoot
import androidx.compose.ui.test.performClick
import androidx.compose.ui.test.performTextInput
import androidx.compose.ui.text.TextRange
import androidx.compose.ui.unit.Density
import androidx.test.core.app.ApplicationProvider
import com.github.takahirom.roborazzi.captureRoboImage
import de.schatter.android.core.Message
import de.schatter.android.platform.Settings
import de.schatter.android.ui.Place
import de.schatter.android.ui.Root
import de.schatter.android.ui.chat.Composing
import de.schatter.android.ui.chat.EmojiList
import org.junit.Rule
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.RobolectricTestRunner
import org.robolectric.annotation.Config
import org.robolectric.annotation.GraphicsMode

/** Pictures of the composer and what belongs to it, in screenshots/composer/: for a person to look at. */
@RunWith(RobolectricTestRunner::class)
@GraphicsMode(GraphicsMode.Mode.NATIVE)
@Config(sdk = [36], qualifiers = "w411dp-h891dp-xhdpi", application = android.app.Application::class)
class ComposerShots {
    @get:Rule(order = Apps.FIRST) val apps = Apps()
    @get:Rule val compose = createComposeRule()
    private lateinit var app: AppState
    private val door = ScriptDoor()
    private val composing: Composing get() = app.compose(Water.URL, Water.GENERAL)
    private fun message(seq: Int): Message = app.core.server(Water.URL)!!.logs.getValue(Water.GENERAL).messages.first { it.seq == seq.toLong() }

    private fun shot(name: String, settings: (Settings) -> Settings = { it }, font: Float = 1f, state: String? = null, then: () -> Unit = {}) {
        app = Water.app(ApplicationProvider.getApplicationContext<Context>(), door)
        app.store.set { settings(it.copy(theme = "moss-dark")) }
        // The feature is called `eph` (server/src/proto.rs); Script.kt has another name for it.
        door.tell((state ?: Water.state()).replace("\"ephemeral\"", "\"eph\",\"edit\",\"mod\""))
        val until = System.currentTimeMillis() + 5000
        while (app.core.server(Water.URL)?.has("eph") != true) { check(System.currentTimeMillis() < until); Thread.sleep(5) }
        compose.setContent {
            val d = LocalDensity.current
            CompositionLocalProvider(LocalDensity provides Density(d.density, font)) { Root(app) }
        }
        compose.waitForIdle()
        then()
        compose.mainClock.advanceTimeBy(1000)
        compose.waitForIdle()
        compose.onRoot().captureRoboImage("screenshots/composer/$name.png")
    }

    private val light = { s: Settings -> s.copy(theme = "moss-light") }
    private val german = { s: Settings -> s.copy(language = "de") }
    private fun field() = compose.onNodeWithTag("composer")
    private fun emoji() = compose.waitUntil(20_000) { EmojiList.groups.isNotEmpty() }

    @Test fun rest() = shot("rest")
    @Test fun writing() = shot("writing") { field().performClick() }
    @Test fun writingLight() = shot("writing-light", light) { field().performClick(); field().performTextInput("The charts are in the drawer under the lamp, the old ones too.") }
    @Test fun long() = shot("long", german) {
        field().performClick()
        composing.field.setTextAndPlaceCursorAtEnd("Morgen früh um sechs treffen wir uns am Steg.\n\n" + "Bitte bringt warme Sachen mit, es wird windig. ".repeat(12))
    }
    @Test fun draftAtRest() = shot("draft-rest") { composing.field.setTextAndPlaceCursorAtEnd("Who brings the tea? I have cups for six people, and a kettle that works on deck.") }
    @Test fun reply() = shot("reply") { compose.runOnUiThread { composing.replyTo(message(4)) }; compose.waitForIdle(); field().performTextInput("I am in.") }
    @Test fun replyGermanLarge() = shot("reply-german-large", german, 1.8f) { compose.runOnUiThread { composing.replyTo(message(3)) } }
    @Test fun editing() = shot("editing", light) { compose.runOnUiThread { composing.edit(message(7)) } }
    @Test fun mention() = shot("mention") { field().performClick(); field().performTextInput("Ask @") }
    @Test fun mentionPicked() = shot("mention-picked", light) {
        field().performClick(); field().performTextInput("Ask @oli")
        compose.waitForIdle()
        compose.onNodeWithText("Olivia", useUnmergedTree = true)
        compose.onNodeWithText("bbbbbb").performClick()
        field().performTextInput("or @Mei, not @")
    }
    @Test fun formats() = shot("formats", german) {
        field().performClick()
        composing.field.edit { append("Wir legen um sechs Uhr ab"); selection = TextRange(13, 22) }
    }
    @Test fun formatsPreview() = shot("formats-preview") {
        field().performClick(); field().performTextInput("**Six** o'clock, `tide --at dawn`")
        compose.onNodeWithContentDescription("Formatting").performClick()
    }
    @Test fun tooLong() = shot("too-long") { field().performClick(); composing.field.setTextAndPlaceCursorAtEnd("water ".repeat(680)) }
    @Test fun panel() = shot("panel") {
        field().performClick()
        compose.onNodeWithContentDescription("Choose an emoji").performClick()
        emoji()
    }
    @Test fun emojiSheet() = shot("emoji-sheet", german) { compose.runOnUiThread { app.nav.up(Place.Emoji({})) }; emoji() }
    @Test fun emojiSearch() = shot("emoji-search", { german(light(it)) }) {
        compose.runOnUiThread { app.nav.up(Place.Emoji({}, search = true)) }; emoji()
        compose.waitForIdle()
        compose.onNodeWithContentDescription("Emoji suchen").performTextInput("herz")
    }
    @Test fun react() = shot("react", light) { compose.runOnUiThread { app.composers.used("⛵"); app.composers.used("🍰"); app.nav.up(Place.React(Water.URL, message(4))) }; emoji() }
    @Test fun offline() = shot("offline") {
        door.tell(Water.ready().replace("\"ready\"", "\"offline\""))
        compose.waitUntil(5000) { app.core.server(Water.URL)?.ready == false }
        composing.field.setTextAndPlaceCursorAtEnd("Still there?")
    }
    @Test fun timedOut() = shot("timed-out", german, state = Water.state(me = Water.member(Water.gus, "Gus", more = ""","muted_until":4102444800000""")))
    @Test fun readOnly() = shot("read-only", state = Water.state().replace(""""topic":"Anything goes"""", """"topic":"Anything goes","can":["view"]"""))
    @Test @Config(qualifiers = "w891dp-h411dp-xhdpi") fun sideways() = shot("sideways") { field().performClick(); field().performTextInput("On the side") }
    @Test @Config(qualifiers = "w320dp-h640dp-xhdpi") fun small() = shot("small", german, 1.3f) { field().performClick(); field().performTextInput("Klein, aber es geht") }
}
