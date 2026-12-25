package de.schatter.android.platform

import android.Manifest
import android.app.Application
import android.app.Notification
import android.app.NotificationManager
import android.content.Intent
import android.content.pm.ServiceInfo
import android.media.AudioManager
import android.media.AudioTrack
import android.os.Build
import android.os.Looper
import android.os.PowerManager
import androidx.test.core.app.ApplicationProvider
import de.schatter.android.ScriptDoor
import de.schatter.android.Water
import de.schatter.android.core.Core
import de.schatter.android.ui.Words
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.SupervisorJob
import kotlinx.coroutines.cancel
import kotlinx.coroutines.flow.MutableStateFlow
import org.junit.After
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNotNull
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Before
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.Robolectric
import org.robolectric.RobolectricTestRunner
import org.robolectric.Shadows.shadowOf
import org.robolectric.annotation.Config
import org.robolectric.annotation.Implementation
import org.robolectric.annotation.Implements
import org.robolectric.shadows.ShadowAudioRecord
import org.robolectric.shadows.ShadowAudioTrack
import java.time.Duration
import java.util.concurrent.CountDownLatch
import java.util.concurrent.TimeUnit

/** Robolectric's own does not know samples that are floats. */
@Implements(AudioTrack::class)
class FloatTrack : ShadowAudioTrack() {
    @Implementation
    protected fun native_write_float(data: FloatArray, from: Int, size: Int, @Suppress("unused") format: Int, blocking: Boolean): Int {
        if (blocking && size == 1920 && data[from] == 0.25f) written.countDown()
        return size
    }

    companion object {
        @Volatile var written = CountDownLatch(0)
    }
}

/** A phone in a call: what follows from the core's word that there is one. */
@RunWith(RobolectricTestRunner::class)
@Config(sdk = [36], application = Application::class, shadows = [FloatTrack::class])
class PhoneVoiceTest {
    private class FakeSwitch : Switch {
        var there = listOf(speaker, earpiece)
        var now: Route? = null
        var running = false
        var no = emptySet<Route>()
        var tell: () -> Unit = {}
        val asked = mutableListOf<Route>()
        override fun start(changed: () -> Unit) { running = true; tell = changed }
        override fun stop() { running = false; now = null }
        override fun devices() = there
        override fun used() = now
        override fun use(route: Route): Boolean { asked += route; if (route in no) return false; now = route; return true }
    }

    private class Ends : SoundDoor {
        val heard = CountDownLatch(3)
        val played = CountDownLatch(3)
        @Volatile var last = 0f
        override fun mic(samples: FloatArray) { check(samples.size == 960); last = samples[959]; heard.countDown() }
        override fun speaker(out: FloatArray) { check(out.size == 1920); out.fill(0.25f); played.countDown() }
    }

    private companion object {
        /** Not [Water.state]: that asks the Rust core, which one Android in a run of tests can load and no second. */
        const val STATE = """{"area":"server","t":"state","server":"${Water.URL}","info":{"id":"f","name":"Still Water"},
            "channels":[{"id":"${Water.LOUNGE}","name":"Lounge","kind":"voice"},{"id":"${Water.QUIET}","name":"Quiet room","kind":"voice"}]}"""
    }

    private val app = ApplicationProvider.getApplicationContext<Application>()
    private val audio = app.getSystemService(AudioManager::class.java)
    private val door = ScriptDoor()
    private val core = Core(door)
    private val settings = MutableStateFlow(Settings(language = "en"))
    private val scope = CoroutineScope(SupervisorJob() + Dispatchers.Main.immediate)
    private val switch = FakeSwitch()
    private val ends = Ends()
    private val remarks = mutableListOf<String>()
    private lateinit var phone: PhoneVoice

