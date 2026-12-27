package de.schatter.android

import de.schatter.android.core.Core
import de.schatter.android.core.Role
import de.schatter.android.core.Status
import de.schatter.android.core.long
import de.schatter.android.core.text
import kotlinx.coroutines.flow.first
import kotlinx.coroutines.flow.mapNotNull
import kotlinx.coroutines.flow.onSubscription
import kotlinx.coroutines.runBlocking
import kotlinx.coroutines.withTimeout
import kotlinx.serialization.json.Json
import kotlinx.serialization.json.jsonObject
import org.junit.After
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.RobolectricTestRunner
import org.robolectric.annotation.Config
import java.io.DataInputStream
import java.net.InetAddress
import java.net.ServerSocket
import java.net.Socket
import java.nio.file.Files
import java.security.KeyPairGenerator
import java.security.MessageDigest
import java.security.Signature
import java.util.Base64
import kotlin.concurrent.thread

/**
 * A server that lies, at the far end of the whole way: through the Rust core and the door into
 * Kotlin's state. android/rust/tests/hostile.rs holds the engine to its bounds; here is what it lets
 * through, at the edge of what there can be, and that Kotlin reads all of it.
 */
@RunWith(RobolectricTestRunner::class)
@Config(sdk = [36], application = android.app.Application::class)
class HostileTest {
    private val core = Core()
    private val cache = Files.createTempDirectory("schatter-hostile").toFile()
    private var trap: Trap? = null

    @After
    fun stop() {
        core.stop()
        trap?.close()
        cache.deleteRecursively()
    }

    /** One connection of a WebSocket server: text frames, and nothing else. */
    private class Peer(socket: Socket) {
        private val from = DataInputStream(socket.getInputStream().buffered())
        private val to = socket.getOutputStream()

        init {
            val head = generateSequence { line() }.takeWhile { it.isNotEmpty() }.toList()
            val key = head.first { it.startsWith("sec-websocket-key:", ignoreCase = true) }.substringAfter(':').trim()
            val sha = MessageDigest.getInstance("SHA-1").digest((key + "258EAFA5-E914-47DA-95CA-C5AB0DC85B11").toByteArray())
            to.write(
                ("HTTP/1.1 101 Switching Protocols\r\nUpgrade: websocket\r\nConnection: Upgrade\r\n" +
                    "Sec-WebSocket-Accept: ${Base64.getEncoder().encodeToString(sha)}\r\n\r\n").toByteArray(),
            )
        }

        private fun line() = buildString { while (true) { val c = from.read(); if (c < 0 || c == '\n'.code) break; if (c != '\r'.code) append(c.toChar()) } }

        fun say(text: String) {
            val bytes = text.toByteArray()
            val head = java.nio.ByteBuffer.allocate(10).put(0x81.toByte()).put(127).putLong(bytes.size.toLong())
            to.write(head.array() + bytes)
            to.flush()
        }

        /** The next text frame; pings are passed over. */
        fun hear(): String {
            while (true) {
                val kind = from.readUnsignedByte() and 15
                val n = when (val short = from.readUnsignedByte() and 127) { 126 -> from.readUnsignedShort(); 127 -> from.readLong().toInt(); else -> short }
                val mask = ByteArray(4).also(from::readFully)
                val data = ByteArray(n).also(from::readFully)
                for (i in data.indices) data[i] = (data[i].toInt() xor mask[i % 4].toInt()).toByte()
                if (kind == 1) return String(data)
            }
        }
    }

    private class Trap(script: (Peer, id: String, sign: (String) -> String) -> Unit) {
        private val listener = ServerSocket(0, 5, InetAddress.getLoopbackAddress())
        val url = "http://127.0.0.1:${listener.localPort}"

        init {
            val keys = KeyPairGenerator.getInstance("Ed25519", "SunEC").generateKeyPair()
            val id = keys.public.encoded.takeLast(32).toByteArray().hex()
            fun sign(text: String) = Signature.getInstance("Ed25519", "SunEC").run { initSign(keys.private); update(text.toByteArray()); sign() }.hex()
            thread(isDaemon = true) {
                runCatching { while (true) { val socket = listener.accept(); thread(isDaemon = true) { runCatching { script(Peer(socket), id, ::sign) } } } }
            }
        }

        fun close() = listener.close()
        private fun ByteArray.hex() = joinToString("") { "%02x".format(it) }
    }

    private fun text(json: String, key: String) = Json.parseToJsonElement(json).jsonObject.text(key)!!

    /** The handshake as an honest server does it; who logs in. */
    private fun Peer.letIn(id: String, sign: (String) -> String): String {
        val nonce = "ab".repeat(32)
        val hello = text(hear(), "nonce")
        say("""{"t":"challenge","v":1,"server":{"id":"$id","name":"Trap"},"nonce":"$nonce","sig":"${sign("schatter-server-v1\n$hello\n$nonce")}"}""")
        return text(hear(), "user")
    }

    private fun visit(trap: Trap) {
        this.trap = trap
        val gus = core.newIdentity("Gus").getOrThrow()
        assertNull(core.start(listOf(gus), emptyList(), cache.path))
        core.add(trap.url)
    }

