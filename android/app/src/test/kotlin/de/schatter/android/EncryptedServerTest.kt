package de.schatter.android

import android.content.Context
import androidx.test.core.app.ApplicationProvider
import de.schatter.android.core.Server
import de.schatter.android.core.Status
import de.schatter.android.core.text
import de.schatter.android.platform.KeystoreSeal
import kotlinx.coroutines.async
import kotlinx.coroutines.flow.first
import kotlinx.coroutines.runBlocking
import kotlinx.coroutines.withTimeout
import kotlinx.serialization.json.put
import kotlinx.serialization.json.putJsonObject
import org.junit.After
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNotNull
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Before
import org.junit.Rule
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.RobolectricTestRunner
import org.robolectric.Shadows
import org.robolectric.annotation.Config
import java.io.File
import java.nio.file.Files

/**
 * An encrypted channel from the app's own calls down to the real server and back to somebody else,
 * and an app that is started again with the key its Keystore holds, or has lost.
 */
@RunWith(RobolectricTestRunner::class)
@Config(sdk = [36], application = android.app.Application::class)
class EncryptedServerTest {
    @get:Rule(order = Apps.FIRST) val apps = Apps()
    private val context = ApplicationProvider.getApplicationContext<Context>()
    private lateinit var server: Process
    private lateinit var data: File
    private lateinit var claim: String
    private lateinit var app: AppState

    @Before
    fun start() {
        FakeKeystore.install()
        data = Files.createTempDirectory("schatter-android").toFile()
        server = ProcessBuilder(
            System.getProperty("schatter.server"), "--listen", "127.0.0.1:0", "--voice-port", "0", "--voice-ip", "127.0.0.1",
            "--data-dir", data.path, "--guest-mode", "off", "--trial-encrypted-channels",
        ).redirectErrorStream(true).apply { environment()["NO_COLOR"] = "1" }.start()
        val out = server.inputStream.bufferedReader()
        claim = generateSequence { out.readLine() }.firstNotNullOf { Regex("""https?://\S+#claim=\S+""").find(it)?.value }
        Thread { out.forEachLine { } }.apply { isDaemon = true }.start()
        app = AppState(context, seal = KeystoreSeal())
    }

    @After
    fun stop() {
        app.close()
        server.destroy()
        data.deleteRecursively()
    }

    private fun turn() = Shadows.shadowOf(android.os.Looper.getMainLooper()).idle()

    private suspend fun <T : Any> until(address: String, what: (Server) -> T?): T {
        while (true) {
            // The main thread is this one: what waits for it has to run.
            turn()
            app.core.server(address)?.let(what)?.let { return it }
            kotlinx.coroutines.delay(20)
        }
    }

    private suspend fun open(address: String, channel: String, people: Int) =
        until(address) { s -> s.encrypted(channel)?.takeIf { it.access.open && it.readers.size == people && s.can("send", channel) } }

    private fun holds(dir: File, word: String) = dir.walkTopDown().filter(File::isFile).any { word in it.readBytes().toString(Charsets.ISO_8859_1) }

    @Test
    fun whatIsWrittenArrivesAndThePhoneComesBackToIt() = runBlocking {
        withTimeout(90_000) {
            val gus = app.core.newIdentity("Gus").getOrThrow()
            val olivia = app.core.newIdentity("Olivia").getOrThrow()
            app.setIdentities(listOf(gus, olivia))
            val link = app.core.link(claim).getOrThrow()
            val his = link.address
            app.join(his, link.invite, link.claim)
            until(his) { s -> s.takeIf { it.status == Status.READY && it.enc.devices.isNotEmpty() } }
            val made = async { app.core.frames.first { it.t == "invite" }.frame.text("code") }
            kotlinx.coroutines.yield()
            app.core.send("server", "act") { put("server", his); putJsonObject("action") { put("k", "invite_create") } }
            val invite = made.await()
            val hers = his.replace("localhost", "127.0.0.1")
            app.join(hers, invite, who = olivia.id)
            until(hers) { s -> s.takeIf { it.status == Status.READY && it.enc.devices.isNotEmpty() } }

            val press = async { app.makeEncrypted(his, "harbour") }
            until(his) { press.isCompleted.takeIf { it } }
            assertNull(press.await())
            val channel = app.nav.channels[his]!!
            open(his, channel, 1)
            val letIn = async { app.core.encrypted.letIn(his, channel, olivia.id) }
            until(his) { letIn.isCompleted.takeIf { it } }
            assertNull(letIn.await())
            open(hers, channel, 2)
            open(his, channel, 2)

            app.core.chat.open(hers, channel)
            val composing = app.compose(his, channel)
            composing.insert("the key is under the blue pot")
            assertTrue(composing.send())
            val got = until(hers) { s -> s.logs[channel]?.messages?.firstOrNull { it.author == gus.id } }
            assertEquals("the key is under the blue pot", got.content)
            assertTrue(got.verified)
            until(his) { s -> true.takeIf { s.unsent.isEmpty() } }
            assertFalse(holds(data, "blue pot"))

            // Started again: the same device, with what it could read.
            val key = app.core.server(his)!!.enc.devices.first { it.here }.key
            suspend fun again() {
                app.close()
                // A phone ends the process, and with it what the core still had open; here it takes a moment.
                kotlinx.coroutines.delay(1500)
                app = AppState(context, seal = KeystoreSeal())
            }
            again()
            assertEquals(channel, until(his) { s -> app.channelOf(s) })
            until(his) { s -> true.takeIf { s.enc.devices.any { it.here && it.key == key } } }
            open(his, channel, 2)
            app.core.chat.open(his, channel)
            until(his) { s -> s.logs[channel]?.messages?.firstOrNull { it.content == "the key is under the blue pot" } }
            assertFalse(app.store.devicesLost)

            // The Keystore no longer has the key: no crash, nothing open, another device that says so,
            // and that waits, since none of his is in the channel any more that could vouch for it.
            FakeKeystore.keys.remove("schatter-devices")
            again()
            assertTrue(app.store.devicesLost)
            val now = until(his) { s -> s.enc.devices.firstOrNull { it.here && it.key != key } }
            assertNotNull(now)
            until(his) { s -> s.encrypted(channel) ?: s.channel(channel) }
            val folder = context.noBackupFilesDir.resolve("devices")
            assertTrue(folder.exists())
            assertFalse(holds(folder, "harbour") || holds(folder, now.key) || holds(context.dataDir.resolve("shared_prefs"), "blue pot"))
        }
    }
}