    @Before
    fun start() {
        Words.load(app.assets)
        shadowOf(app.getSystemService(PowerManager::class.java)).setIsWakeLockLevelSupported(PowerManager.PROXIMITY_SCREEN_OFF_WAKE_LOCK, true)
        core.takeText(STATE)
        phone = PhoneVoice(app, core, settings, scope, ends, AudioRoute(switch)) { remarks += it }
    }

    @After
    fun stop() {
        call("idle")
        scope.cancel()
    }

    private fun allow() = shadowOf(app).grantPermissions(Manifest.permission.RECORD_AUDIO)
    private fun idle() = shadowOf(Looper.getMainLooper()).idle()
    private fun after(seconds: Long) = shadowOf(Looper.getMainLooper()).idleFor(Duration.ofSeconds(seconds))

    private fun call(status: String = "connected", muted: Boolean = false, deafened: Boolean = false, channel: String = Water.LOUNGE) {
        core.takeText("""{"area":"voice","t":"call","status":"$status","server":"${Water.URL}","channel":"$channel","muted":$muted,"deafened":$deafened,"watching":[]}""")
        idle()
    }

    /** What the core was told since the last time, without the gate. */
    private fun sent(): List<String> = door.sent.toList().also { door.sent.clear() }.filter { "\"gate\"" !in it }
        .map { Regex(""""t":"(\w+)".*?(?:"(?:on|muted)":(\w+))?}$""").find(it)!!.groupValues.drop(1).filter(String::isNotEmpty).joinToString(" ") }

    private fun focus(change: Int) {
        shadowOf(audio).lastAudioFocusRequest.listener.onAudioFocusChange(change)
        idle()
    }

    /** The mode another app puts the phone in: nothing this one sets changes it. */
    private fun mode(to: Int) {
        shadowOf(audio).lockMode(false)
        audio.mode = to
        shadowOf(audio).lockMode(true)
    }

    // ---------------------------------------------------------------- joining

    @Test
    fun theMicrophoneIsAskedForWhenJoining() {
        val asked = mutableListOf<List<String>>()
        phone.ask = { asked += it.toList() }
        phone.join(Water.URL, Water.LOUNGE)
        phone.join(Water.URL, Water.QUIET)
        assertEquals("one question at a time", listOf(listOf(Manifest.permission.RECORD_AUDIO, Manifest.permission.POST_NOTIFICATIONS)), asked)
        assertEquals(emptyList<String>(), sent())
        allow()
        phone.answered()
        assertTrue("the last one pressed", Water.QUIET in door.sent.single())
        assertEquals(listOf("join false"), sent())
        assertEquals(emptyList<String>(), remarks)
        phone.join(Water.URL, Water.LOUNGE)
        assertEquals("not asked again", 1, asked.size)
        assertEquals(listOf("join false"), sent())
    }

    @Test
    fun withoutItOneListensAndIsAskedAgainWhenUnmuting() {
        var asked = 0
        phone.ask = { asked++ }
        phone.join(Water.URL, Water.LOUNGE)
        phone.answered()
        assertEquals(listOf("join true"), sent())
        assertEquals(listOf("android.voice.noMic"), remarks)
        assertNotNull(Words.find(remarks[0]))
        call(muted = true)
        assertTrue(ends.played.await(10, TimeUnit.SECONDS))
        assertEquals("nothing recorded", 3, ends.heard.count)
        phone.mute(false)
        phone.answered()
        assertEquals("refused once more", emptyList<String>(), sent())
        phone.mute(false)
        allow()
        phone.answered()
        assertEquals(3, asked)
        assertEquals(listOf("mute false"), sent())
        assertTrue("and now it records", ends.heard.await(10, TimeUnit.SECONDS))
    }

    @Test
    fun aScreenThatGoesTakesItsQuestionWithIt() {
        var asked = 0
        phone.ask = { asked++ }
        phone.join(Water.URL, Water.LOUNGE)
        phone.ask = null
        phone.answered()
        assertEquals(emptyList<String>(), sent())
        phone.ask = { asked++ }
        phone.join(Water.URL, Water.LOUNGE)
        assertEquals(2, asked)
    }

