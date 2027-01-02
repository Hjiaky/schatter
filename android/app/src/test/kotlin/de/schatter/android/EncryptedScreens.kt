package de.schatter.android

import android.content.Context
import androidx.compose.ui.test.hasContentDescription
import androidx.compose.ui.test.hasText
import androidx.compose.ui.test.junit4.v2.createComposeRule
import androidx.compose.ui.test.onRoot
import androidx.compose.ui.test.performClick
import androidx.compose.ui.test.performScrollTo
import androidx.compose.ui.test.performTextReplacement
import androidx.test.core.app.ApplicationProvider
import com.github.takahirom.roborazzi.captureRoboImage
import de.schatter.android.ui.Nav
import de.schatter.android.ui.Place
import de.schatter.android.ui.Root
import de.schatter.android.ui.Words
import de.schatter.android.ui.t
import org.junit.Rule
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.ParameterizedRobolectricTestRunner
import org.robolectric.RuntimeEnvironment
import org.robolectric.annotation.Config
import org.robolectric.annotation.GraphicsMode

/**
 * Every screen of encrypted channels, dark in English and light in German, and with large letters:
 * screenshots/encrypted-*.png, for a person to look at.
 */
@RunWith(ParameterizedRobolectricTestRunner::class)
@GraphicsMode(GraphicsMode.Mode.NATIVE)
@Config(sdk = [36], qualifiers = "w411dp-h891dp-xhdpi", application = android.app.Application::class)
class EncryptedScreens(private val theme: String, private val language: String, private val large: Float) {
    @get:Rule(order = Apps.FIRST) val apps = Apps()
    @get:Rule val compose = createComposeRule()
    private val door = ScriptDoor()
    private lateinit var app: AppState

    private fun show(name: String, state: String, log: String? = Harboured.log(), more: List<String> = emptyList(), open: String? = Harboured.ID, before: () -> Unit = {}, then: () -> Unit = {}) {
        RuntimeEnvironment.setFontScale(large)
        app = Water.app(ApplicationProvider.getApplicationContext<Context>(), door)
        app.store.set { it.copy(theme = theme, language = language) }
        Words.use(language)
        door.tell(state)
        log?.let(door::tell)
        more.forEach(door::tell)
        door.tell("""{"area":"voice","t":"link","rtt":1}""")
        until { app.core.link.value.rtt == 1f }
        if (open != null) app.open(Water.URL, open)
        before()
        compose.setContent { Root(app) }
        compose.waitForIdle()
        then()
        compose.mainClock.advanceTimeBy(1000)
        compose.waitForIdle()
        compose.onRoot().captureRoboImage("screenshots/encrypted-$name-$theme-$language${if (large > 1) "-large" else ""}.png")
    }

    private fun press(text: String) { compose.onNode(hasText(text)).let { runCatching { it.performScrollTo() }; it.performClick() }; compose.waitForIdle() }
    private val open = Harboured.state(Harboured.known(Harboured.channel()))
    private fun access(access: String, keeper: Boolean = true) = Harboured.state(Harboured.known(Harboured.channel(access, keeper = keeper)))

    @Test fun talk() = show("talk", open)

    @Test fun begins() = show(
        "begins", Harboured.state(Harboured.known(Harboured.channel(readers = Harboured.people.take(1)))), Harboured.log(emptyList(), "[]"),
    )

    @Test fun waits() = show(
        "waits", access("""{"is":"waiting"}"""),
        more = listOf("""{"area":"chat","t":"unsent","server":"${Water.URL}","messages":[{"id":"u1","channel":"${Harboured.ID}","content":"See you at six.","ts":${Water.AT + 600_000},"blocks":${NativeBlocks.of("See you at six.")}}]}"""),
    )

    @Test fun strangers() = show("strangers", access("""{"is":"unproven","strangers":["${Water.jonas}","${Water.tide}"]}"""))
    @Test fun setBack() = show("set-back", access("""{"is":"broken","why":"set_back"}"""))
    @Test fun removed() = show("removed", Harboured.state(Harboured.known(Harboured.channel(), out = "removed")))
    @Test fun noDevice() = show("no-device", Harboured.state(Harboured.known(Harboured.channel("""{"is":"waiting"}"""), devices = "", out = "removed"), row = false), log = null)
    @Test fun noDeviceList() = show(
        "no-device-list", Harboured.state(Harboured.known(Harboured.channel("""{"is":"waiting"}"""), devices = "", out = "removed"), row = false), log = null,
    ) { compose.runOnIdle { app.nav.drawer = Nav.Drawer.NAV } }
    @Test fun outside() = show("outside", Harboured.state(Harboured.known(), can = "[]"), log = null)
    @Test fun missing() = show("missing", Harboured.state(Harboured.known(Harboured.channel(missing = true)), row = false), log = null)
    @Test fun coming() = show("coming", Harboured.state(Harboured.known(Harboured.channel("""{"is":"waiting"}""")), row = false), log = null)
    @Test fun locked() = show("locked", Harboured.state(Harboured.known(devices = "", trouble = "locked"), row = false), log = null)

