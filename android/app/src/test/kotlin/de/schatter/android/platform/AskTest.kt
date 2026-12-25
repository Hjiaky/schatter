package de.schatter.android.platform

import android.Manifest
import android.content.pm.PackageManager
import android.os.Looper
import androidx.test.core.app.ApplicationProvider
import de.schatter.android.MainActivity
import de.schatter.android.SchatterApp
import org.junit.After
import org.junit.Assert.assertEquals
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.Robolectric
import org.robolectric.RobolectricTestRunner
import org.robolectric.Shadows.shadowOf
import org.robolectric.annotation.Config

/** The system's question for the microphone, from the app to its screen and back. */
@RunWith(RobolectricTestRunner::class)
@Config(sdk = [36], application = SchatterApp::class)
class AskTest {
    private val state get() = ApplicationProvider.getApplicationContext<SchatterApp>().state

    @After
    fun stop() = state.core.stop()

    @Test
    fun theAnswerIsHeardAlsoByAScreenThatWasTurned() {
        val screen = Robolectric.buildActivity(MainActivity::class.java).setup()
        state.joinVoice("https://chat.example", "0".repeat(32))
        val asked = shadowOf(screen.get()).lastRequestedPermission
        assertEquals(Manifest.permission.RECORD_AUDIO, asked.requestedPermissions[0])
        screen.recreate()
        screen.get().onRequestPermissionsResult(asked.requestCode, asked.requestedPermissions, IntArray(asked.requestedPermissions.size) { PackageManager.PERMISSION_DENIED })
        shadowOf(Looper.getMainLooper()).idle()
        assertEquals("android.voice.noMic", state.nav.remark)
        assertTrue(state.phone.ask != null)
        screen.pause().stop()
        screen.get().finish()
        screen.destroy()
        assertNull("nobody left to ask", state.phone.ask)
    }
}
