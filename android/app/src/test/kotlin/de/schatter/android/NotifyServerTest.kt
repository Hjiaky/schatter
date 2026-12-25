package de.schatter.android

import org.junit.Rule
import android.app.Notification
import android.app.NotificationManager
import android.app.RemoteInput
import android.content.Intent
import android.os.Bundle
import android.os.Looper
import androidx.core.app.NotificationCompat
import androidx.test.core.app.ApplicationProvider
import de.schatter.android.core.Server
import de.schatter.android.core.text
import de.schatter.android.platform.InboxKind
import de.schatter.android.platform.Notifier
import de.schatter.android.platform.NotifyActions
import de.schatter.android.ui.Words
import kotlinx.coroutines.launch
import kotlinx.serialization.json.put
import org.junit.After
import org.junit.Assert.assertEquals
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

/** The app on the real core, for what Android starts. */
class RealApp : SchatterApp() {
    override val state by lazy { AppState(this, seal = OpenSeal) }
}

/** Notifications the whole way: two people on a real server, both in this app, under two names of the same address. */
@RunWith(RobolectricTestRunner::class)
@Config(sdk = [36], application = RealApp::class)
class NotifyServerTest {
    @get:Rule(order = Apps.FIRST) val apps = Apps()
    private val context = ApplicationProvider.getApplicationContext<RealApp>()
    private val manager = context.getSystemService(NotificationManager::class.java)
    private lateinit var process: Process
    private lateinit var data: File
    private lateinit var app: AppState

    @Before fun start() {
        data = Files.createTempDirectory("schatter-notify").toFile()
        process = ProcessBuilder(
            System.getProperty("schatter.server"), "--listen", "127.0.0.1:0", "--voice-port", "0", "--voice-ip", "127.0.0.1",
            "--data-dir", data.path, "--guest-mode", "off",
        ).redirectErrorStream(true).apply { environment()["NO_COLOR"] = "1" }.start()
    }

    @After fun stop() {
        app.close()
        process.destroy()
        data.deleteRecursively()
    }

    private fun <T : Any> until(what: () -> T?): T {
        val end = System.currentTimeMillis() + 8_000
        while (true) {
            shadowOf(Looper.getMainLooper()).idleFor(java.time.Duration.ofMillis(20))
            what()?.let { return it }
            check(System.currentTimeMillis() < end) { "it did not come: ${app.core.servers.value.map { "${it.address} ${it.status} ${it.why} ${it.detail}" }} ${app.broken}" }
            Thread.sleep(10)
        }
    }

    private fun talk(server: String, channel: String): Notification? =
        manager.activeNotifications.firstOrNull { it.tag == Notifier.tagOf(server, channel) }?.notification

    private fun reply(n: Notification, text: String) {
        val typed = Intent()
        RemoteInput.addResultsToIntent(arrayOf(RemoteInput.Builder(NotifyActions.TEXT).build()), typed, Bundle().apply { putCharSequence(NotifyActions.TEXT, text) })
        NotificationCompat.getAction(n, 0)!!.actionIntent!!.send(context, 0, typed)
    }

    @Test fun writtenToToldAndAnswered() {
        val out = process.inputStream.bufferedReader()
        val claim = generateSequence { out.readLine() }.firstNotNullOf { Regex("""https?://\S+#claim=\S+""").find(it)?.value }
        Thread { out.forEachLine { } }.apply { isDaemon = true }.start()
        app = context.state
        Words.use("en")
        val olivia = app.core.newIdentity("Olivia").getOrThrow()
        val gus = app.core.newIdentity("Gus").getOrThrow()
        app.setIdentities(listOf(olivia, gus))
        val link = app.core.link(claim).getOrThrow()
        fun at(address: String): Server? = app.core.server(address)?.takeIf { it.ready && it.info != null }
        app.join(link.address, claim = link.claim, who = olivia.id)
        until { at(link.address) }
        var code: String? = null
        app.scope.launch { app.core.frames.collect { if (it.t == "invite") code = it.frame.text("code") } }
        app.scope.launch { app.core.act(link.address, "invite_create") { put("max_uses", 1) } }
        val invite = until { code }
        val there = if ("localhost" in link.address) link.address.replace("localhost", "127.0.0.1") else link.address.replace("127.0.0.1", "localhost")
        app.join(there, invite = invite, who = gus.id)
        until { at(there) }
        val general = at(link.address)!!.channels.first { it.name == "general" }.id
        until { at(link.address)?.members?.get(gus.id) }

        // Gus mentions Olivia: it is in the shade, signed by Gus, on Olivia's side alone.
        app.core.chat.say(there, general, "<@${olivia.id}> is the **boat** ready?", """{"at":["${olivia.id}"]}""")
        val n = until { talk(link.address, general) }
        val line = NotificationCompat.MessagingStyle.extractMessagingStyleFromNotification(n)!!.messages.single()
        assertEquals("Gus" to "@Olivia is the boat ready?", line.person!!.name to line.text)
        assertNull(talk(there, general))
        assertEquals(1, app.inbox.unread)

        // Answered in the shade: the server has it, and it counts as read.
        app.core.chat.open(there, general)
        reply(n, "It floats.")
        until { at(there)!!.logs[general]?.messages?.lastOrNull()?.takeIf { it.content == "It floats." && it.author == olivia.id && it.verified } }
        until { if (talk(link.address, general) == null) true else null }
        assertEquals(0, app.inbox.unread)
        until { at(link.address)!!.channel(general)!!.takeIf { it.readSeq == it.lastSeq } }

        // A reaction to what was answered, and a poke.
        val answer = at(there)!!.logs[general]!!.messages.last()
        app.core.chat.react(there, general, answer.id, "⛵", true)
        until { app.inbox.entries.firstOrNull { it.kind == InboxKind.REACTION && it.text == "It floats." } }
        app.scope.launch { app.core.poke(there, olivia.id, "come") }
        until { manager.activeNotifications.firstOrNull { it.tag == "poke ${link.address} ${gus.id}" } }

        // A conversation that is not there yet, muted afterwards through the server.
        app.core.ask(there, "dm_open") { put("user", olivia.id) }
        val dm = until { at(there)!!.dms.firstOrNull { it.peer == olivia.id }?.channel }
        app.core.chat.say(there, dm, "just between us")
        val private = until { talk(link.address, dm) }
        assertNull(NotificationCompat.MessagingStyle.extractMessagingStyleFromNotification(private)!!.conversationTitle)
        app.core.ask(link.address, "notify_set") { put("scope", dm); put("level", "none") }
        until { at(link.address)!!.prefs[dm] }
        app.core.chat.say(there, dm, "are you there?")
        until { app.core.server(link.address)!!.dm(dm) }
        // Time enough for one that should not come.
        repeat(30) { until<AppState> { app } }
        val lines = NotificationCompat.MessagingStyle.extractMessagingStyleFromNotification(talk(link.address, dm)!!)!!.messages.map { it.text.toString() }
        assertEquals(listOf("just between us"), lines)
        assertTrue(app.inbox.entries.none { it.text == "are you there?" })
    }
}
