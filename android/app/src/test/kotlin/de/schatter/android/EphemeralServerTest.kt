package de.schatter.android

import de.schatter.android.core.Core
import de.schatter.android.core.EphPick
import de.schatter.android.core.Status
import kotlinx.coroutines.flow.first
import kotlinx.coroutines.flow.mapNotNull
import kotlinx.coroutines.runBlocking
import kotlinx.coroutines.withTimeout
import org.junit.After
import org.junit.Assert.assertArrayEquals
import org.junit.Assert.assertEquals
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Before
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.RobolectricTestRunner
import org.robolectric.annotation.Config
import java.io.File
import java.nio.file.Files

/** An ephemeral message with files the whole way: Kotlin, the door, the core, the real server. */
@RunWith(RobolectricTestRunner::class)
@Config(sdk = [36], application = android.app.Application::class)
class EphemeralServerTest {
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
    fun aMessageWithFilesGoesAndIsKeptOnNoDisk() = runBlocking {
        val cache = data.resolve("cache")
        assertNull(core.start(listOf(core.newIdentity("Gus").getOrThrow()), emptyList(), cache.path))
        val link = core.link(claim).getOrThrow()
        core.add(link.address, link.invite, link.claim)
        withTimeout(20_000) {
            val s = core.servers.mapNotNull { all -> all.firstOrNull { it.status == Status.READY && it.info != null } }.first()
            assertTrue(s.has("eph") && s.info!!.limits.ephFiles > 0)
            val general = s.channels.first { it.name == "general" }.id
            val words = "the tide turns at 06:42".repeat(40).toByteArray()
            val files = listOf(EphPick("../tide.txt", words, spoiler = true), EphPick("two.bin", ByteArray(300_000) { 7 }))
            assertNull(core.ephemeral.say(s.address, general, "4711", 60, files))
            val item = core.ephemeral.all.mapNotNull { all -> all[s.address]?.firstOrNull { it.to != null && !it.sending } }.first()
            assertEquals(listOf(0, null, true, "4711"), listOf(item.to, item.failed, item.mine, item.content))
            assertEquals(".._tide.txt" to true, item.files[0].let { it.name to it.spoiler })
            assertEquals("text/plain", item.files[0].kind)
            assertArrayEquals(words, core.ephemeral.read(s.address, item.id, 0, 0, words.size))
            assertEquals(5, core.ephemeral.read(s.address, item.id, 1, 299_995, 100)!!.size)
            assertNull(core.ephemeral.read(s.address, item.id, 2, 0, 1))
            assertNull(core.ephemeral.read(s.address, item.id, -1, 0, 1))

            assertEquals("chat.file.duplicate", core.ephemeral.say(s.address, general, "", 60, listOf(files[0], files[0]))?.why)
            // More than the door lets through at all.
            assertEquals("core.msg.sendingFailed", core.ephemeral.say(s.address, general, "", 60, listOf(EphPick("a", ByteArray(9_000_000))))?.why)

            core.ephemeral.dismiss(s.address, item.id)
            assertNull(core.ephemeral.read(s.address, item.id, 0, 0, 1))
            assertTrue(cache.walk().none { it.isFile })
        }
    }
}
