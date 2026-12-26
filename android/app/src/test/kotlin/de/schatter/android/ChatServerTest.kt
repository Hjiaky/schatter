package de.schatter.android

import de.schatter.android.core.Core
import de.schatter.android.core.Log
import de.schatter.android.core.Status
import kotlinx.coroutines.flow.first
import kotlinx.coroutines.flow.mapNotNull
import kotlinx.coroutines.runBlocking
import kotlinx.coroutines.withTimeout
import org.junit.After
import org.junit.Assert.assertEquals
import org.junit.Assert.assertNotNull
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Before
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.RobolectricTestRunner
import org.robolectric.annotation.Config
import java.io.File
import java.nio.file.Files

/** An open channel with the real core and server: what Kotlin holds after the core told only what changed. */
@RunWith(RobolectricTestRunner::class)
@Config(sdk = [36], application = android.app.Application::class)
class ChatServerTest {
    private lateinit var server: Process
    private lateinit var data: File
    private lateinit var claim: String
    private val core = Core()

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
    }

    @After
    fun stop() {
        core.stop()
        server.destroy()
        data.deleteRecursively()
    }

    @Test
    fun whatIsSaidIsHeldAsTheServerHasIt() = runBlocking {
        val gus = core.newIdentity("Gus").getOrThrow()
        assertNull(core.start(listOf(gus), emptyList(), data.resolve("cache").path))
        val link = core.link(claim).getOrThrow()
        core.add(link.address, link.invite, link.claim)
        withTimeout(20_000) {
            val s = core.servers.mapNotNull { all -> all.firstOrNull { it.status == Status.READY && it.info != null } }.first()
            val general = s.channels.first { it.name == "general" }.id
            suspend fun log(which: (Log) -> Boolean) = core.servers.mapNotNull { all -> all.first().logs[general]?.takeIf(which) }.first()

            core.chat.open(s.address, general)
            log { it.loaded }
            for (text in listOf("one", "two", "three")) core.chat.say(s.address, general, text)
            val said = log { it.messages.size == 3 }
            assertEquals(listOf("one", "two", "three"), said.messages.map { it.content })
            core.servers.first { it.first().unsent.isEmpty() }

            val (one, two) = said.messages
            core.chat.react(s.address, general, one.id, "👍", true)
            core.chat.edit(s.address, general, one.id, "one, *again*")
            core.chat.delete(s.address, general, two.id)
            val now = log { l -> l.messages.size == 2 && l.messages[0].let { it.edit != null && it.reactions.isNotEmpty() } }
            assertEquals(listOf("one, *again*", "three"), now.messages.map { it.content })
            assertTrue(now.messages.all { it.verified })

            core.chat.read(s.address, general, now.messages.last().seq)
            core.servers.first { it.first().channel(general)?.readSeq == now.messages.last().seq }

            // Refused: there with the reason, and gone when it is let go of.
            core.chat.say(s.address, general, "x".repeat(5000))
            val refused = core.servers.mapNotNull { all -> all.first().unsent.firstOrNull { it.failed != null } }.first()
            assertNotNull(refused.failed)
            core.chat.discard(s.address, refused)
            core.servers.first { it.first().unsent.isEmpty() }
            Unit
        }
    }
}
