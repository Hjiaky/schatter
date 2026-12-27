package de.schatter.android

import android.app.Application
import android.graphics.Bitmap
import android.graphics.Canvas
import android.graphics.LinearGradient
import android.graphics.Paint
import android.graphics.Shader
import android.net.Uri
import android.os.Looper
import androidx.compose.foundation.background
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.padding
import androidx.compose.runtime.Composable
import androidx.compose.runtime.CompositionLocalProvider
import androidx.compose.runtime.collectAsState
import androidx.compose.runtime.getValue
import androidx.compose.ui.Modifier
import androidx.compose.ui.test.assertIsDisplayed
import androidx.compose.ui.test.assertIsNotEnabled
import androidx.compose.ui.test.junit4.v2.createComposeRule
import androidx.compose.ui.test.longClick
import androidx.compose.ui.test.onAllNodesWithText
import androidx.compose.ui.test.onNodeWithContentDescription
import androidx.compose.ui.test.onNodeWithText
import androidx.compose.ui.test.onRoot
import androidx.compose.ui.test.performClick
import androidx.compose.ui.test.performTextInput
import androidx.compose.ui.test.performTouchInput
import androidx.test.core.app.ApplicationProvider
import com.github.takahirom.roborazzi.captureRoboImage
import de.schatter.android.core.Message
import de.schatter.android.core.WireJson
import de.schatter.android.core.text
import de.schatter.android.ui.LocalApp
import de.schatter.android.ui.Place
import de.schatter.android.ui.Root
import de.schatter.android.ui.chat.Attachments
import de.schatter.android.ui.theme.*
import kotlinx.serialization.json.JsonObject
import kotlinx.serialization.json.jsonObject
import org.junit.Assert.assertEquals
import org.junit.Assert.assertTrue
import org.junit.Before
import org.junit.Rule
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.RobolectricTestRunner
import org.robolectric.Shadows.shadowOf
import org.robolectric.annotation.Config
import org.robolectric.annotation.GraphicsMode
import org.robolectric.util.ReflectionHelpers
import java.io.File

/** Files of messages and the file browser on the screen, with a server played by [ScriptDoor]; pictures of both in screenshots/. */
@RunWith(RobolectricTestRunner::class)
@GraphicsMode(GraphicsMode.Mode.NATIVE)
@Config(sdk = [36], qualifiers = "w411dp-h891dp-xhdpi", application = Application::class)
class AttachmentsTest {
    @get:Rule(order = Apps.FIRST) val apps = Apps()
    @get:Rule val compose = createComposeRule()

    private val context = ApplicationProvider.getApplicationContext<Application>()
    private val door = ScriptDoor()
    private lateinit var app: AppState
    private fun h(c: Char) = c.toString().repeat(64)

    @Before
    fun start() {
        // It remembers the folders of the first test's app; each test has another.
        ReflectionHelpers.getStaticField<HashMap<String, *>>(androidx.core.content.FileProvider::class.java, "sCache").clear()
        app = Water.app(context, door)
        app.store.set { it.copy(theme = "moss-dark") }
    }

    private fun sent(): List<JsonObject> = synchronized(door.sent) { door.sent.map { WireJson.parseToJsonElement(it).jsonObject } }

    private fun until(what: String, is_: () -> Boolean) {
        val end = System.currentTimeMillis() + 5000
        while (!is_()) {
            check(System.currentTimeMillis() < end) { "never: $what; remark ${app.nav.remark}; sent ${door.sent}" }
            shadowOf(Looper.getMainLooper()).idle()
            compose.waitForIdle()
            Thread.sleep(5)
        }
    }

    private fun shows(text: String) = compose.onAllNodesWithText(text).fetchSemanticsNodes().isNotEmpty()

    /** A picture of water, which is enough of one to see how it is cut. */
    private fun water(name: String, w: Int, h: Int, top: Int, bottom: Int): File {
        val picture = Bitmap.createBitmap(w, h, Bitmap.Config.ARGB_8888)
        Canvas(picture).apply {
            drawPaint(Paint().apply { shader = LinearGradient(0f, 0f, 0f, h.toFloat(), top, bottom, Shader.TileMode.CLAMP) })
            drawCircle(w * 0.7f, h * 0.35f, minOf(w, h) * 0.12f, Paint().apply { color = 0xFFF4E9CD.toInt(); isAntiAlias = true })
        }
        return File(context.cacheDir, name).apply { outputStream().use { picture.compress(Bitmap.CompressFormat.PNG, 100, it) } }
    }

