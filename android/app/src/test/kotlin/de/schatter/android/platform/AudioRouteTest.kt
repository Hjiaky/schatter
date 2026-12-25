package de.schatter.android.platform

import android.app.Application
import android.content.Intent
import android.media.AudioDeviceInfo
import android.media.AudioManager
import android.os.Looper
import androidx.test.core.app.ApplicationProvider
import de.schatter.android.platform.Route.Kind
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.RobolectricTestRunner
import org.robolectric.Shadows.shadowOf
import org.robolectric.annotation.Config
import org.robolectric.shadows.AudioDeviceInfoBuilder
import org.robolectric.util.ReflectionHelpers

/** How the phone itself is told where a call is heard, before Android 12 and since. */
@RunWith(RobolectricTestRunner::class)
@Config(application = Application::class)
@Suppress("DEPRECATION")
class AudioRouteTest {
    private val app = ApplicationProvider.getApplicationContext<Application>()
    private val audio = app.getSystemService(AudioManager::class.java)
    private val route = AudioRoute(app)
    private var ids = 10

    /** Robolectric gives every device the same id, and no name. */
    private fun device(type: Int): AudioDeviceInfo = AudioDeviceInfoBuilder.newBuilder().setType(type).build().also {
        val handle = Class.forName("android.media.AudioHandle").getDeclaredConstructor(Int::class.java).apply { isAccessible = true }.newInstance(ids++)
        val port = ReflectionHelpers.getField<Any>(it, "mPort")
        Class.forName("android.media.AudioPort").getDeclaredField("mHandle").apply { isAccessible = true }.set(port, handle)
        Class.forName("android.media.AudioPort").getDeclaredField("mName").apply { isAccessible = true }.set(port, "Buds")
    }

    private fun idle() = shadowOf(Looper.getMainLooper()).idle()
    private fun used() = route.routes.value.used?.kind
    private fun kinds() = route.routes.value.all.map { it.kind }
    private fun pick(kind: Kind) = route.pick(route.routes.value.all.first { it.kind == kind })

    @Test
    @Config(sdk = [31, 36])
    fun sinceAndroid12() {
        val phone = shadowOf(audio)
        val buds = device(AudioDeviceInfo.TYPE_BLUETOOTH_SCO)
        phone.setAvailableCommunicationDevices(listOf(device(AudioDeviceInfo.TYPE_BUILTIN_EARPIECE), device(AudioDeviceInfo.TYPE_BUILTIN_SPEAKER), device(AudioDeviceInfo.TYPE_TELEPHONY)))
        route.start()
        idle()
        assertEquals(listOf(Kind.SPEAKER, Kind.EARPIECE), kinds())
        assertEquals(Kind.SPEAKER, used())
        pick(Kind.EARPIECE)
        assertEquals(AudioDeviceInfo.TYPE_BUILTIN_EARPIECE, audio.communicationDevice!!.type)
        phone.addAvailableCommunicationDevice(buds, true)
        idle()
        assertEquals(Kind.BLUETOOTH, used())
        phone.removeAvailableCommunicationDevice(buds, true)
        idle()
        assertEquals("back to what was picked", Kind.EARPIECE, used())
        phone.lockCommunicationDevice(true)
        pick(Kind.SPEAKER)
        assertEquals("what the phone does, not what was asked", Kind.EARPIECE, used())
        phone.lockCommunicationDevice(false)
        route.stop()
        assertEquals(Routes(), route.routes.value)
        assertEquals(null, audio.communicationDevice)
    }

    @Test
    @Config(sdk = [26, 30])
    fun beforeAndroid12() {
        val phone = shadowOf(audio)
        phone.setIsBluetoothScoAvailableOffCall(true)
        val inside = listOf(device(AudioDeviceInfo.TYPE_BUILTIN_EARPIECE), device(AudioDeviceInfo.TYPE_BUILTIN_SPEAKER))
        // Music over Bluetooth is no way for a call.
        phone.setOutputDevices(inside + device(AudioDeviceInfo.TYPE_BLUETOOTH_A2DP))
        route.start()
        idle()
        assertEquals(listOf(Kind.SPEAKER, Kind.EARPIECE), kinds())
        assertTrue(audio.isSpeakerphoneOn)
        pick(Kind.EARPIECE)
        assertFalse(audio.isSpeakerphoneOn)
        assertEquals(Kind.EARPIECE, used())

        val buds = device(AudioDeviceInfo.TYPE_BLUETOOTH_SCO)
        phone.addOutputDevice(buds, true)
        idle()
        assertEquals(Kind.BLUETOOTH, route.routes.value.wanted?.kind)
        assertEquals("not connected yet", Kind.EARPIECE, used())
        sco(AudioManager.SCO_AUDIO_STATE_CONNECTED)
        assertEquals(Kind.BLUETOOTH, used())
        assertTrue(audio.isBluetoothScoOn)
        sco(AudioManager.SCO_AUDIO_STATE_DISCONNECTED)
        assertEquals(Kind.EARPIECE, used())

        phone.addOutputDevice(device(AudioDeviceInfo.TYPE_WIRED_HEADSET), true)
        idle()
        assertEquals(listOf(Kind.SPEAKER, Kind.WIRED, Kind.BLUETOOTH), kinds())
        assertEquals(Kind.WIRED, used())
        pick(Kind.SPEAKER)
        assertTrue(audio.isSpeakerphoneOn)
        route.stop()
        assertFalse(audio.isSpeakerphoneOn)
        assertFalse(audio.isBluetoothScoOn)
    }

    private fun sco(state: Int) {
        app.sendBroadcast(Intent(AudioManager.ACTION_SCO_AUDIO_STATE_UPDATED).putExtra(AudioManager.EXTRA_SCO_AUDIO_STATE, state))
        idle()
    }
}