    @Test
    fun joiningKeepsWhatIsMutedAndDoesNotJoinTwice() {
        allow()
        settings.value = settings.value.copy(joinMuted = true)
        phone.join(Water.URL, Water.LOUNGE)
        assertEquals(listOf("join true"), sent())
        call(muted = false)
        phone.join(Water.URL, Water.LOUNGE)
        assertEquals("one is in it", emptyList<String>(), sent())
        phone.join(Water.URL, Water.QUIET)
        assertEquals("moving is not joining", listOf("join false"), sent())
    }

    @Test
    fun whoMayNotSpeakIsNotAsked() {
        core.takeText(STATE.replace(""""name":"Lounge","kind":"voice"""", """"name":"Lounge","kind":"voice","can":["view"]"""))
        phone.ask = { error("asked") }
        phone.join(Water.URL, Water.LOUNGE)
        assertEquals(listOf("join true"), sent())
    }

    // ------------------------------------------------------------------ sound

    @Test
    @Config(sdk = [26, 31, 36])
    fun soundGoesBothWaysWhileTheCallIsOn() {
        allow()
        FloatTrack.written = CountDownLatch(3)
        ShadowAudioRecord.setSource(object : ShadowAudioRecord.AudioRecordSource {
            override fun readInFloatArray(audioData: FloatArray, offsetInFloats: Int, sizeInFloats: Int, isBlocking: Boolean): Int {
                val n = minOf(sizeInFloats, 700)
                audioData.fill(0.5f, offsetInFloats, offsetInFloats + n)
                return n
            }
        })
        try {
            call("connecting")
            assertTrue(ends.heard.await(10, TimeUnit.SECONDS))
            assertEquals("pieces make a whole", 0.5f, ends.last)
            assertTrue(ends.played.await(10, TimeUnit.SECONDS))
            assertTrue(FloatTrack.written.await(10, TimeUnit.SECONDS))
            assertEquals(AudioManager.MODE_IN_COMMUNICATION, audio.mode)
            assertTrue(threads().containsAll(listOf("schatter-player", "schatter-recorder")))
            call("idle")
            assertEquals(AudioManager.MODE_NORMAL, audio.mode)
            assertFalse(switch.running)
            assertEquals(Routes(), phone.routes.value)
            assertNotNull("others get the sound back", shadowOf(audio).lastAbandonedAudioFocusRequest)
            val until = System.currentTimeMillis() + 5000
            while (threads().isNotEmpty() && System.currentTimeMillis() < until) Thread.sleep(10)
            assertEquals("no thread is left", emptyList<String>(), threads())
        } finally {
            ShadowAudioRecord.clearSource()
        }
    }

    private fun threads() = Thread.getAllStackTraces().keys.map { it.name }.filter { it == "schatter-player" || it == "schatter-recorder" }.sorted()

    @Test
    fun theCoreIsToldWhatOfTheMicrophoneIsSent() {
        settings.value = settings.value.copy(mode = "ptt")
        idle()
        assertTrue("not without a call", door.sent.isEmpty())
        call()
        assertTrue(door.sent.single(), """"mode":"push","suppress":true,"threshold":-45""" in door.sent.single())
        door.sent.clear()
        settings.value = settings.value.copy(mode = "vad", noiseSuppression = false)
        idle()
        assertTrue(door.sent.single(), """"mode":"voice","suppress":false""" in door.sent.single())
    }

    // ------------------------------------------------------------------ hold

