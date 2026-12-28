package de.schatter.android

import androidx.compose.ui.semantics.SemanticsActions
import androidx.compose.ui.test.junit4.v2.createComposeRule
import androidx.compose.ui.test.onNodeWithContentDescription
import androidx.compose.ui.test.performScrollTo
import androidx.compose.ui.test.performSemanticsAction
import androidx.test.core.app.ApplicationProvider
import de.schatter.android.core.CallState
import de.schatter.android.core.CallStatus
import de.schatter.android.core.Core
import de.schatter.android.core.Member
import de.schatter.android.core.Server
import de.schatter.android.core.Status
import de.schatter.android.core.Tone
import de.schatter.android.core.VoiceState
import de.schatter.android.platform.Heard
import de.schatter.android.platform.Settings
import de.schatter.android.platform.Tones
import de.schatter.android.ui.Place
import de.schatter.android.ui.Root
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.cancel
import kotlinx.coroutines.flow.MutableStateFlow
import org.junit.After
import org.junit.Assert.assertEquals
import org.junit.Assert.assertTrue
import org.junit.Rule
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.RobolectricTestRunner
import org.robolectric.annotation.Config
import java.util.concurrent.LinkedBlockingQueue
import java.util.concurrent.TimeUnit

/** Which tones are heard when, and by which way. */
@RunWith(RobolectricTestRunner::class)
@Config(sdk = [36], application = android.app.Application::class)
class TonesTest {
    @get:Rule(order = Apps.FIRST) val apps = Apps()
    private val url = Water.URL
    private fun call(status: CallStatus = CallStatus.CONNECTED, channel: String = "c", muted: Boolean = false, deafened: Boolean = false) =
        CallState(status, url, channel, muted, deafened)

    private fun server(vararg there: VoiceState, status: Status = Status.READY) =
        Server(url, status = status, me = Member("me", "Gus"), voice = (there.toList() + VoiceState("me", "c")).associateBy { it.user })

    private fun Heard.hears(call: CallState, server: Server? = server()) = next(call, server).toList()

    @Test fun onesOwnCall() {
        val heard = Heard()
        assertEquals(emptyList<Tone>(), heard.hears(CallState()))
        assertEquals(emptyList<Tone>(), heard.hears(call(CallStatus.CONNECTING, muted = true)))
        assertEquals(listOf(Tone.JOIN), heard.hears(call(muted = true)))
        assertEquals(listOf(Tone.UNMUTE), heard.hears(call()))
        assertEquals(listOf(Tone.MUTE), heard.hears(call(muted = true)))
        // Deafening mutes too, and is one tone.
        heard.hears(call())
        assertEquals(listOf(Tone.DEAFEN), heard.hears(call(muted = true, deafened = true)))
        assertEquals(listOf(Tone.UNDEAFEN), heard.hears(call()))
        // Lost and found again is no news, another channel is.
        assertEquals(emptyList<Tone>(), heard.hears(call(CallStatus.RECONNECTING)))
        assertEquals(emptyList<Tone>(), heard.hears(call()))
        assertEquals(emptyList<Tone>(), heard.hears(call(CallStatus.CONNECTING, "d")))
        assertEquals(listOf(Tone.JOIN), heard.hears(call(channel = "d")))
        assertEquals(listOf(Tone.LEAVE), heard.hears(CallState()))
        // Given up before it was there: nobody left.
        heard.hears(call(CallStatus.CONNECTING))
        assertEquals(emptyList<Tone>(), heard.hears(CallState()))
        // Ended by the server while it was being found again.
        heard.hears(call())
        heard.hears(call(CallStatus.RECONNECTING))
        assertEquals(listOf(Tone.LEAVE), heard.hears(CallState(why = "voice.err.ended")))
    }

