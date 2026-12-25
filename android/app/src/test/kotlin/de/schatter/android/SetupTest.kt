package de.schatter.android

import android.app.Application
import android.content.ClipData
import android.content.ClipboardManager
import android.graphics.RectF
import androidx.compose.ui.test.assertIsDisplayed
import androidx.compose.ui.test.assertIsEnabled
import androidx.compose.ui.test.assertIsNotEnabled
import androidx.compose.ui.test.hasSetTextAction
import androidx.compose.ui.test.hasText
import androidx.compose.ui.test.junit4.createComposeRule
import androidx.compose.ui.test.onNodeWithText
import androidx.compose.ui.test.performClick
import androidx.compose.ui.test.performScrollTo
import androidx.compose.ui.test.performTextReplacement
import androidx.test.core.app.ApplicationProvider
import com.google.zxing.BarcodeFormat
import com.google.zxing.qrcode.QRCodeWriter
import de.schatter.android.core.Server
import de.schatter.android.platform.Seal
import de.schatter.android.ui.Nav
import de.schatter.android.ui.Place
import de.schatter.android.ui.Root
import de.schatter.android.ui.setup.NameProblem
import de.schatter.android.ui.setup.Qr
import de.schatter.android.ui.setup.addServer
import de.schatter.android.ui.setup.begin
import de.schatter.android.ui.setup.cleanName
import de.schatter.android.ui.setup.cover
import de.schatter.android.ui.setup.inviteCode
import de.schatter.android.ui.setup.linkIn
import de.schatter.android.ui.setup.nameProblem
import de.schatter.android.ui.setup.readIdentity
import de.schatter.android.ui.setup.takeIdentity
import de.schatter.android.ui.t
import org.junit.Assert.assertEquals
import org.junit.Assert.assertNotNull
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Rule
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.RobolectricTestRunner
import org.robolectric.annotation.Config
import org.robolectric.annotation.GraphicsMode
import java.util.Random

/** The first start, adding a server and what is said while there is none. */
@RunWith(RobolectricTestRunner::class)
@GraphicsMode(GraphicsMode.Mode.NATIVE)
@Config(sdk = [36], qualifiers = "w411dp-h891dp-xhdpi", application = Application::class)
class SetupTest {
    @get:Rule val compose = createComposeRule()
    private val context = ApplicationProvider.getApplicationContext<Application>()
    private val door = ScriptDoor()

    private fun nobody() = AppState(context, door, OpenSeal)
    private fun show(app: AppState) {
        compose.setContent { Root(app) }
        compose.waitForIdle()
    }
    private fun press(key: String, vararg values: Pair<String, Any?>) {
        val node = compose.onNodeWithText(t(key, *values))
        runCatching { node.performScrollTo() }
        node.performClick()
        compose.waitForIdle()
    }
    private fun type(label: String, text: String) = compose.onNode(hasSetTextAction()).performTextReplacement(text).also { compose.waitForIdle() }
    /** What was sent of an area and kind, in short. */
    private fun sent(t: String) = door.sent.filter { "\"t\":\"$t\"" in it }

    // ------------------------------------------------------------ names

    @Test
    fun aNameIsWhatAServerTakes() {
        assertEquals("Ada Lovelace", cleanName("  Ada \n  Lovelace\t"))
        assertEquals("a b", cleanName("a\u0007b"))
        assertEquals("", cleanName(" \u3000\u00a0"))
        assertNull(nameProblem("Ada"))
        assertEquals(NameProblem.EMPTY, nameProblem(" \u3000"))
        // Characters as the server counts them: an emoji is one.
        assertNull(nameProblem("\uD83D\uDE00".repeat(32)))
        assertEquals(NameProblem.LONG, nameProblem("\uD83D\uDE00".repeat(33)))
        for (bad in listOf("a\u200bb", "\u202egnp", "a\u2066b", "\uD83D\uDC68\u200D\uD83D\uDC69", "a\uDB40\uDC41b", "\u3164")) {
            assertEquals(NameProblem.INVISIBLE, nameProblem(bad))
        }
    }