    @Test
    fun aCallOnThePhoneHoldsThisOneAndItComesBack() {
        allow()
        call(muted = false)
        phone.pick(earpiece)
        sent()
        focus(AudioManager.AUDIOFOCUS_LOSS_TRANSIENT)
        assertTrue(phone.held.value)
        assertEquals(listOf("deafen true"), sent())
        assertEquals(AudioManager.MODE_NORMAL, audio.mode)
        assertFalse("the phone's call is heard where it wants", switch.running)
        call(muted = true, deafened = true)
        focus(AudioManager.AUDIOFOCUS_GAIN)
        assertFalse(phone.held.value)
        assertEquals("as it was", listOf("deafen false", "mute false"), sent())
        assertEquals(AudioManager.MODE_IN_COMMUNICATION, audio.mode)
        assertEquals("where it was", earpiece, phone.routes.value.used)
    }

    @Test
    fun aPhoneThatRingsHoldsItAlsoWhereFocusSaysNothing() {
        call(muted = true)
        focus(AudioManager.AUDIOFOCUS_LOSS)
        assertFalse("music beside the call", phone.held.value)
        mode(AudioManager.MODE_RINGTONE)
        after(2)
        assertTrue(phone.held.value)
        call(muted = true, deafened = true)
        mode(AudioManager.MODE_IN_CALL)
        after(5)
        assertTrue(phone.held.value)
        sent()
        mode(AudioManager.MODE_NORMAL)
        after(2)
        assertFalse(phone.held.value)
        assertEquals("muted before, muted after", listOf("deafen false", "mute true"), sent())
    }

    @Test
    fun oneWhoWasDeafenedStaysSo() {
        call(muted = true, deafened = true)
        sent()
        focus(AudioManager.AUDIOFOCUS_LOSS_TRANSIENT)
        focus(AudioManager.AUDIOFOCUS_GAIN)
        assertEquals(emptyList<String>(), sent())
    }

    @Test
    fun thePersonCanTakeTheCallBack() {
        allow()
        call()
        for (how in listOf({ phone.mute(false) }, { call(muted = false, deafened = false) })) {
            focus(AudioManager.AUDIOFOCUS_LOSS_TRANSIENT)
            call(muted = true, deafened = true)
            assertTrue(phone.held.value)
            how()
            assertFalse(phone.held.value)
            call()
        }
    }

    @Test
    fun aCallThatEndsOnHoldLeavesNobodyDeafened() {
        call(muted = false)
        sent()
        focus(AudioManager.AUDIOFOCUS_LOSS_TRANSIENT)
        call("idle", muted = true, deafened = true)
        assertEquals(listOf("deafen true", "deafen false", "mute false"), sent())
        assertFalse(phone.held.value)
    }

    @Test
    fun aCallJoinedWhileThePhoneIsBusyBeginsOnHold() {
        shadowOf(audio).setNextFocusRequestResponse(AudioManager.AUDIOFOCUS_REQUEST_DELAYED)
        call()
        assertTrue(phone.held.value)
        assertFalse(switch.running)
        focus(AudioManager.AUDIOFOCUS_GAIN)
        assertFalse(phone.held.value)
        assertTrue(switch.running)
    }

    // ----------------------------------------------------------------- routes

    @Test
    fun theScreenGoesOffAtTheEar() {
        call()
        assertEquals(Routes(listOf(speaker, earpiece), speaker, speaker), phone.routes.value)
        val held = { phone.ear!!.isHeld }
        assertFalse(held())
        phone.pick(earpiece)
        assertTrue(held())
        switch.there += buds
        switch.tell()
        assertEquals(buds, phone.routes.value.used)
        assertFalse(held())
        phone.pick(earpiece)
        assertTrue(held())
        call("idle")
        assertFalse(held())
    }

    @Test
    fun aRouteThatIsRefusedIsPassedOver() {
        switch.there += buds
        switch.no = setOf(buds)
        call()
        assertEquals(listOf(buds, speaker), switch.asked)
        assertEquals(speaker, phone.routes.value.used)
        switch.no = emptySet()
        phone.pick(buds)
        assertEquals(buds, phone.routes.value.used)
    }

    // ---------------------------------------------------------------- service

