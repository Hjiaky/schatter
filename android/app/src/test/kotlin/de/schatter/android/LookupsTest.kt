package de.schatter.android

import de.schatter.android.core.Core
import de.schatter.android.core.Lookups
import de.schatter.android.core.Original
import de.schatter.android.core.Server
import de.schatter.android.core.Status
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.SupervisorJob
import kotlinx.coroutines.asCoroutineDispatcher
import kotlinx.coroutines.cancel
import kotlinx.coroutines.delay
import kotlinx.coroutines.flow.first
import kotlinx.coroutines.flow.mapNotNull
import kotlinx.coroutines.runBlocking
import kotlinx.coroutines.withContext
import kotlinx.coroutines.withTimeout
import org.junit.After
import org.junit.Assert.assertEquals
import org.junit.Assert.assertNull
import org.junit.Before
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.RobolectricTestRunner
import org.robolectric.annotation.Config
import java.io.File
import java.nio.file.Files
import java.util.concurrent.Executors

/** What a row looks up, asked of the real server: the original of an answer, and who reacted. */
@RunWith(RobolectricTestRunner::class)
@Config(sdk = [36], application = android.app.Application::class)
class LookupsTest {
    private lateinit var server: Process
    private lateinit var data: File
    private lateinit var claim: String
    private val core = Core()
    private val one = Executors.newSingleThreadExecutor().asCoroutineDispatcher()
    private val scope = CoroutineScope(SupervisorJob() + one)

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
        scope.cancel()
        core.stop()
        server.destroy()
        data.deleteRecursively()
        one.close()
    }

    private suspend fun <T : Any> seen(what: (Server) -> T?): T = core.servers.mapNotNull { all -> all.firstOrNull()?.let(what) }.first()

    private suspend fun <T : Any> until(what: () -> T?): T {
        while (true) {
            withContext(one) { what() }?.let { return it }
            delay(20)
        }
    }

    @Test
    fun theServerIsAskedAndItsAnswersAreTaken() = runBlocking {
        val gus = core.newIdentity("Gus").getOrThrow()
        assertNull(core.start(listOf(gus), emptyList(), data.resolve("cache").path))
        val lookups = withContext(one) { Lookups(core, scope) }
        val link = core.link(claim).getOrThrow()
        core.add(link.address, link.invite, link.claim)
        withTimeout(20_000) {
            val s = seen { s -> s.takeIf { it.status == Status.READY && it.info != null } }
            val general = s.channels.first { it.name == "general" }.id
            core.chat.open(s.address, general)
            val id = core.chat.say(s.address, general, "**Morning**")
            seen { it.logs[general]?.messages?.firstOrNull { m -> m.id == id } }
            core.chat.react(s.address, general, id, "👍", true)
            val m = seen { it.logs[general]?.messages?.firstOrNull { m -> m.id == id && m.reactions.isNotEmpty() } }

            withContext(one) {
                lookups.wantOriginal(s.address, general, id)
                lookups.wantOriginal(s.address, general, "01JZZZZZZZZZZZZZZZZZZZZZZZ")
                lookups.wantReactions(s.address, m)
            }
            val said = until { lookups.original(s.address, id) } as Original.Said
            assertEquals(gus.id, said.author)
            assertEquals("b", said.blocks[0].c[0].t)
            assertEquals(Original.Gone, until { lookups.original(s.address, "01JZZZZZZZZZZZZZZZZZZZZZZZ") })
            assertEquals(mapOf("👍" to listOf(gus.id)), until { lookups.reactions(s.address, id) })

            // Edited: what was known no longer holds, and is asked for again. Taken back: it is gone.
            core.chat.edit(s.address, general, id, "*Evening*")
            until { Unit.takeIf { lookups.original(s.address, id) == null } }
            withContext(one) { lookups.wantOriginal(s.address, general, id) }
            assertEquals("i", (until { lookups.original(s.address, id) } as Original.Said).blocks[0].c[0].t)
            core.chat.react(s.address, general, id, "👍", false)
            until { Unit.takeIf { lookups.reactions(s.address, id)?.isEmpty() == true } }
            core.chat.delete(s.address, general, id)
            until { Unit.takeIf { lookups.original(s.address, id) == Original.Gone } }
        }
    }
}
