package de.schatter.android

import org.junit.Rule
import android.app.Application
import android.os.Looper
import androidx.test.core.app.ApplicationProvider
import de.schatter.android.core.Role
import de.schatter.android.core.Server
import de.schatter.android.core.Status
import de.schatter.android.core.text
import de.schatter.android.ui.people.MemberInfo
import de.schatter.android.ui.people.Presence
import de.schatter.android.ui.people.openDm
import de.schatter.android.ui.people.readOrNull
import de.schatter.android.ui.people.rights
import kotlinx.coroutines.ExperimentalCoroutinesApi
import kotlinx.coroutines.async
import kotlinx.serialization.json.JsonObject
import kotlinx.serialization.json.JsonObjectBuilder
import kotlinx.serialization.json.put
import org.junit.After
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNotEquals
import org.junit.Assert.assertNotNull
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Before
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.RobolectricTestRunner
import org.robolectric.Shadows.shadowOf
import org.robolectric.annotation.Config
import java.io.File
import java.nio.file.Files

@OptIn(ExperimentalCoroutinesApi::class)
/** Two people on a real server, both in this app: one server under two addresses, with an identity for each. */
@RunWith(RobolectricTestRunner::class)
@Config(sdk = [36], application = Application::class)
class PeopleServerTest {
    @get:Rule(order = Apps.FIRST) val apps = Apps()
    private lateinit var server: Process
    private lateinit var data: File
    private lateinit var claim: String
    private lateinit var app: AppState

    @Before
    fun start() {
        data = Files.createTempDirectory("schatter-people").toFile()
        server = ProcessBuilder(
            System.getProperty("schatter.server"), "--listen", "127.0.0.1:0", "--voice-port", "0", "--voice-ip", "127.0.0.1", "--data-dir", data.path,
        ).redirectErrorStream(true).apply { environment()["NO_COLOR"] = "1" }.start()
        val out = server.inputStream.bufferedReader()
        claim = generateSequence { out.readLine() }.firstNotNullOf { Regex("""https?://\S+#claim=\S+""").find(it)?.value }
        Thread { out.forEachLine { } }.apply { isDaemon = true }.start()
        app = AppState(ApplicationProvider.getApplicationContext(), seal = OpenSeal)
    }

    @After
    fun stop() {
        app.close()
        server.destroy()
        data.deleteRecursively()
    }

    private fun <T : Any> until(what: String, get: () -> T?): T {
        val end = System.currentTimeMillis() + 20_000
        while (true) {
            shadowOf(Looper.getMainLooper()).idle()
            get()?.let { return it }
            check(System.currentTimeMillis() < end) { "$what: did not come; the remark is ${app.nav.remark}" }
            Thread.sleep(5)
        }
    }

    private fun act(at: String, k: String, fields: JsonObjectBuilder.() -> Unit): String? {
        val done = app.scope.async { app.core.act(at, k, fields) }
        until(k) { done.takeIf { it.isCompleted } }
        return done.getCompleted()
    }

    private fun ask(at: String, t: String, answer: String, user: String? = null): JsonObject {
        val done = app.scope.async { app.core.askFor(at, t, answer) { put("user", user) } }
        until(t) { done.takeIf { it.isCompleted } }
        return done.getCompleted()!!
    }

    @Test
    fun aGuestIsMadeAMemberPokedAndAnswers() {
        val core = app.core
        val gus = core.newIdentity("Gus").getOrThrow()
        val mei = core.newIdentity("Mei").getOrThrow()
        app.setIdentities(listOf(gus, mei))
        fun at(address: String): Server? = core.server(address)?.takeIf { it.status == Status.READY && it.me != null }

        val link = core.link(claim).getOrThrow()
        val mine = link.address
        app.join(mine, link.invite, link.claim, gus.id)
        until("the owner") { at(mine)?.takeIf { it.me?.role == Role.OWNER } }
        var code: String? = null
        val made = app.scope.async { core.frames.collect { if (it.t == "invite") code = it.frame.text("code") } }
        assertNull(act(mine, "invite_create") {})
        until("an invite") { code }
        made.cancel()

        val theirs = if ("localhost" in mine) mine.replace("localhost", "127.0.0.1") else mine.replace("127.0.0.1", "localhost")
        assertNotEquals(mine, theirs)
        app.join(theirs, code, null, mei.id)
        until("the guest") { at(theirs)?.takeIf { it.isGuest } }
        until("the guest, seen by the owner") { at(mine)?.members?.get(mei.id)?.takeIf { it.online } }

        // A guest is offered little, and the server gives no more.
        assertFalse(at(theirs)!!.rights(gus.id).let { it.message || it.poke || it.details || it.moderate })
        assertNotNull(act(theirs, "role") { put("user", gus.id); put("role", "member") })

        // Everything the owner is offered here, the server does.
        val rights = at(mine)!!.rights(mei.id)
        assertEquals(listOf(Role.ADMIN, Role.REGULAR, Role.MOD), rights.roles.map { it.to })
        assertTrue(rights.message && rights.poke && rights.moderate && rights.bot && rights.origin && rights.block)
        assertNull(act(mine, "role") { put("user", mei.id); put("role", "regular") })
        until("a member") { at(theirs)?.takeIf { it.me?.role == Role.REGULAR } }
        assertNull(act(mine, "timeout") { put("user", mei.id); put("until", System.currentTimeMillis() + 60_000) })
        until("timed out") { at(mine)?.members?.get(mei.id)?.mutedUntil }
        assertNull(act(mine, "timeout") { put("user", mei.id); put("until", null as Long?) })
        until("no more") { at(mine)?.takeIf { it.members[mei.id]?.mutedUntil == null } }
        assertNull(act(mine, "bot") { put("user", mei.id); put("on", true) })
        until("a bot") { at(mine)?.members?.get(mei.id)?.takeIf { it.bot } }
        assertNull(act(mine, "bot") { put("user", mei.id); put("on", false) })

        // A poke, there and back, each signed and checked.
        app.pokes.send(mine, mei.id, "The boat leaves")
        until("poked") { app.nav.remark?.takeIf { it == "You poked Mei." || it == "Du hast Mei angestupst." } }
        val note = until("the poke") { app.pokes.notes.firstOrNull() }
        assertEquals(listOf(theirs, gus.id, "The boat leaves"), listOf(note.server, note.from, note.text))
        assertTrue(at(theirs)!!.rights(gus.id).poke)
        app.pokes.dismiss(note)
        app.pokes.send(theirs, gus.id, "")
        assertEquals(mei.id, until("the poke back") { app.pokes.notes.firstOrNull { it.server == mine } }.from)

        val presence = readOrNull<Presence>(ask(mine, "presence_get", "presence", mei.id)["presence"])!!
        assertTrue(presence.user == mei.id && presence.onlineSince != null && presence.devices == 1L)
        val info = readOrNull<MemberInfo>(ask(mine, "member_info", "member_info", mei.id)["info"])!!
        assertTrue(info.joinedAt > 0)
        assertEquals("through whose invite", listOf(code, gus.id), listOf(info.invite, info.invitedBy))

        app.openDm(theirs, gus.id)
        until("a conversation") { app.nav.channels[theirs] }
        assertEquals(gus.id, at(theirs)!!.dm(app.nav.channels.getValue(theirs))?.peer)
    }
}
