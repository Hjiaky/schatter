package de.schatter.android

import android.media.AudioDeviceInfo
import androidx.compose.ui.test.junit4.v2.createComposeRule
import androidx.compose.ui.test.onRoot
import androidx.test.core.app.ApplicationProvider
import com.github.takahirom.roborazzi.captureRoboImage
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

/** Pictures of the voice stage, in screenshots/voice-*.png: for a person to look at, nothing is compared. */
@RunWith(RobolectricTestRunner::class)
@GraphicsMode(GraphicsMode.Mode.NATIVE)
@Config(sdk = [36], qualifiers = "w411dp-h891dp-xhdpi", application = android.app.Application::class)
class VoiceScreenshots {
    @get:Rule(order = Apps.FIRST) val apps = Apps()
    @get:Rule val compose = createComposeRule()

    private val phone = intArrayOf(AudioDeviceInfo.TYPE_BUILTIN_SPEAKER, AudioDeviceInfo.TYPE_BUILTIN_EARPIECE)
    private val few = listOf(Voices.one(Water.gus), Voices.one(Water.olivia), Voices.one(Water.mei, more = ""","muted":true"""), Voices.one(Water.tide, more = ""","listen_only":true"""))
    private val said = Water.log(Water.LOUNGE, listOf(
        Water.message(1, Water.mei, "The wind turns at noon."),
        Water.message(2, Water.olivia, "Then we go before. Come in and talk?"),
    ).map { it.replace(Water.GENERAL, Water.LOUNGE) })

    private fun shot(name: String, vararg updates: String, theme: String = "moss-dark", devices: IntArray = phone, settings: (Settings) -> Settings = { it }, before: (AppState) -> Unit) {
        Voices.allowMicrophone()
        Voices.devices(*devices)
        val door = ScriptDoor()
        val app = Water.app(ApplicationProvider.getApplicationContext(), door)
        app.store.set { settings(it.copy(theme = theme, language = "en")) }
        var done = false
        app.core.onPin = { _, _, _ -> done = true }
        for (u in updates.toList() + said + Water.online()) door.tell(u)
        val until = System.currentTimeMillis() + 5000
        while (!done && System.currentTimeMillis() < until) Thread.sleep(5)
        before(app)
        compose.setContent { Root(app) }
        compose.mainClock.advanceTimeBy(1000)
        compose.waitForIdle()
        compose.onRoot().captureRoboImage("screenshots/voice-$name.png")
    }

    private fun lounge(app: AppState) = app.open(Water.URL, Water.LOUNGE)
    private fun page(app: AppState) = app.nav.to(Place.Call)

    private val state = Voices.state(few)
    private val on = arrayOf(state, Voices.call(), Voices.speaking(Water.olivia), Voices.link(38f, 0.002f))

    @Test fun outside() = shot("outside", Voices.state(few.drop(1)), before = ::lounge)
    @Test fun empty() = shot("empty", Voices.state(emptyList()), theme = "dawn", before = ::lounge)
    @Test fun inside() = shot("inside", *on, before = ::lounge)
    @Test fun insideLight() = shot("inside-light", *on, theme = "moss-light", before = ::lounge)
    @Test fun bar() = shot("bar", *on, before = { })
    @Test fun barLight() = shot("bar-paper", *on, theme = "paper", before = { })
    @Test fun panel() = shot("panel", *on, before = { it.nav.drawer = Nav.Drawer.NAV })
    @Test fun panelEnded() = shot("panel-ended", state, Voices.call("idle", why = "voice.err.connectFailed"), before = { it.nav.drawer = Nav.Drawer.NAV })
    @Test fun call() = shot("call", *on, settings = { it.copy(volumes = mapOf(Water.olivia to 1.4f, Water.mei to 0.6f)) }, before = ::page)
    @Test fun callContrast() = shot("call-contrast", *on, theme = "contrast-dark", before = ::page)
    @Test fun callPush() = shot("call-push", state, Voices.call(deafened = true), Voices.link(260f, 0.12f), theme = "plum", settings = { it.copy(mode = "ptt") }, before = ::page)
    @Test fun routes() = shot("routes", *on, theme = "tide", devices = phone + AudioDeviceInfo.TYPE_WIRED_HEADSET + AudioDeviceInfo.TYPE_BLE_HEADSET) { page(it); it.nav.up(Place.Routes) }
    @Test fun elsewhere() = shot("elsewhere", *on, theme = "tide", before = { it.open(Water.URL, Water.QUIET) })
    @Test fun noText() = shot("no-text", Voices.state(few.drop(1)) { it.replace("\"voice_text\",", "") }, theme = "slate", before = ::lounge)