    @Test fun theOthers() {
        val olivia = VoiceState("olivia", "c")
        val mei = VoiceState("mei", "c")
        val heard = Heard()
        // Whoever is there already did not just come.
        assertEquals(listOf(Tone.JOIN), heard.hears(call(), server(olivia)))
        assertEquals(emptyList<Tone>(), heard.hears(call(), server(olivia.copy(muted = true))))
        assertEquals(listOf(Tone.JOIN), heard.hears(call(), server(olivia, mei)))
        assertEquals(listOf(Tone.STREAM), heard.hears(call(), server(olivia, mei.copy(screen = true))))
        assertEquals(emptyList<Tone>(), heard.hears(call(), server(olivia, mei)))
        assertEquals(listOf(Tone.LEAVE), heard.hears(call(), server(olivia, mei.copy(channel = "d"))))
        assertEquals(emptyList<Tone>(), heard.hears(call(), server(olivia, VoiceState("jonas", "d"))))
        // What a server says when it is back is no news, however soon it is looked at.
        heard.hears(call(CallStatus.RECONNECTING), server(olivia, status = Status.OFFLINE))
        assertEquals(emptyList<Tone>(), heard.hears(call(), server(mei)))
        assertEquals(listOf(Tone.LEAVE), heard.hears(call(), server()))
    }

    private val scope = CoroutineScope(Dispatchers.Unconfined)
    private val door = ScriptDoor()
    private val core = Core(door)
    private val settings = MutableStateFlow(Settings(cueVolume = 1f))
    private val rung = LinkedBlockingQueue<ShortArray>()
    private var told = false
    private val tones = Tones(core, settings, scope, { told }) { rung += it }

    @After fun stop() {
        scope.cancel()
        core.stop()
    }

    private fun sent() = synchronized(door.sent) { door.sent.filter { "\"tone\"" in it } }

    @Test fun throughTheCallOrAsANotification() {
        tones.play(Tone.POKE)
        val samples = rung.poll(5, TimeUnit.SECONDS)!!
        assertEquals("0.58 seconds", 27_841, samples.size)
        assertTrue(samples.maxOf { it.toInt() } in 14_000..16_500)
        assertEquals(emptyList<String>(), sent())

        core.takeText("""{"area":"voice","t":"call","status":"connected","server":"$url","channel":"c","muted":false,"deafened":false,"watching":[]}""")
        tones.play(Tone.MUTE)
        assertEquals(listOf("""{"area":"sounds","t":"tone","tone":"mute","volume":1.0}"""), sent())

        settings.value = Settings(sounds = false)
        tones.play(Tone.MUTE)
        settings.value = Settings(dnd = true)
        tones.play(Tone.MUTE)
        assertEquals(1, sent().size)
        assertEquals(0, rung.size)
    }

    @Test fun aPokeKnocksUnlessWhoeverPokesIsBlocked() {
        core.start(emptyList(), emptyList(), "")
        tones.watch()
        core.takeText(Water.online().replace("\"blocked\":[]", "\"blocked\":[\"mallory\"]"))
        val poke = { from: String -> core.takeText("""{"area":"server","t":"frame","server":"$url","frame":{"t":"poke","id":"1","from":"$from","ts":1,"text":"","sig":""}}""") }
        poke("mallory")
        // The notification of it rings, and that is enough.
        told = true
        poke("olivia")
        told = false
        assertEquals(null, rung.poll(300, TimeUnit.MILLISECONDS))
        // One knock for many at once.
        repeat(20) { poke("olivia") }
        assertEquals(27_841, rung.poll(5, TimeUnit.SECONDS)!!.size)
        assertEquals(null, rung.poll(300, TimeUnit.MILLISECONDS))
    }
}

/** The setting of how loud they are answers with one. */
@RunWith(RobolectricTestRunner::class)
@Config(sdk = [36], qualifiers = "w411dp-h891dp-xhdpi", application = android.app.Application::class)
class ToneVolumeTest {
    @get:Rule val compose = createComposeRule()

    @Test fun theToneOfSomeoneJoiningIsHeardAsLoudAsWasChosen() {
        val door = ScriptDoor()
        val app = Water.app(ApplicationProvider.getApplicationContext(), door)
        val call = { status: String -> """{"area":"voice","t":"call","status":"$status","server":"${Water.URL}","channel":"${Water.LOUNGE}","muted":false,"deafened":false,"watching":[]}""" }
        app.core.takeText(call("connecting"))
        app.nav.to(Place.Settings("voice"))
        compose.setContent { Root(app) }
        compose.onNodeWithContentDescription("Volume of these tones").performScrollTo().performSemanticsAction(SemanticsActions.SetProgress) { it(0.25f) }
        compose.waitForIdle()
        assertEquals(0.25f, app.store.settings.value.cueVolume)
        assertEquals(listOf("""{"area":"sounds","t":"tone","tone":"join","volume":0.25}"""), door.sent.filter { "\"tone\"" in it })
        app.core.takeText(call("idle"))
        compose.waitForIdle()
    }
}