    @Test fun list() = show(
        "list",
        Harboured.state(Harboured.known(Harboured.channel(more = true), Harboured.channel(missing = true, name = "old harbour").replace(Harboured.ID, "c6".repeat(16))), more = ""","mentions":3"""),
        open = Water.GENERAL,
    ) { compose.runOnIdle { app.nav.drawer = Nav.Drawer.NAV } }

    private fun readers(known: String, name: String, then: () -> Unit = {}) = show(name, Harboured.state(known)) {
        compose.runOnIdle { app.nav.to(Place.Readers(Water.URL, Harboured.ID)) }
        compose.waitForIdle()
        then()
    }

    @Test fun who() = readers(Harboured.known(Harboured.channel()), "readers")
    @Test fun whoFurther() = readers(Harboured.known(Harboured.channel(readers = Harboured.people.take(2), waiting = listOf(Water.mei))), "readers-let-in") {
        compose.onNode(hasText(t("encrypted.letInWho"))).performScrollTo()
        compose.onNode(hasContentDescription("${t("encrypted.letIn")}: Jonas")).performScrollTo()
    }
    @Test fun letIn() = readers(Harboured.known(Harboured.channel(readers = Harboured.people.take(2))), "readers-asked") {
        compose.onNode(hasContentDescription("${t("encrypted.letIn")}: Jonas")).performScrollTo().performClick()
    }
    @Test fun whoIsNoKeeper() = readers(Harboured.known(Harboured.channel(keeper = false)), "readers-member")
    @Test fun repair() = readers(Harboured.known(Harboured.channel("""{"is":"broken","why":"rules"}""")), "repair") {
        compose.onNode(hasText(t("encrypted.repairWithout", "name" to "Mei"))).performScrollTo().performClick()
    }

    @Test fun made() = show("make", Harboured.state(Harboured.known(), row = false), open = Water.GENERAL) {
        compose.runOnIdle { app.nav.to(Place.ChannelSettings(Water.URL, null)) }
        compose.waitForIdle()
        compose.onNode(hasContentDescription(t("common.name"))).performTextReplacement("harbour")
        press("${t("encrypted.make")} (${t("encrypted.trial")})")
    }

    @Test fun devices() = show("devices", open) {
        // The settings are an identity's, so the server has to know this one.
        val own = app.identities.value[0].id
        door.tell(open.replace(Water.gus, own))
        until { app.core.server(Water.URL)!!.me?.id == own }
        compose.runOnIdle { app.nav.to(Place.Settings("profile")) }
        compose.waitForIdle()
        compose.onNode(hasContentDescription("${t("encrypted.ownRemove")}: ${t("encrypted.kind.desktop")} 2222·2222")).performScrollTo()
    }

    @Test fun newDevice() = show(
        "new-device",
        Harboured.state(Harboured.known(Harboured.channel(), devices = Harboured.device('1', "android", ""","here":true""") + "," + Harboured.device('9', "web"), new = "\"${"9".repeat(64)}\"")),
    )

    @Test fun lost() = show("lost", open, before = { app.store.devicesLost = true })

    @Test fun menu() = show("menu", open, open = Water.GENERAL) { compose.runOnIdle { app.nav.up(Place.ChannelMenu(Water.URL, Harboured.ID)) } }

    companion object {
        @JvmStatic @ParameterizedRobolectricTestRunner.Parameters(name = "{0} {1} {2}")
        fun looks() = listOf(arrayOf<Any>("moss-dark", "en", 1f), arrayOf<Any>("moss-light", "de", 1f), arrayOf<Any>("moss-dark", "de", 1.6f))
    }
}

/** A text as the core marks it up. */
private object NativeBlocks {
    fun of(text: String) = de.schatter.android.core.NativeDoor.ask("markup", text)
}