    private val answered = HashSet<Int>()

    /** Answers the next [n] requests for a file with what is in [files] by its hash. */
    private fun answer(n: Int, files: Map<String, File>) {
        val before = answered.size
        until("$n requests for files") {
            sent().forEachIndexed { i, s ->
                if (s.text("area") == "media" && s.text("t") == "file" && answered.add(i)) {
                    val path = files[s.text("hash")]?.path
                    door.tell("""{"area":"media","t":"file","server":"${Water.URL}","id":"${s.text("id")}","hash":"${s.text("hash")}","path":${path?.let { "\"$it\"" }},"why":${if (path == null) "\"core.file.notSigned\"" else null}}""")
                }
            }
            answered.size - before >= n
        }
    }

    private fun message(id: String, vararg files: String, held: String = files.joinToString("") { Regex(""""h":"(.)""").find(it)!!.groupValues[1] }) = Message(
        1, id, Water.GENERAL, Water.olivia, "", """{"files":[${files.joinToString(",")}]}""", 0, 0, verified = true,
        files = held.map { de.schatter.android.core.FileRef("id$it", h(it), "x") }.map { r -> r.copy(n = Regex(""""h":"${r.h}","n":"([^"]*)"""").find(files.joinToString())!!.groupValues[1]) },
    )

    private fun picture(hash: Char, name: String, w: Int, ht: Int, thumb: Char, more: String = "") =
        """{"h":"${h(hash)}","n":"$name","s":2400000,"m":"image/jpeg","w":$w,"ht":$ht,"t":"${h(thumb)}"$more}"""

    private fun file(hash: Char, name: String, mime: String, more: String = "") = """{"h":"${h(hash)}","n":"$name","s":1843200,"m":"$mime"$more}"""

    @Composable
    private fun Themed(content: @Composable () -> Unit) = CompositionLocalProvider(LocalApp provides app) {
        SchatterTheme("moss-dark") { Column(Modifier.fillMaxSize().background(look.surface).padding(S4)) { content() } }
    }

    private fun show(vararg messages: Message) = compose.setContent {
        val servers by app.core.servers.collectAsState()
        Themed { for (m in messages) Attachments(servers.first(), m) }
    }

    /** Sent for an hour: said while it lasts, and after it another word than for a file taken away. */
    @Test
    fun filesSayWhenTheyGoByThemselves() {
        val now = System.currentTimeMillis()
        fun hour(id: String, at: Long, held: String) = message(id, file('5', "tides.pdf", "application/pdf"), held = held).let {
            it.copy(at = at, meta = it.meta!!.dropLast(1) + ",\"ttl\":3600}")
        }
        show(hour("m1", now, "5"), hour("m2", now - 3_700_000, ""), hour("m3", now, ""))
        compose.onNodeWithText("Available until ", substring = true).assertIsDisplayed()
        compose.onNodeWithText("File expired").assertIsDisplayed()
        compose.onNodeWithText("File removed").assertIsDisplayed()
        // What no server takes says nothing.
        for (bad in listOf("59", "-1", "2592001", "1.5", "\"3600\"", "null", "18446744073709551615"))
            assertEquals(null, de.schatter.android.ui.files.filesEnd(hour("m", now, "5").let { it.copy(meta = it.meta!!.replace("3600}", "$bad}")) }))
        assertEquals(null, de.schatter.android.ui.files.filesEnd(hour("m", Long.MAX_VALUE, "5")))
    }

    @Test
    fun picturesAndFilesOfMessages() {
        show(
            message("m1", picture('1', "bay.jpg", 1600, 900, 'a')),
            message("m2", picture('2', "a.jpg", 900, 1600, 'b'), picture('3', "b.jpg", 1600, 900, 'a'), picture('4', "c.jpg", 1600, 400, 'b')),
            message("m3", file('5', "tides of the winter, all of them, by day and hour.pdf", "application/pdf"), file('6', "song.ogg", "audio/ogg"), file('7', "gone.txt", "text/plain"), held = "56"),
        )
        answer(2, mapOf(h('a') to water("a.png", 480, 270, 0xFF27435A.toInt(), 0xFF6E93A6.toInt()), h('b') to water("b.png", 270, 480, 0xFF3A2F4F.toInt(), 0xFFB58A6B.toInt())))
        until("pictures") { !shows("Loading") }
        compose.onNodeWithText("File removed").assertIsDisplayed()
        compose.onRoot().captureRoboImage("screenshots/attachments.png")
        // Each thumbnail is asked for by its own hash, which was signed.
        assertEquals(setOf(h('a'), h('b')), sent().filter { it.text("area") == "media" }.map { it.text("hash") }.toSet())
        compose.onNodeWithContentDescription("Open bay.jpg").performClick()
        assertEquals(h('1'), (app.nav.pages.single() as Place.Picture).file)
        compose.onNodeWithContentDescription("Open bay.jpg").performTouchInput { longClick() }
        assertTrue(app.nav.sheets.single() is Place.MessageMenu)
    }

    @Test
    fun whatIsCoveredIsNotThereUntilAskedFor() {
        show(message("m9", picture('1', "surprise.jpg", 1600, 900, 'c', ""","sp":true""")))
        compose.waitForIdle()
        assertEquals(0, sent().count { it.text("area") == "media" })
        compose.onNodeWithText("Spoiler, press to show").performClick()
        answer(1, emptyMap())
        until("why not") { shows("This file is not what its sender signed.") }
    }

    @Test
    fun aFileIsFetchedAndCheckedBeforeAnythingIsDoneWithIt() {
        show(message("m1", file('5', "notes.txt", "text/plain"), file('6', "setup.apk", "text/plain"), file('7', "song.mp3", "audio/mpeg")))
        val path = File(context.cacheDir, "notes").apply { writeText("text") }
        compose.onNodeWithText("notes.txt").performClick()
        compose.waitForIdle()
        assertTrue(shows("Checking…"))
        assertEquals(null, shadowOf(context).nextStartedActivity)
        answer(1, mapOf(h('5') to path))
        until("opened") { shadowOf(context).peekNextStartedActivity() != null }
        val view = shadowOf(context).nextStartedActivity
        assertEquals("text/plain", view.type)
        assertEquals("content", view.data?.scheme)
        assertEquals("notes.txt", view.data?.lastPathSegment)
        assertEquals("text", context.contentResolver.openInputStream(view.data as Uri)!!.reader().readText())

        // Sound that turns out to be something else says so, where its player would be.
        compose.onNodeWithContentDescription("Play song.mp3").performClick()
        answer(1, emptyMap())
        until("why not") { shows("This file is not what its sender signed.") }
    }

    @Test
    fun filesWaitOverTheComposer() {
        val bay = water("bay.png", 1200, 800, 0xFF27435A.toInt(), 0xFF6E93A6.toInt()).readBytes()
        val staged = app.staged.of(Water.URL, Water.GENERAL)
        for ((name, bytes) in listOf("bay.png" to bay, "tides.pdf" to ByteArray(5000) { 1 }, "charts.zip" to ByteArray(9000) { 2 })) {
            val uri = Uri.parse("content://other.app/$name")
            shadowOf(context.contentResolver).registerInputStreamSupplier(uri) { bytes.inputStream() }
            staged.choose(listOf(uri))
        }
        val meta = kotlinx.serialization.json.JsonPrimitive("""{"files":[${picture('1', "bay.jpg", 1600, 900, 'a')},${file('5', "tides.pdf", "application/pdf")}]}""")
        val held = listOf('1' to "bay.jpg", '5' to "tides.pdf").joinToString(",") { (c, n) -> """{"id":"$c","h":"${h(c)}","n":"$n"}""" }
        door.tell(Water.log(messages = Water.talk + Water.message(10, Water.olivia, "The bay this morning.", ""","meta":$meta,"files":[$held]""")))
        compose.setContent { Root(app) }
        answer(1, mapOf(h('a') to water("a.png", 480, 270, 0xFF27435A.toInt(), 0xFF6E93A6.toInt())))
        fun starts() = sent().filter { it.text("t") == "start" }
        until("uploads") { starts().size == 3 }
        val id = { n: Int -> starts()[n].text("id") }
        val at = { name: String -> staged.files.indexOfFirst { it.name == name } }
        // They are copied side by side: which begins first is not said.
        val order = starts().map { s -> File(s.text("path")!!).length() }
        val zip = order.indexOf(9000L)
        door.tell("""{"area":"upload","t":"progress","id":"${id(order.indexOf(bay.size.toLong()))}","sent":60,"size":100}""")
        door.tell("""{"area":"upload","t":"failed","id":"${id(zip)}","why":"core.file.interrupted"}""")
        until("both") { staged.files[at("bay.png")].sent == 60L && staged.files[at("charts.zip")].error != null }
        compose.onRoot().captureRoboImage("screenshots/staged.png")
        compose.onNodeWithContentDescription("Remove bay.png").performClick()
        until("taken out") { staged.files.size == 2 }
        assertEquals(1, sent().count { it.text("t") == "cancel" })
    }

    private fun entry(id: Int, name: String, folder: String = "/", size: Long = 1843200, uploader: String = Water.mei, channel: String? = null) =
        """{"id":"$id","folder":"$folder","name":"$name","hash":"${h('a')}","size":$size,"mime":"x","uploader":"$uploader","ts":${Water.AT},"msg":"m$id"${channel?.let { ""","channel":"$it"""" } ?: ""}}"""

    private fun files(channel: String, vararg entries: String, more: Boolean = false) =
        door.tell("""{"area":"server","t":"frame","server":"${Water.URL}","frame":{"t":"files","channel":"$channel","entries":[${entries.joinToString(",")}],"more":$more}}""")

    private fun open(channel: String?) {
        app.nav.to(Place.Files(Water.URL, channel))
        compose.setContent { Root(app) }
        until("asked") { sent().any { it["request"]?.jsonObject?.text("t") == "files_list" } }
    }

    private fun acts() = sent().filter { it.text("t") == "act" }

    @Test
    fun theBrowserShowsFoldersAndWhatMayBeDone() {
        open(Water.GENERAL)
        files(
            Water.GENERAL, entry(1, "charts.pdf"), entry(2, "anchor.png", size = 420), entry(3, "Rope.txt", uploader = Water.olivia, size = 25_000),
            entry(4, "june.csv", "/tides/2026"), entry(5, "readme.md", "/tides"),
        )
        until("files") { shows("charts.pdf") }
        compose.onNodeWithText("Files, 50.0 MB of 1.1 GB").assertIsDisplayed()
        compose.onRoot().captureRoboImage("screenshots/files.png")
        compose.onNodeWithText("tides").performClick()
        compose.waitForIdle()
        assertTrue(shows("readme.md") && shows("2026") && !shows("charts.pdf"))

        // Mei's file is an admin's to change, the owner's is not.
        compose.onNodeWithContentDescription("Back").performClick()
        compose.onNodeWithContentDescription("Actions for Rope.txt").performClick()
        compose.waitForIdle()
        assertTrue(shows("Download") && !shows("Rename") && !shows("Delete"))
        app.nav.back()
    }

    @Test
    fun aFileIsRenamedMovedAndDeleted() {
        open(Water.GENERAL)
        files(Water.GENERAL, entry(1, "charts.pdf"), entry(5, "readme.md", "/tides"))
        until("files") { shows("charts.pdf") }
        compose.onNodeWithContentDescription("Actions for charts.pdf").performClick()
        compose.mainClock.advanceTimeBy(500)
        compose.onRoot().captureRoboImage("screenshots/files-menu.png")
        compose.onNodeWithText("Rename").performClick()
        compose.onNodeWithContentDescription("Name").performTextInput("a/b")
        compose.onNodeWithText("OK").performClick()
        compose.waitForIdle()
        assertTrue(shows("That is not a usable file name: no slashes, at most 255 bytes."))
        assertEquals(0, acts().size)
        compose.onNodeWithText("Cancel").performClick()

        compose.onNodeWithContentDescription("Actions for charts.pdf").performClick()
        compose.onNodeWithText("Move to…").performClick()
        compose.mainClock.advanceTimeBy(500)
        compose.onRoot().captureRoboImage("screenshots/files-move.png")
        compose.onAllNodesWithText("tides")[1].performClick()
        until("moved") { acts().size == 1 }
        assertEquals("""{"k":"file_move","file":"1","from":"/charts.pdf","folder":"/tides","name":"charts.pdf"}""", acts()[0]["action"].toString())
        door.tell("""{"area":"server","t":"frame","server":"${Water.URL}","frame":{"t":"error","code":"x","message":"The file is already there.","ref":"${acts()[0].text("id")}"}}""")
        until("refused") { app.nav.remark == "The file is already there." }

        compose.onNodeWithContentDescription("Actions for charts.pdf").performClick()
        compose.onNodeWithText("Delete").performClick()
        compose.onNodeWithText("The file is removed for everyone.", substring = true).assertIsDisplayed()
        compose.onNodeWithText("Delete").performClick()
        until("deleted") { acts().size == 2 }
        assertEquals("""{"k":"file_delete","file":"1","name":"/charts.pdf"}""", acts()[1]["action"].toString())
    }

    @Test
    fun anAdminSeesTheFilesOfAllChannels() {
        door.tell(Water.state().replace(""""presence"]""", """"presence","files_all"]"""))
        until("the feature") { app.core.server(Water.URL)?.has("files_all") == true }
        open(null)
        files("", entry(1, "charts.pdf", channel = Water.GENERAL), entry(2, "sail.png", "/x", channel = Water.BOATS, uploader = Water.jonas), more = true)
        until("files") { shows("sail.png") }
        assertTrue(shows("There are more: these are the newest 2 files."))
        compose.onRoot().captureRoboImage("screenshots/files-all.png")
        compose.onNodeWithContentDescription("Filter by name").performTextInput("SAIL")
        compose.waitForIdle()
        assertTrue(shows("sail.png") && !shows("charts.pdf"))
        // A list of a channel nobody looks at is not taken for this one.
        files(Water.BOATS, entry(9, "other.txt"))
        compose.onNodeWithText("All channels").performClick()
        compose.mainClock.advanceTimeBy(500)
        compose.onRoot().captureRoboImage("screenshots/files-where.png")
        compose.onNodeWithText("boats").performClick()
        until("asked") { sent().count { it["request"]?.jsonObject?.text("t") == "files_list" } == 2 }
    }

    @Test
    fun whatIsUploadedInTheBrowserBecomesAMessage() {
        val loose = app.staged.loose(Water.URL, Water.GENERAL)
        loose.folderTo = "/tides"
        for (name in listOf("a.txt", "b.txt")) {
            val uri = Uri.parse("content://other.app/$name")
            shadowOf(context.contentResolver).registerInputStreamSupplier(uri) { name.byteInputStream() }
            loose.choose(listOf(uri))
        }
        open(Water.GENERAL)
        files(Water.GENERAL)
        fun starts() = sent().filter { it.text("t") == "start" }
        until("uploads") { starts().size == 2 }
        until("rows") { shows("a.txt") && shows("b.txt") }
        // The page is closed meanwhile.
        app.nav.back()
        compose.waitForIdle()
        for ((i, c) in "ab".withIndex()) door.tell("""{"area":"upload","t":"done","id":"${starts()[i].text("id")}","hash":"${h(c)}","size":5}""")
        until("said") { sent().any { it.text("t") == "say" } }
        val say = sent().single { it.text("t") == "say" }
        val meta = WireJson.parseToJsonElement(say.text("meta")!!).jsonObject
        assertEquals("/tides", meta.text("dir"))
        assertEquals(listOf("a.txt", "b.txt"), Regex(""""n":"([^"]+)"""").findAll(meta["files"].toString()).map { it.groupValues[1] }.sorted().toList())
        assertTrue(loose.files.isEmpty())
        door.tell("""{"area":"server","t":"frame","server":"${Water.URL}","frame":{"t":"error","code":"x","message":"You are writing too fast.","ref":"${say.text("id")}"}}""")
        until("refused") { app.nav.remark == "You are writing too fast." }
    }
}