    private val sharing = Voices.state(few.take(2) + listOf(
        Voices.one(Water.mei, more = ""","screen":true,"title":"Charts for Friday","viewers":["${Water.olivia}","${Water.gus}"]"""),
        Voices.one(Water.jonas, more = ""","deafened":true,"muted":true"""),
    ))
    @Test fun screen() = shot("screen", sharing, Voices.call(), before = ::lounge)
    @Test fun callScreen() = shot("call-screen", sharing, Voices.call(muted = true), theme = "oxblood", before = ::page)

    private val people = listOf(Water.mei, Water.olivia, Water.jonas, Water.tide)
    private fun filming(n: Int, screen: Boolean = false) = Voices.state(
        listOf(Voices.one(Water.gus)) + people.take(n).mapIndexed { i, user ->
            Voices.one(user, more = ""","camera":true""" + if (screen && i == 0) ""","screen":true,"title":"Charts for Friday"""" else "")
        },
    )
    private fun stills(n: Int) = people.take(n).mapIndexed { i, user -> Voices.still(user, 130f + i * 70f) }.toTypedArray()
    @Test fun camera() = shot("camera", filming(1), Voices.call(), *stills(1), before = ::lounge)
    @Test fun cameras() = shot("cameras", filming(4), Voices.call(), Voices.speaking(Water.mei), *stills(4), before = ::lounge)
    @Test fun camerasCall() = shot("cameras-call-de", filming(4), Voices.call(), *stills(4), theme = "moss-light", settings = german, before = ::page)
    @Test fun camerasAndScreen() = shot("cameras-and-screen", filming(4, screen = true), Voices.call(), *stills(4), theme = "moss-light", before = ::lounge)

    @Config(qualifiers = "w360dp-h640dp-xhdpi")
    @Test fun camerasAndScreenSmall() = shot("cameras-and-screen-small", filming(4, screen = true), Voices.call(), *stills(4), theme = "moss-dark", settings = german, before = ::lounge)

    /** Many people, long names, German. */
    private val names = listOf("Maximiliane von und zu Hohenschwangau", "Bartholomäus-Friedrich", "Åse", "李小龍", "xX_Dunkler_Ritter_Xx", "Wolf", "Frau Dr. Schmidt-Rottluff", "Ida", "Enno", "Fritzi", "Lasse", "Ole", "Ragna", "Tjark")
    private val folk = names.mapIndexed { i, n -> (i + 10).toString().padStart(64, '7') to n }
    private val many = Voices.state(folk.mapIndexed { i, (id, _) -> Voices.one(id, more = if (i % 3 == 0) ""","muted":true""" else if (i == 1) ""","screen":true,"title":"Ein sehr langer Titel, der nirgends ganz hinpasst"""" else "") } + Voices.one(Water.gus)) {
        it.replace("\"members\":[", "\"members\":[" + folk.joinToString("") { (id, n) -> Water.member(id, n) + "," }).replace("\"Lounge\"", "\"Wohnzimmer am Ende des langen Flurs\"")
    }
    private val german: (Settings) -> Settings = { it.copy(language = "de") }
    @Test fun many() = shot("many-de", many, Voices.call(), Voices.speaking(folk[1].first, folk[3].first), settings = german, before = ::lounge)
    @Test fun callMany() = shot("call-many-de", many, Voices.call(status = "reconnecting"), theme = "moss-light", settings = german, before = ::page)
    @Config(qualifiers = "w360dp-h640dp-xhdpi", fontScale = 1.6f)
    @Test fun bigWriting() = shot("large-de", many, Voices.call(), theme = "slate", settings = german, before = ::lounge)
    @Config(qualifiers = "w360dp-h640dp-xhdpi", fontScale = 1.6f)
    @Test fun callBigWriting() = shot("call-large-de", many, Voices.call(), Voices.link(38f, 0f), settings = { german(it).copy(mode = "ptt") }, before = ::page)
    @Config(qualifiers = "w360dp-h640dp-xhdpi")
    @Test fun callSmall() = shot("call-small-de", *on, theme = "dawn", settings = german, before = ::page)
    @Config(qualifiers = "w360dp-h640dp-xhdpi")
    @Test fun small() = shot("small", Voices.state(few.drop(1)), before = ::lounge)
    @Config(qualifiers = "w800dp-h360dp-land-xhdpi")
    @Test fun lying() = shot("lying", *on, before = ::lounge)
    @Config(qualifiers = "w800dp-h360dp-land-xhdpi")
    @Test fun callLying() = shot("call-lying", *on, before = ::page)
}
