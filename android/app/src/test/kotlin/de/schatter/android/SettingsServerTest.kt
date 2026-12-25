package de.schatter.android

import org.junit.Rule
import android.app.Application
import android.graphics.Bitmap
import androidx.test.core.app.ApplicationProvider
import de.schatter.android.core.Server
import de.schatter.android.core.Status
import de.schatter.android.platform.OwnPictures
import de.schatter.android.platform.prepareAvatar
import de.schatter.android.platform.prepareCard
import de.schatter.android.platform.sha256
import kotlinx.coroutines.launch
import kotlinx.coroutines.runBlocking
import org.junit.After
import org.junit.Assert.assertEquals
import org.junit.Assert.assertTrue
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.RobolectricTestRunner
import org.robolectric.Shadows.shadowOf
import org.robolectric.annotation.Config
import org.robolectric.annotation.GraphicsMode
import java.io.ByteArrayOutputStream
import java.nio.file.Files

/** What the profile sends is what the real server takes: name, picture, card, and another identity. */
@RunWith(RobolectricTestRunner::class)
@GraphicsMode(GraphicsMode.Mode.NATIVE)
@Config(sdk = [36], application = Application::class)
class SettingsServerTest {
    @get:Rule(order = Apps.FIRST) val apps = Apps()
    private val data = Files.createTempDirectory("schatter-settings").toFile()
    private val process = ProcessBuilder(
        System.getProperty("schatter.server"), "--listen", "127.0.0.1:0", "--voice-port", "0", "--voice-ip", "127.0.0.1",
        "--data-dir", data.path, "--guest-mode", "off",
    ).redirectErrorStream(true).apply { environment()["NO_COLOR"] = "1" }.start()
    private val app = AppState(ApplicationProvider.getApplicationContext<Application>(), seal = OpenSeal)

    @After
    fun stop() {
        app.close()
        process.destroy()
        data.deleteRecursively()
    }

    private fun until(what: String, holds: (Server) -> Boolean) {
        val end = System.currentTimeMillis() + 20_000
        while (app.core.servers.value.none(holds)) {
            check(System.currentTimeMillis() < end) { "$what: ${app.core.servers.value.map { listOf(it.status, it.why, it.me) }}" }
            shadowOf(android.os.Looper.getMainLooper()).idle()
            Thread.sleep(10)
        }
    }

    @Test
    fun theServerTakesWhatTheProfileSends() = runBlocking {
        val out = process.inputStream.bufferedReader()
        val claim = generateSequence { out.readLine() }.firstNotNullOf { Regex("""https?://\S+#claim=\S+""").find(it)?.value }
        Thread { out.forEachLine { } }.apply { isDaemon = true }.start()

        val gus = app.core.newIdentity("Gus").getOrThrow()
        app.setIdentities(listOf(gus))
        val photo = ByteArrayOutputStream().also { Bitmap.createBitmap(1200, 900, Bitmap.Config.ARGB_8888).apply { eraseColor(0xff27506b.toInt()) }.compress(Bitmap.CompressFormat.JPEG, 90, it) }.toByteArray()
        val face = prepareAvatar(photo, app.ownPictures.limits(gus.id, OwnPictures.AVATAR))
        // Chosen before there is any server: the first login brings it.
        app.ownPictures.set(gus.id, OwnPictures.AVATAR, face)
        val link = app.core.link(claim).getOrThrow()
        app.join(link.address, link.invite, link.claim)
        until("the picture") { it.status == Status.READY && it.me?.avatar == sha256(face) }

        val band = prepareCard(photo, app.ownPictures.limits(gus.id, OwnPictures.CARD))
        app.ownPictures.set(gus.id, OwnPictures.CARD, band)
        assertTrue(app.rename(gus.id, "Gustav"))
        until("card and name") { it.me?.card == sha256(band) && it.me?.name == "Gustav" }

        // Three changes at once are as many as it takes: the fourth it refuses, and that is said.
        app.scope.launch { app.ownPictures.set(gus.id, OwnPictures.AVATAR, null) }
        until("the refusal") { app.nav.remark != null }
        assertEquals(sha256(face), app.core.servers.value.single().me?.avatar)
        // Five seconds later it takes one more.
        Thread.sleep(5200)
        app.ownPictures.set(gus.id, OwnPictures.AVATAR, null)
        until("no picture") { it.me != null && it.me?.avatar == null }

        // To the server another identity is someone else, who has no invite; and forgotten, the first is back.
        val other = app.core.newIdentity("Work").getOrThrow()
        app.keepIdentity(other)
        app.use(link.address, other.id)
        until("someone else") { it.status == Status.NEEDS_INVITE }
        app.forgetIdentity(other.id)
        until("the first again") { it.status == Status.READY && it.me?.id == gus.id }
        assertEquals("Gustav", app.identities.value.single().name)
    }
}
