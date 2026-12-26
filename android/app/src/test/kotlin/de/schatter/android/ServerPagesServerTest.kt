package de.schatter.android

import android.graphics.Bitmap
import android.graphics.Rect
import de.schatter.android.core.Core
import de.schatter.android.core.Server
import de.schatter.android.core.Status
import de.schatter.android.ui.server.invites
import de.schatter.android.ui.server.lists
import de.schatter.android.ui.server.makeInvite
import de.schatter.android.ui.server.prepared
import de.schatter.android.ui.server.setIcon
import kotlinx.coroutines.flow.first
import kotlinx.coroutines.flow.mapNotNull
import kotlinx.coroutines.runBlocking
import kotlinx.coroutines.withTimeout
import kotlinx.serialization.json.add
import kotlinx.serialization.json.put
import kotlinx.serialization.json.putJsonArray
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
import org.robolectric.annotation.GraphicsMode
import java.io.File
import java.nio.file.Files

/** What the pages of a server's settings ask for, at the real server. */
@RunWith(RobolectricTestRunner::class)
@GraphicsMode(GraphicsMode.Mode.NATIVE)
@Config(sdk = [36], application = android.app.Application::class)
class ServerPagesServerTest {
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

    /** What [find] finds in the state, as soon as it is there. */
    private suspend fun <T : Any> seen(find: (Server) -> T?): T =
        core.servers.mapNotNull { all -> all.firstOrNull { it.status == Status.READY && it.info != null }?.let(find) }.first()

    private fun atServer(test: suspend (String) -> Unit) = runBlocking {
        val gus = core.newIdentity("Gus").getOrThrow()
        assertNull(core.start(listOf(gus), emptyList(), data.resolve("cache").path))
        val link = core.link(claim).getOrThrow()
        core.add(link.address, link.invite, link.claim)
        withTimeout(60_000) { test(seen { it.address }) }
    }

    @Test
    fun aChannelIsMadeRestrictedAndDeleted() = atServer { at ->
        assertNull(core.act(at, "channel_create") { put("name", "crew"); put("kind", "voice"); putJsonArray("view") { add("r:mod") } })
        val crew = seen { s -> s.channels.firstOrNull { it.name == "crew" } }.id
        assertEquals(mapOf("view" to listOf("r:mod")), core.lists(at, crew))

        assertNull(core.act(at, "group_create") { put("name", "Sailors"); put("color", "#4a7fb5") })
        val group = seen { s -> s.groups.firstOrNull { it.name == "Sailors" } }.id
        val me = seen { it.me }.id
        assertNull(core.act(at, "group_member") { put("group", group); put("user", me); put("on", true) })
        seen { s -> s.members[me]?.takeIf { group in it.groups } }
        assertNull(core.act(at, "acl_set") { put("channel", crew); put("perm", "speak"); putJsonArray("subjects") { add("g:$group"); add("u:$me") } })
        assertEquals(setOf("g:$group", "u:$me"), core.lists(at, crew)!!.getValue("speak").toSet())
        // What it refuses comes back in its own words.
        assertTrue(core.act(at, "group_delete") { put("id", group) }!!.contains("access list"))
        assertNull(core.act(at, "acl_set") { put("channel", crew); put("perm", "speak"); put("subjects", kotlinx.serialization.json.JsonNull) })
        assertEquals(setOf("view"), core.lists(at, crew)!!.keys)
        assertNull(core.act(at, "group_delete") { put("id", group) })

        assertNull(core.act(at, "channel_update") { put("id", crew); put("name", "deck"); put("topic", "Hands on it") })
        assertEquals("Hands on it", seen { s -> s.channel(crew)?.takeIf { it.name == "deck" } }.topic)
        assertNull(core.act(at, "channel_delete") { put("id", crew) })
        seen { s -> true.takeIf { s.channel(crew) == null } }
        assertNotNull(core.act(at, "channel_delete") { put("id", crew) })
    }

    @Test
    fun anInviteIsMadeListedAndTakenBack() = atServer { at ->
        val once = core.makeInvite(at, 3600, 1).getOrThrow()
        val open = core.makeInvite(at, 0, 0).getOrThrow()
        val me = seen { it.me }.id
        val all = core.invites(at)!!.associateBy { it.code }
        assertEquals(1, all.getValue(once).maxUses)
        assertEquals(3_600_000.0, all.getValue(once).let { it.expiresAt!! - it.at }.toDouble(), 5000.0)
        assertNull(all.getValue(open).expiresAt)
        assertEquals(me, all.getValue(open).by)
        assertNull(core.act(at, "invite_revoke") { put("code", once) })
        assertEquals(listOf(open), core.invites(at)!!.map { it.code }.filter { it == once || it == open })
        assertNotNull(core.act(at, "invite_revoke") { put("code", once) })
    }

    @Test
    fun aServerIsNamedPicturedAndSwitched() = atServer { at ->
        assertNull(core.act(at, "server_update") { put("name", "Still Water") })
        assertNull(core.act(at, "server_update") { put("invites_by", "member") })
        seen { s -> true.takeIf { s.name == "Still Water" && s.info!!.memberInvites == true } }
        val picture = Bitmap.createBitmap(300, 200, Bitmap.Config.ARGB_8888).apply { eraseColor(android.graphics.Color.RED) }
        val file = prepared(picture, Rect(50, 0, 250, 200), false, 256 * 1024, 1024)!!
        assertNull(core.setIcon(at, file))
        // The same once more is no change, and no wait.
        assertNull(core.setIcon(at, file))
        assertTrue(core.setIcon(at, "not a picture".toByteArray())!!.contains("PNG"))
        assertNull(core.setIcon(at, null))
        assertNull(seen { it.info }.icon)

        assertNull(core.act(at, "guests") { put("on", true); put("promote", true); put("lobby", "Quay") })
        seen { s -> true.takeIf { s.info?.guests == true && s.channels.any { it.name == "Quay" && it.guests } } }
        val tables = seen { it }.has("table")
        assertNull(core.act(at, "tables") { put("on", !tables) })
        seen { s -> true.takeIf { s.has("table") != tables } }
        val cases = seen { it }.has("cases")
        assertNull(core.act(at, "cases") { put("on", !cases) })
        assertTrue(seen { s -> true.takeIf { s.has("cases") != cases } })
    }
}
