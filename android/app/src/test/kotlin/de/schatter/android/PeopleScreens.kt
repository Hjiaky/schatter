package de.schatter.android

import android.app.Application
import android.os.Looper
import androidx.compose.ui.test.junit4.v2.createComposeRule
import androidx.compose.ui.test.onNodeWithText
import androidx.compose.ui.test.onRoot
import androidx.compose.ui.test.performClick
import androidx.compose.ui.test.performScrollTo
import androidx.test.core.app.ApplicationProvider
import com.github.takahirom.roborazzi.captureRoboImage
import de.schatter.android.ui.Nav
import de.schatter.android.ui.Place
import de.schatter.android.ui.Root
import org.junit.Rule
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.RobolectricTestRunner
import org.robolectric.Shadows.shadowOf
import org.robolectric.RuntimeEnvironment
import org.robolectric.annotation.Config
import org.robolectric.annotation.GraphicsMode

/** Pictures of the list, the card and the pokes, in screenshots/people-*: for a person to look at. */
@RunWith(RobolectricTestRunner::class)
@GraphicsMode(GraphicsMode.Mode.NATIVE)
@Config(sdk = [36], qualifiers = "w411dp-h891dp-xhdpi", application = Application::class)
class PeopleScreens {
    @get:Rule(order = Apps.FIRST) val apps = Apps()
    @get:Rule val compose = createComposeRule()
    private val door = ScriptDoor()

    private fun shot(name: String, theme: String = "moss-dark", language: String = "en", large: Float = 1f, updates: List<String> = listOf(Crowd.state()), then: (AppState) -> Unit) {
        RuntimeEnvironment.setFontScale(large)
        val app = Water.app(ApplicationProvider.getApplicationContext(), door)
        app.store.set { it.copy(theme = theme, language = language) }
        tell(app, updates)
        then(app)
        compose.setContent { Root(app) }
        compose.mainClock.advanceTimeBy(1000)
        compose.waitForIdle()
        steps.forEach { it(); compose.mainClock.advanceTimeBy(500); compose.waitForIdle() }
        // The picture behind a card is painted away from the screen.
        Thread.sleep(400)
        shadowOf(Looper.getMainLooper()).idle()
        compose.waitForIdle()
        compose.onRoot().captureRoboImage("screenshots/people-$name.png")
    }

    private val steps = mutableListOf<() -> Unit>()

    private fun tell(app: AppState, updates: List<String>) {
        updates.forEach(door::tell)
        // The last one to come says that all have.
        door.tell("""{"area":"voice","t":"link","rtt":7.0}""")
        val until = System.currentTimeMillis() + 5000
        while (app.core.link.value.rtt != 7f) { check(System.currentTimeMillis() < until); Thread.sleep(5) }
    }

    private fun press(text: String) { steps += { compose.onNodeWithText(text).performScrollTo().performClick() } }
    private fun answer(vararg frames: String) { steps += { frames.forEach(door::tell); Thread.sleep(300) } }

    private fun card(name: String, user: String, theme: String = "moss-dark", language: String = "en", large: Float = 1f, updates: List<String> = listOf(Crowd.state())) =
        shot(name, theme, language, large, updates) { it.nav.up(Place.Person(Water.URL, user)) }

    private val voice = "[${Crowd.inVoice(Water.mei, ""","screen":true""")},${Crowd.inVoice(Crowd.anna)},${Crowd.inVoice(Water.gus)}]"

    @Test fun list() = shot("list", updates = listOf(Crowd.state(voice = voice))) { it.nav.drawer = Nav.Drawer.MEMBERS }
    @Test fun listLight() = shot("list-de-large", "paper", "de", 1.5f, listOf(Crowd.state(voice = voice))) { it.nav.drawer = Nav.Drawer.MEMBERS }
    @Test fun listGuests() {
        press("Guests — 2")
        shot("list-guests", "plum") { it.nav.drawer = Nav.Drawer.MEMBERS }
    }
    @Test fun listMany() {
        // Sorted away from the screen.
        steps += { Thread.sleep(1500); shadowOf(Looper.getMainLooper()).idle() }
        shot("list-many", "slate", updates = listOf(Crowd.state(members = Crowd.members(Crowd.me("owner")) + List(3000) { Water.member(Crowd.key(it + 0x10000), "Person $it", online = it % 3 == 0) }))) {
            it.nav.drawer = Nav.Drawer.MEMBERS
        }
    }

    @Test fun cardMember() = card("card-as-member", Water.mei, updates = listOf(Crowd.state("regular")))
    @Test fun cardGuest() = card("card-as-guest", Water.mei, "dawn", updates = listOf(Crowd.state("member")))
    private fun contact(name: String, theme: String, language: String, savedAs: String) = shot(name, theme, language) {
        it.store.contact(Water.mei, savedAs)
        it.nav.up(Place.Person(Water.URL, Water.mei))
    }
    @Test fun cardContact() = contact("card-contact", "moss-dark", "en", "Mei")
    @Test fun cardContactRenamed() = contact("card-contact-renamed-de", "moss-light", "de", "Mei-Lin")
    @Test fun cardOwn() = card("card-own", Water.gus, "tide")
    @Test fun cardBot() = card("card-bot", Water.tide, "moss-light", updates = listOf(Crowd.state("regular")))
    @Test fun cardGone() = card("card-gone", Crowd.key(0x9999), "contrast-dark")
    @Test fun cardInCall() = card("card-in-call", Water.mei, "oxblood", updates = listOf(Crowd.state("regular", voice = voice)) + Crowd.call(Water.mei))
    @Test fun cardInCallGerman() = card("card-in-call-de-large", Crowd.anna, "moss-light", "de", 1.6f, listOf(Crowd.state("mod", voice = voice)) + Crowd.call())

    @Test fun cardDetails() {
        press("Connection details")
        answer(
            Crowd.presence(Water.mei),
            Crowd.frame("""{"t":"member_info","info":{"user":"${Water.mei}","name":"Mei","status":"member","joined_at":1,"invite":"abc","invited_by":"${Water.olivia}"}}"""),
        )
        card("card-details", Water.mei, "slate", updates = listOf(Crowd.state(voice = voice)))
    }
    @Test fun cardDetailsGerman() {
        press("Verbindungsdetails")
        answer(Crowd.presence(Water.mei))
        card("card-details-de-large", Water.mei, "paper", "de", 1.5f, listOf(Crowd.state("regular", voice = voice)))
    }
    @Test fun cardModerate() {
        press("Moderation")
        card("card-moderation-owner", Water.mei, updates = listOf(Crowd.state(voice = voice)))
    }
    @Test fun cardModerateGerman() {
        press("Moderation")
        card("card-moderation-de", Crowd.lars, "dawn", "de", updates = listOf(Crowd.state("mod")))
    }
    @Test fun cardGroups() {
        press("Groups")
        card("card-groups", Crowd.anna, "plum")
    }

    @Test fun poke() = shot("poke", "moss-light") { it.nav.up(Place.Poke(Water.URL, Water.mei)) }
    @Test fun poked() = shot("poked", updates = listOf(Crowd.state(), Crowd.poke(1, Water.mei, "Are you coming? The boat leaves in ten minutes."))) {}
    @Test fun pokedMuch() = shot(
        "poked-flood-de-large", "paper", "de", 1.5f,
        listOf(Crowd.state()) + List(40) { Crowd.poke(it, listOf(Water.mei, Water.olivia, Crowd.anna, Water.jonas, Crowd.lars)[it % 5], "Nummer $it, und das ist eine längere Zeile, die umbricht") },
    ) {}
}
