package de.schatter.android

import android.content.Intent
import android.net.Uri
import androidx.test.core.app.ApplicationProvider
import de.schatter.android.ui.Place
import org.junit.After
import org.junit.Assert.assertEquals
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.Robolectric
import org.robolectric.RobolectricTestRunner
import org.robolectric.annotation.Config

/** What another app shares, from the system to the place that asks where it goes. */
@RunWith(RobolectricTestRunner::class)
@Config(sdk = [36], application = SchatterApp::class)
class ShareTest {
    private val state get() = ApplicationProvider.getApplicationContext<SchatterApp>().state

    @After
    fun stop() = state.close()

    @Test
    fun filesAndLinksGoTheirOwnWays() {
        val file = Uri.parse("content://other.app/bay.jpg")
        val screen = Robolectric.buildActivity(MainActivity::class.java, Intent(Intent.ACTION_SEND).setType("image/jpeg").putExtra(Intent.EXTRA_STREAM, file)).setup()
        assertEquals(listOf(Place.SendTo(listOf(file))), state.nav.sheets)
        assertEquals(null, state.nav.shared)
        state.nav.down()
        // Turned, it is not asked again.
        screen.recreate()
        assertEquals(emptyList<Place>(), state.nav.sheets)
        val several = Intent(Intent.ACTION_SEND_MULTIPLE).setType("*/*").putParcelableArrayListExtra(Intent.EXTRA_STREAM, arrayListOf(file, file))
        screen.newIntent(several)
        assertEquals(listOf(Place.SendTo(listOf(file, file))), state.nav.sheets)
        state.nav.down()
        screen.newIntent(Intent(Intent.ACTION_SEND).setType("text/plain").putExtra(Intent.EXTRA_TEXT, "https://chat.example/#invite=x"))
        assertEquals(emptyList<Place>(), state.nav.sheets)
        assertEquals("https://chat.example/#invite=x", state.nav.shared)
        screen.pause().stop().destroy()
    }
}