    // ----------------------------------------------------------- welcome

    @Test
    fun aNameIsAllItTakesAndTheSecondStartAsksNothing() {
        val app = nobody()
        show(app)
        compose.onNodeWithText(t("sidebar.welcome.hint")).assertIsDisplayed()
        compose.onNodeWithText(t("sidebar.welcome.continue")).assertIsNotEnabled()
        type("name", "x".repeat(33))
        compose.onNodeWithText(t("core.name.long", "max" to 32)).assertIsDisplayed()
        compose.onNodeWithText(t("sidebar.welcome.continue")).assertIsNotEnabled()
        type("name", "  Gus \n")
        compose.onNodeWithText(t("sidebar.welcome.continue")).assertIsEnabled()
        press("sidebar.welcome.continue")
        val gus = app.identities.value.single()
        assertEquals("Gus", gus.name)
        compose.onNodeWithText(t("sidebar.conn.addToBegin")).assertIsDisplayed()

        assertNull(app.addServer("https://chat.example/#invite=abc"))
        val again = nobody()
        assertEquals(gus, again.identities.value.single())
        assertEquals("https://chat.example", again.nav.server)
        assertEquals("https://chat.example", again.core.servers.value.single().address)
        assertNull(again.nav.remark)
    }

    @Test
    fun anIdentityFileStartsAtOnceOrAsksForTheNameItLacks() {
        val app = nobody()
        val olivia = app.core.newIdentity("Olivia").getOrThrow()
        val file = app.core.exportIdentity(olivia)!!
        assertEquals(t("core.identity.notFile"), app.takeIdentity("{}"))
        assertEquals(t("core.identity.notFile"), app.takeIdentity(null))
        assertEquals(t("core.identity.damaged"), app.takeIdentity("""{"type":"schatter-identity","v":1,"secret":"12","name":""}"""))
        assertTrue(app.identities.value.isEmpty())

        assertNull(app.takeIdentity(app.core.exportIdentity(olivia.copy(name = ""))))
        assertTrue("without a name nobody starts", app.identities.value.isEmpty())
        show(app)
        compose.onNodeWithText(t("sidebar.welcome.taken", "key" to olivia.id.take(16).chunked(4).joinToString(" "))).assertExists()
        type("name", "Liv")
        press("sidebar.welcome.continue")
        assertEquals(olivia.copy(name = "Liv"), app.identities.value.single())

        assertNull(app.takeIdentity(file))
        assertEquals(olivia, app.identities.value.single())
        // What is no identity is not read to its end.
        assertNull(readIdentity("x".repeat(70_000).byteInputStream()))
        assertEquals(file, readIdentity(file.byteInputStream()))
    }

    @Test
    fun anIdentityThatDoesNotOpenIsSaidAndTriedAgain() {
        nobody().begin("Gus")
        var shut = true
        val app = AppState(context, door, object : Seal {
            override fun seal(text: String) = text
            override fun open(sealed: String) = if (shut) error("the Keystore is busy") else sealed
        })
        show(app)
        compose.onNodeWithText(t("core.identity.setAsideTitle")).assertIsDisplayed()
        press("sidebar.conn.tryAgain")
        compose.onNodeWithText(t("core.identity.setAsideTitle")).assertIsDisplayed()
        shut = false
        press("sidebar.conn.tryAgain")
        assertEquals("Gus", app.identities.value.single().name)
        compose.onNodeWithText(t("core.identity.setAsideTitle")).assertDoesNotExist()
    }

    // ---------------------------------------------------- adding a server

    @Test
    fun aLinkIsFoundInWhatWasShared() {
        val app = nobody()
        assertEquals("https://chat.example/#invite=abc", app.linkIn("Come over (https://chat.example/#invite=abc). See https://example.org!"))
        assertEquals("https://chat.example/#invite=abc", app.linkIn("https://example.org\nhttps://chat.example/#invite=abc"))
        assertEquals("chat.example", app.linkIn("  chat.example "))
        assertEquals("no link here", app.linkIn("no link here"))
        assertEquals(4000, app.linkIn("x".repeat(100_000)).length)
        assertEquals("abc", inviteCode(" https://chat.example/#invite=abc&x=1"))
        assertEquals("abc", inviteCode(" abc\n"))
    }