    @Test
    fun everythingAtItsEdgeIsRead() = runBlocking {
        val int = 4294967295L
        val long = "18446744073709551615"
        val name = "nul \\u0000, \\u202eturned, \\ud83d\\ude00 ${"n".repeat(300)}"
        visit(
            Trap { peer, id, sign ->
                val me = peer.letIn(id, sign)
                val member = """{"id":"$me","name":"$name","role":"from the future","skin":{"tier":4,"seed":$int,"heat":1000},"muted_until":${Long.MAX_VALUE}}"""
                val limits = listOf(
                    "content", "meta", "name", "channel_name", "server_name", "reason", "avatar", "upload", "upload_chunk",
                    "files_per_msg", "eph_files", "eph_piece", "card", "items", "commands", "command",
                ).joinToString { "\"$it\":$long" } + listOf(
                    "avatar_side", "screen_mbit", "card_width", "card_height", "cases", "case_minutes", "cases_daily", "case_gift", "case_craft",
                ).joinToString("") { ",\"$it\":$int" }
                val sound = """{"id":"s","name":"s","role":"?","file":"f"}"""
                peer.say(
                    """{"t":"ready","me":$member,"server":{"id":"$id","name":"$name","features":["cases"],"limits":{$limits},"desktop":[[1]]},
                    "members":[$member],"channels":[{"id":"c","name":"$name","kind":"text","mentions":$int,"last_seq":${Long.MAX_VALUE},"position":${Long.MIN_VALUE}},
                    {"id":"v","name":"v","kind":"voice"}],"groups":[{"id":"g","name":"g"},{"id":"g","name":"h"}],
                    "voice":[{"user":"$me","channel":"v","screen":true,"title":"x"}],"prefs":{"":"none"},"blocked":["b","b"],
                    "dms":[{"channel":"no","peer":"such"}],"soundboard":{"slots":{"member":$int,"mod":$int,"admin":$int},"sounds":[$sound,$sound]},
                    "storage":{"used":${Long.MAX_VALUE},"quota":-1},"cases":{"n":$int,"today":$int,"ms":$int,"items":[{"id":"i","tier":0,"seed":$int,"heat":0}]}}""",
                )
                // Asked for the log.
                while (text(peer.hear(), "t") != "history") { /* a ping, or a mark */ }
                val file = """{"id":"f","h":"","n":"$name"}"""
                peer.say(
                    """{"t":"history","channel":"c","messages":[{"seq":${Long.MAX_VALUE},"id":"m","channel":"c","author":"$me","content":"${"**".repeat(200)}$name",
                    "meta":"{","ts":${Long.MIN_VALUE},"at":${Long.MAX_VALUE},"sig":"","edit":{"ts":0,"sig":""},"reactions":[{"e":"a","n":$int},{"e":"a","n":2}],"files":[$file,$file]}]}""",
                )
                peer.say("""{"t":"presence","presence":{"user":"$me","joined_at":0,"devices":$long,"voice":{"rtt":1e300}}}""")
                Thread.sleep(20_000)
            },
        )
        withTimeout(15_000) {
            val s = core.servers.mapNotNull { all -> all.firstOrNull { it.ready && it.info != null } }.first()
            assertEquals(Int.MAX_VALUE, s.info!!.limits.content)
            assertEquals(Long.MAX_VALUE, s.info.limits.upload)
            assertEquals(Role.UNKNOWN, s.me!!.role)
            assertEquals(int, s.me.skin!!.seed)
            assertTrue('\u0000' in s.me.name && "\uD83D\uDE00" in s.me.name)
            assertEquals(Int.MAX_VALUE, s.channel("c")!!.mentions)
            assertEquals(1, s.groups.size)
            assertEquals(1, s.voice.size)
            assertEquals(1, s.soundboard.sounds.size)
            assertNull("more cases than there can be: none of it is believed", s.cases)
            assertEquals(Long.MAX_VALUE, s.storage!!.used)
            assertTrue("a conversation nobody has", s.dms.isEmpty())
            val presence = core.frames.onSubscription { core.chat.open(s.address, "c") }.first { it.t == "presence" }
            assertEquals(Long.MAX_VALUE, (presence.frame["presence"] as kotlinx.serialization.json.JsonObject).long("devices"))
            val m = core.servers.mapNotNull { all -> all.first().logs["c"]?.messages?.firstOrNull() }.first()
            assertFalse(m.verified)
            assertEquals(Int.MAX_VALUE, m.reactions.single().n)
            assertEquals(1, m.files.size)
        }
    }

    @Test
    fun aServerThatCallsItselfAnotherIsLeftWithWordsForIt() = runBlocking {
        visit(
            Trap { peer, id, sign ->
                val me = peer.letIn(id, sign)
                val other = "cd".repeat(32)
                peer.say("""{"t":"ready","me":{"id":"$me","name":"x","role":"member"},"server":{"id":"$other","name":"x"}}""")
                Thread.sleep(20_000)
            },
        )
        withTimeout(15_000) {
            val s = core.servers.mapNotNull { all -> all.firstOrNull { it.status == Status.FAILED } }.first()
            assertEquals("core.conn.identityMismatch", s.why)
            assertNull(s.info)
        }
    }
}
