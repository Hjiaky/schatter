package de.schatter.android

import org.junit.Rule
import android.app.Application
import android.content.Context
import android.net.Uri
import android.os.Looper
import androidx.test.core.app.ApplicationProvider
import de.schatter.android.core.NativeDoor
import de.schatter.android.core.Server
import de.schatter.android.ui.files.Listing
import de.schatter.android.ui.files.FileEntry
import de.schatter.android.ui.files.filesOf
import kotlinx.coroutines.async
import kotlinx.coroutines.launch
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

/** Files the whole way: chosen in the app, through the Rust core, to the real server, and changed there. */
@RunWith(RobolectricTestRunner::class)
@Config(sdk = [36], application = Application::class)
class UploadServerTest {
    @get:Rule(order = Apps.FIRST) val apps = Apps()
    private val context = ApplicationProvider.getApplicationContext<Application>()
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
        context.getSharedPreferences("schatter", Context.MODE_PRIVATE).edit()
            .putString("identity.sealed", "1".repeat(64)).putString("identity.name", "Gus").commit()
        app = AppState(context, NativeDoor, OpenSeal)
    }

    @After
    fun stop() {
        app.close()
        server.destroy()
        data.deleteRecursively()
    }

    private fun <T : Any> until(what: String, get: () -> T?): T {
        val end = System.currentTimeMillis() + 10_000
        while (true) {
            shadowOf(Looper.getMainLooper()).idleFor(10, java.util.concurrent.TimeUnit.MILLISECONDS)
            get()?.let { return it }
            check(System.currentTimeMillis() < end) { "never: $what; ${app.nav.remark}" }
            Thread.sleep(10)
        }
    }

    private fun offer(name: String, bytes: ByteArray): Uri = Uri.parse("content://other.app/$name").also {
        shadowOf(context.contentResolver).registerInputStreamSupplier(it) { bytes.inputStream() }
    }

    @Test
    fun aFileGoesIntoAMessageAndIsFoundInTheBrowser() {
        val link = app.core.link(claim).getOrThrow()
        app.join(link.address, link.invite, link.claim)
        val s: Server = until("the server") { app.core.server(link.address)?.takeIf { it.ready && it.info != null } }
        val general = s.channels.first { it.name == "general" }.id
        app.core.chat.open(s.address, general)

        val staged = app.staged.of(s.address, general)
        val bytes = ByteArray(1_300_000) { (it * 31 + it / 7).toByte() }
        staged.choose(listOf(offer("tides.bin", bytes)))
        until("the upload") { true.takeIf { staged.done().size == 1 } }
        assertTrue(app.compose(s.address, general).send())
        val message = until("the message") { app.core.server(s.address)?.logs?.get(general)?.messages?.firstOrNull() }
        assertTrue(message.verified)
        val file = filesOf(message).single()
        assertTrue(file.id != null)
        assertEquals("tides.bin" to 1_300_000L, file.name to file.size)
        // And back again, fetched and checked.
        val fetched = app.scope.async { app.pictures.file(s.address, file.hash, file.size) }
        until("the file") { true.takeIf { fetched.isCompleted } }
        assertTrue(bytes.contentEquals(fetched.getCompleted().getOrThrow().readBytes()))

        // From the browser, into a folder: a message carries it there by itself.
        val listing = Listing(app.core, s.address)
        val looking = app.scope.launch { listing.keep(general) }
        app.staged.loose(s.address, general).run { folderTo = "/charts"; choose(listOf(offer("bay.txt", "bay".toByteArray()))) }
        fun listed(name: String): FileEntry? = listing.of(general)?.firstOrNull { it.name == name }
        val bay = until("the list") { listed("bay.txt") }
        assertEquals("/charts", bay.folder)
        assertEquals("/", listed("tides.bin")?.folder)

        val moved = app.scope.async { listing.move(bay, "/", "harbour.txt") }
        until("moved") { true.takeIf { moved.isCompleted } }
        assertNull(moved.getCompleted())
        val harbour = until("its new name") { listed("harbour.txt") }
        assertEquals("/", harbour.folder)
        // Where it was is no longer where it is: said by the server, in its words.
        val late = app.scope.async { listing.delete(bay) }
        until("refused") { true.takeIf { late.isCompleted } }
        assertTrue(late.getCompleted()!!.isNotEmpty())
        val gone = app.scope.async { listing.delete(harbour) }
        until("deleted") { true.takeIf { gone.isCompleted } }
        assertNull(gone.getCompleted())
        until("its absence") { true.takeIf { listing.of(general)?.size == 1 } }
        looking.cancel()
    }
}
