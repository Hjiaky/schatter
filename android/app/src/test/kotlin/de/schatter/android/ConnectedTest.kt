package de.schatter.android

import android.app.NotificationManager
import android.content.Context
import android.content.Intent
import android.content.pm.ServiceInfo
import android.os.Looper
import androidx.test.core.app.ApplicationProvider
import de.schatter.android.platform.ConnectedService
import de.schatter.android.platform.NotifyActions
import de.schatter.android.platform.StartAgain
import de.schatter.android.ui.Place
import de.schatter.android.ui.Words
import org.junit.After
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNotNull
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Rule
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.Robolectric
import org.robolectric.RobolectricTestRunner
import org.robolectric.Shadows.shadowOf
import org.robolectric.annotation.Config

/** Staying connected: only as the person chose, and said once. */
@RunWith(RobolectricTestRunner::class)
@Config(sdk = [36], application = WaterApp::class)
class ConnectedTest {
    private val context = ApplicationProvider.getApplicationContext<WaterApp>()
    @get:Rule(order = Apps.FIRST) val apps = Apps()
    private val app = context.state.also { a -> a.store.set { it.copy(language = "en") }; Words.use("en") }

    @After fun down() { ConnectedService.up = false }

    private fun idle() = shadowOf(Looper.getMainLooper()).idle()
    private fun started(): Intent? = shadowOf(context).nextStartedService
    private fun until(what: () -> Boolean) {
        val end = System.currentTimeMillis() + 5000
        while (!what()) { check(System.currentTimeMillis() < end) { "it did not come" }; Thread.sleep(3); idle() }
    }

    @Test fun offUnlessChosen() {
        app.connected.inFront.value = true
        idle()
        assertNull(started())
        app.store.set { it.copy(stayConnected = true) }
        idle()
        assertEquals(ConnectedService::class.java.name, started()?.component?.className)
    }

    @Test fun theServiceSaysThatItIsThereAndStopsWhenTold() {
        app.store.set { it.copy(stayConnected = true) }
        val service = Robolectric.buildService(ConnectedService::class.java).create().startCommand(0, 1)
        idle()
        val shadow = shadowOf(service.get())
        assertTrue(ConnectedService.up)
        assertEquals(ServiceInfo.FOREGROUND_SERVICE_TYPE_SPECIAL_USE, service.get().foregroundServiceType)
        val shown = shadow.lastForegroundNotification
        assertEquals("Connected to 1 server", shown.extras.getString("android.title"))
        assertEquals("staying", shown.channelId)
        assertEquals(NotificationManager.IMPORTANCE_LOW, context.getSystemService(NotificationManager::class.java).getNotificationChannel("staying").importance)
        app.connected.online.value = false
        idle()
        assertEquals("No network", context.getSystemService(NotificationManager::class.java).activeNotifications.single { it.id == ConnectedService.ID }.notification.extras.getString("android.title"))
        // "Stop" is the choice taken back, not a pause.
        shown.actions.single().actionIntent.send()
        idle()
        assertFalse(app.store.settings.value.stayConnected)
        assertNotNull(shadowOf(context).nextStoppedService)
        service.destroy()
        assertFalse(ConnectedService.up)
    }

    @Test fun notWantedAnyMoreItEndsItself() {
        val service = Robolectric.buildService(ConnectedService::class.java).create().startCommand(0, 1)
        assertTrue(shadowOf(service.get()).isStoppedBySelf)
        assertFalse(ConnectedService.up)
    }

    @Test fun afterThePhoneWasStartedOnlyWhereItWasChosen() {
        val boot = Intent(Intent.ACTION_BOOT_COMPLETED)
        StartAgain().onReceive(context, boot)
        idle()
        assertNull(started())
        app.store.set { it.copy(stayConnected = true) }
        idle()
        while (started() != null) continue
        StartAgain().onReceive(context, boot)
        assertNotNull(started())
        StartAgain().onReceive(context, Intent("something else"))
        assertNull(started())
    }

    @Test fun backOnTheNetworkWhatWasGivenUpOnIsTriedToo() {
        context.door.tell("""{"area":"server","t":"status","server":"${Water.URL}","status":"unreachable","why":"core.conn.unreachable","tries":8,"changed":false}""")
        until { app.core.server(Water.URL)?.ready == false }
        context.door.sent.clear()
        app.connected.wake()
        assertTrue(context.door.sent.any { "\"wake\"" in it })
        // The engine tries them all by that alone (android/rust/src/engine.rs); asked twice it would connect twice.
        assertFalse(context.door.sent.any { "\"retry\"" in it })
    }

    @Test fun howItIsIsToldOnceAndNotAtTheFirstStart() {
        val front = app.connected.inFront
        // The first start, with something unread already: nothing is asked.
        front.value = true
        idle()
        assertEquals(emptyList<Place>(), app.nav.sheets)
        front.value = false
        idle()
        front.value = true
        idle()
        assertEquals(listOf<Place>(Place.WhileAway), app.nav.sheets)
        app.nav.down()
        front.value = false
        idle()
        front.value = true
        idle()
        assertEquals("once", emptyList<Place>(), app.nav.sheets)
    }

    @Test fun whoStaysConnectedIsToldNothing() {
        app.store.set { it.copy(stayConnected = true) }
        for (on in listOf(true, false, true)) { app.connected.inFront.value = on; idle() }
        assertEquals(emptyList<Place>(), app.nav.sheets)
        assertFalse(context.getSharedPreferences("connected", Context.MODE_PRIVATE).getBoolean("told", false))
        // The action of a receiver nobody else can reach.
        assertFalse(context.packageManager.getReceiverInfo(android.content.ComponentName(context, NotifyActions::class.java), 0).exported)
    }
}
