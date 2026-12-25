package de.schatter.android

import de.schatter.android.core.CallStatus
import de.schatter.android.core.ChannelKind
import de.schatter.android.core.Core
import de.schatter.android.core.Native
import de.schatter.android.core.ScreenPicture
import de.schatter.android.core.Status
import de.schatter.android.core.text
import kotlinx.coroutines.flow.first
import kotlinx.coroutines.flow.mapNotNull
import kotlinx.coroutines.runBlocking
import kotlinx.coroutines.withTimeout
import org.junit.After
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

/** The whole way down and back: Kotlin, the door, the Rust core, and the real server (`cargo build`). */
@RunWith(RobolectricTestRunner::class)
@Config(sdk = [36], application = android.app.Application::class)
class ServerTest {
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
    fun aClaimLinkLeadsIntoTheServer() = runBlocking {
        val gus = core.newIdentity("Gus").getOrThrow()
        assertNull(core.start(listOf(gus), emptyList(), data.resolve("cache").path))
        val link = core.link(claim).getOrThrow()
        core.add(link.address, link.invite, link.claim)
        withTimeout(20_000) {
            val s = core.servers.mapNotNull { all -> all.firstOrNull { it.status == Status.READY && it.info != null } }.first()
            assertEquals(gus.id, s.me?.id)
            val general = s.channels.first { it.name == "general" }.id
            core.chat.open(s.address, general)
            core.chat.say(s.address, general, "**hello**")
            val m = core.servers.mapNotNull { all -> all.first().logs[general]?.messages?.firstOrNull() }.first()
            assertTrue(m.verified)
            assertEquals("b", m.blocks[0].c[0].t)

            assertNull(core.act(s.address, "channel_create") {
                put("name", kotlinx.serialization.json.JsonPrimitive("boats")); put("kind", kotlinx.serialization.json.JsonPrimitive("text"))
            })
            core.servers.mapNotNull { all -> all.first().channels.firstOrNull { it.name == "boats" } }.first()
            assertEquals("audit", core.askFor(s.address, "audit_get", "audit")?.text("t"))
        }
    }

    @Test
    fun aCallIsJoinedAndLeft() = runBlocking {
        val gus = core.newIdentity("Gus").getOrThrow()
        assertNull(core.start(listOf(gus), emptyList(), data.resolve("cache").path))
        val link = core.link(claim).getOrThrow()
        core.add(link.address, link.invite, link.claim)
        withTimeout(20_000) {
            val s = core.servers.mapNotNull { all -> all.firstOrNull { it.status == Status.READY && it.info != null } }.first()
            core.voice.join(s.address, s.channels.first { it.kind == ChannelKind.VOICE }.id, muted = true)
            assertTrue(core.call.first { it.status == CallStatus.CONNECTED }.muted)
            Native.mic(FloatArray(960))
            Native.speaker(FloatArray(1920))
            assertNull(Native.picture(0))
            core.voice.leave()
            core.call.first { !it.on }
        }
        // As Rust makes it (`Native_picture` in jni.rs).
        ScreenPicture::class.java.getConstructor(String::class.java, String::class.java, Boolean::class.java, ByteArray::class.java)
        Unit
    }
}