    private fun texts(n: Notification) = listOf(Notification.EXTRA_TITLE, Notification.EXTRA_TEXT, Notification.EXTRA_SUB_TEXT).map { n.extras.getCharSequence(it)?.toString() } +
        n.actions.orEmpty().map { it.title.toString() }

    private fun shown() = shadowOf(app.getSystemService(NotificationManager::class.java)).getNotification(VoiceService.ID)

    @Test
    @Config(sdk = [26, 30, 31, 36])
    fun theServiceSaysWhereOneIsAndMutesAndLeaves() {
        allow()
        call("connecting")
        val start = shadowOf(app).nextStartedService
        assertEquals(VoiceService::class.java.name, start.component!!.className)
        val service = Robolectric.buildService(VoiceService::class.java, start).create().startCommand(0, 1)
        if (Build.VERSION.SDK_INT >= 30) assertEquals(ServiceInfo.FOREGROUND_SERVICE_TYPE_MICROPHONE, service.get().foregroundServiceType)
        assertEquals(listOf("Lounge", "Connecting to voice…", "Still Water", "Mute", "Leave voice"), texts(shadowOf(service.get()).lastForegroundNotification))
        call()
        assertEquals("In voice", texts(shown())[1])
        call(muted = true)
        assertEquals(listOf("In voice, muted", "Unmute"), texts(shown()).let { listOf(it[1], it[3]) })
        settings.value = settings.value.copy(language = "de")
        idle()
        assertEquals("Stummschaltung aufheben", texts(shown())[3])
        sent()
        for ((at, what) in listOf(0 to "mute false", 1 to "leave")) {
            shown().actions[at].actionIntent.send()
            idle()
            service.withIntent(shadowOf(app).nextStartedService).startCommand(0, 2)
            assertEquals(listOf(what), sent())
        }
        call("idle")
        assertEquals(VoiceService::class.java.name, shadowOf(app).nextStoppedService.component!!.className)
        service.destroy()
    }

    @Test
    fun whoOnlyListensHasAServiceWithoutTheMicrophone() {
        call(muted = true)
        val service = Robolectric.buildService(VoiceService::class.java, Intent()).create().startCommand(0, 1)
        assertEquals(ServiceInfo.FOREGROUND_SERVICE_TYPE_MEDIA_PLAYBACK, service.get().foregroundServiceType)
        assertEquals("no unmuting from here", listOf("Leave voice"), texts(shadowOf(service.get()).lastForegroundNotification).drop(3))
        service.destroy()
    }

    @Test
    fun aPhoneThatRefusesTheServiceEndsNothing() {
        allow()
        call()
        shadowOf(app).clearStartedServices()
        val service = Robolectric.buildService(VoiceService::class.java, Intent()).create()
        shadowOf(service.get()).setThrowInStartForeground(android.app.ForegroundServiceStartNotAllowedException("in the background"))
        service.startCommand(0, 1)
        assertTrue(shadowOf(service.get()).isStoppedBySelf)
        assertNull(shown())
        service.destroy()
        phone.front()
        assertNotNull("tried again once the app is on the screen", shadowOf(app).nextStartedService)
    }

    @Test
    fun aPressAfterTheCallDoesNothing() {
        val service = Robolectric.buildService(VoiceService::class.java, Intent().setAction(VoiceService.UNMUTE)).create().startCommand(0, 1)
        assertTrue(shadowOf(service.get()).isStoppedBySelf)
        assertEquals(emptyList<String>(), sent())
        service.destroy()
    }

    @Test
    fun everythingItSaysHasWords() {
        val keys = Route.Kind.entries.map { it.word } + listOf("held", "noMic", "connecting", "reconnecting", "muted", "on").map { "android.voice.$it" } +
            listOf("sidebar.voice.stateDeafened", "voice.media.inUse", "voice.media.noDevice")
        assertEquals(emptyList<String>(), keys.filter { Words.find(it) == null })
    }
}