    @Test
    fun whatIsSharedFillsTheFieldAndGoesNowhereByItself() {
        val app = nobody().apply { begin("Gus") }
        show(app)
        compose.runOnIdle { app.nav.shared = "Join: https://chat.example/#invite=abc" }
        compose.waitForIdle()
        compose.onNode(hasText("https://chat.example/#invite=abc")).assertExists()
        compose.onNodeWithText(t("dialogs.addServer.sees")).assertExists()
        assertNull(app.nav.shared)
        assertTrue(sent("add").isEmpty())
        press("common.add")
        assertTrue(app.nav.sheets.isEmpty())
        val add = sent("add").single()
        assertTrue(add, "\"address\":\"https://chat.example\"" in add && "\"invite\":\"abc\"" in add)
    }

    @Test
    fun whatIsNoAddressIsSaidWhereItWasTyped() {
        val app = nobody().apply { begin("Gus") }
        app.nav.up(Place.AddServer)
        show(app)
        for ((typed, why) in listOf("ftp://x" to "core.add.notAddress", "http://chat.example" to "core.add.httpsOnlyApp")) {
            type("address", typed)
            press("common.add")
            compose.onNodeWithText(t(why)).assertExists()
        }
        assertTrue(sent("add").isEmpty())
        context.getSystemService(ClipboardManager::class.java).setPrimaryClip(ClipData.newPlainText("", "see https://a.example/#invite=q"))
        press("android.add.paste")
        compose.onNode(hasText("https://a.example/#invite=q")).assertExists()
        compose.onNodeWithText(t("core.add.httpsOnlyApp")).assertDoesNotExist()
    }

    @Test
    fun oneOfSeveralIdentitiesIsChosenAndKept() {
        val app = nobody().apply { begin("Gus") }
        val mei = app.core.newIdentity("Mei").getOrThrow()
        app.setIdentities(app.identities.value + mei)
        app.nav.up(Place.AddServer)
        show(app)
        type("address", "chat.example")
        compose.onNodeWithText("Mei").performScrollTo().performClick()
        press("common.add")
        assertTrue("\"who\":\"${mei.id}\"" in sent("add").single())
        assertEquals(mei.id, app.store.servers().single().who)
    }

    @Test
    fun aServerThatIsThereIsOnlyShown() {
        val app = Water.app(context, door)
        app.nav.server = null
        app.nav.drawer = Nav.Drawer.NAV
        assertNull(app.addServer("${Water.URL}/#invite=abc"))
        assertEquals(Water.URL, app.nav.server)
        assertEquals(Nav.Drawer.NONE, app.nav.drawer)
        assertTrue(sent("add").isEmpty())
    }

    // ----------------------------------------------------- a QR code

    /** A code as a camera sees it: [margin] around it, lines longer than the picture is wide, noise. */
    private fun picture(text: String, inverted: Boolean = false, margin: Int = 60): Triple<ByteArray, Int, Int> {
        val code = QRCodeWriter().encode(text, BarcodeFormat.QR_CODE, 300, 300)
        val side = 300 + 2 * margin
        val stride = side + 13
        val noise = Random(1)
        val luma = ByteArray(stride * (side - 1) + side)
        for (y in 0 until side) for (x in 0 until side) {
            val dark = x - margin in 0 until 300 && y - margin in 0 until 300 && code.get(x - margin, y - margin)
            luma[y * stride + x] = ((if (dark != inverted) 40 else 200) + noise.nextInt(30)).toByte()
        }
        return Triple(luma, side, stride)
    }

