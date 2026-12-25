package de.schatter.android

import org.junit.Rule
import android.content.Context
import androidx.test.core.app.ApplicationProvider
import de.schatter.android.core.Message
import de.schatter.android.core.Server
import de.schatter.android.core.Status
import de.schatter.android.core.text
import de.schatter.android.ui.chat.Pick
import kotlinx.coroutines.async
import kotlinx.coroutines.flow.first
import kotlinx.coroutines.runBlocking
import kotlinx.coroutines.withTimeout
import kotlinx.serialization.json.put
import kotlinx.serialization.json.putJsonObject
import org.junit.After
import org.junit.Assert.assertEquals
import org.junit.Assert.assertTrue
import org.junit.Before
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.RobolectricTestRunner
import org.robolectric.Shadows
import org.robolectric.annotation.Config
import java.io.File
import java.nio.file.Files

/** What the composer writes, through the real server to somebody else, whose core checks the signature. */
@RunWith(RobolectricTestRunner::class)
@Config(sdk = [36], application = android.app.Application::class)
class ComposerServerTest {
    @get:Rule(order = Apps.FIRST) val apps = Apps()
    private lateinit var server: Process
    private lateinit var data: File
    private lateinit var claim: String
    private lateinit var app: AppState

    @Before
    fun start() {
        data = Files.createTempDirectory("schatter-android").toFile()
        server = ProcessBuilder(
            System.getProperty("schatter.server"), "--listen", "127.0.0.1:0", "--voice-port", "0", "--voice-ip", "127.0.0.1",
            "--data-dir", data.path, "--guest-mode", "off",
        ).redirectErrorStream(true).apply { environment()["NO_COLOR"] = "1" }.start()
        val out = server.inputStream.bufferedReader()
        claim = generateSequence { out.readLine() }.firstNotNullOf { Regex("""https?://\S+#claim=\S+""").find(it)?.value }
        Thread { out.forEachLine { } }.apply { isDaemon = true }.start()
        app = AppState(ApplicationProvider.getApplicationContext<Context>(), seal = OpenSeal)
    }

    @After
    fun stop() {
        app.close()
        server.destroy()
        data.deleteRecursively()
    }

    private suspend fun <T : Any> until(address: String, what: (Server) -> T?): T {
        while (true) {
            // The main thread is this one: what waits for it has to run.
            Shadows.shadowOf(android.os.Looper.getMainLooper()).idle()
            app.core.server(address)?.let(what)?.let { return it }
            kotlinx.coroutines.delay(20)
        }
    }

    @Test
    fun aReplyAndAnEditArriveSigned() = runBlocking {
        withTimeout(20_000) {
            val gus = app.core.newIdentity("Gus").getOrThrow()
            val olivia = app.core.newIdentity("Olivia").getOrThrow()
            app.setIdentities(listOf(gus, olivia))
            val link = app.core.link(claim).getOrThrow()
            app.join(link.address, link.invite, link.claim)
            until(link.address) { s -> s.takeIf { it.status == Status.READY && it.info != null } }
            val general = until(link.address) { s -> s.channels.firstOrNull { it.name == "general" } }.id
            // Olivia comes by the server's other name, so that both are here at once.
            val made = async { app.core.frames.first { it.t == "invite" }.frame.text("code") }
            kotlinx.coroutines.yield()
            app.core.send("server", "act") { put("server", link.address); putJsonObject("action") { put("k", "invite_create") } }
            val invite = made.await()
            val hers = link.address.replace("localhost", "127.0.0.1")
            app.join(hers, invite, who = olivia.id)
            until(hers) { s -> s.takeIf { it.status == Status.READY && it.me?.id == olivia.id } }
            until(link.address) { s -> s.members[olivia.id] }

            app.core.chat.open(link.address, general)
            app.core.chat.open(hers, general)
            app.core.chat.say(hers, general, "Who is in?")
            val asked = until(link.address) { s -> s.logs[general]?.messages?.firstOrNull { it.content == "Who is in?" } }

            val composing = app.compose(link.address, general)
            composing.replyTo(asked)
            composing.picks = listOf(Pick("Olivia", olivia.id))
            composing.insert("Me, @Olivia. 🌊")
            assertTrue(composing.send())
            suspend fun atHers(which: (Message) -> Boolean) = until(hers) { s -> s.logs[general]?.messages?.firstOrNull(which) }
            val got = atHers { it.author == gus.id }
            assertTrue(got.verified)
            assertEquals("Me, <@${olivia.id}>. 🌊", got.content)
            assertEquals("""{"re":"${asked.id}","at":["${olivia.id}"]}""", got.meta)
            // The server read it the same way: in history it says whom it pinged.
            app.core.chat.newest(hers, general)
            atHers { it.id == got.id && it.ping }

            composing.edit(until(link.address) { s -> s.logs[general]?.messages?.firstOrNull { it.id == got.id } })
            assertEquals("Me, @Olivia. 🌊", composing.field.text.toString())
            composing.insert(" With cake.")
            assertTrue(composing.send())
            val edited = atHers { it.edit != null }
            assertTrue(edited.verified)
            assertEquals("Me, <@${olivia.id}>. 🌊 With cake.", edited.content)
            assertEquals(got.meta, edited.meta)

            app.core.chat.react(hers, general, got.id, "⛵", true)
            assertEquals("⛵", until(link.address) { s -> s.logs[general]?.messages?.firstOrNull { it.reactions.isNotEmpty() } }.reactions.single().e)
        }
    }
}