    @Test
    fun aCodeIsReadAndNothingElseIs() {
        val link = "https://chat.example/#invite=abcDEF_-123"
        for (inverted in listOf(false, true)) {
            val (luma, side, stride) = picture(link, inverted)
            assertEquals(link, Qr.read(luma, side, side, stride))
        }
        assertNull(Qr.read(ByteArray(640 * 480) { (it * 31 % 251).toByte() }, 640, 480))
        // A buffer shorter than it says, or none.
        assertNull(Qr.read(ByteArray(10), 640, 480))
        assertNull(Qr.read(ByteArray(0), 0, 0))
        assertNull(Qr.read(ByteArray(100), 10, 10, 5))
    }

    /** Where the middle of the picture and its upper edge end up, however the phone is held. */
    @Test
    fun theCamerasPictureStandsUprightAndCoversTheView() {
        for (turned in 0..3) for (sideways in listOf(true, false)) {
            val m = cover(300f, 300f, 1280, 720, sideways, turned)
            val seen = RectF(0f, 0f, 300f, 300f).also(m::mapRect)
            assertTrue("$turned $sideways $seen", seen.left <= 0.1f && seen.top <= 0.1f && seen.right >= 299.9f && seen.bottom >= 299.9f)
            // Its proportions are the picture's: one side fits, the other is longer by 16:9.
            val ratio = maxOf(seen.width(), seen.height()) / minOf(seen.width(), seen.height())
            assertEquals(16f / 9, ratio, 0.01f)
            val up = floatArrayOf(150f, 150f, 150f, 0f).also(m::mapPoints)
            val (x, y) = up[2] - up[0] to up[3] - up[1]
            val points = when (turned) { 0 -> y < -100; 1 -> x < -100; 2 -> y > 100; else -> x > 100 }
            assertTrue("$turned: $x $y", points)
        }
    }

    // ------------------------------------------------------ the connection

    private fun status(status: String, more: String = "") =
        door.tell("""{"area":"server","t":"status","server":"${Water.URL}","status":"$status","tries":3,"changed":${"changed" in more}$more}""")

    private fun until(app: AppState, holds: (Server) -> Boolean) {
        compose.waitUntil(5000) { app.core.server(Water.URL)?.let(holds) == true }
        compose.waitForIdle()
    }

    @Test
    fun anotherKeyIsWarnedOfOverAChatThatIsKnown() {
        val app = Water.app(context, door)
        app.core.onPin(Water.URL, "ab".repeat(32))
        show(app)
        status("failed", ""","why":"core.conn.identityChanged","changed":true""")
        until(app) { it.changed }
        compose.onNodeWithText(t("core.conn.identityChanged"), substring = true).assertIsDisplayed()
        assertNotNull(app.store.servers().single().pin)
        press("sidebar.conn.trustIdentity")
        assertNull("the old key is forgotten", app.store.servers().single().pin)
        assertTrue("\"trust\":true" in sent("retry").single())
    }

    @Test
    fun anInviteIsAskedForAndTheServersOwnWordsAreShown() {
        val app = Water.app(context, door)
        show(app)
        status("needs_invite", ""","why":"core.conn.inviteInvalid"""")
        until(app) { it.why != null }
        compose.onNodeWithText(t("core.conn.inviteInvalid")).assertIsDisplayed()
        type("invite", "https://chat.example/#invite=code7")
        press("sidebar.conn.join")
        assertTrue("\"invite\":\"code7\"" in sent("add").single())

        status("failed", ""","why":"core.conn.rejectedLogin","detail":"You cannot join this server."""")
        until(app) { it.detail != null }
        compose.onNodeWithText("You cannot join this server.").assertIsDisplayed()
        status("failed", ""","why":"core.conn.protocolVersion","detail":"9"""")
        until(app) { it.detail == "9" }
        compose.onNodeWithText(t("core.conn.protocolVersion", "server" to 9, "client" to 1)).assertIsDisplayed()

        press("sidebar.menu.removeFromList")
        press("common.remove")
        assertTrue(app.store.servers().isEmpty())
        assertEquals(1, sent("remove").size)
    }
}
