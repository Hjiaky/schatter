package de.schatter.android

import android.graphics.Bitmap
import android.graphics.BitmapFactory
import android.graphics.Color
import androidx.test.core.app.ApplicationProvider
import de.schatter.android.core.WireJson
import de.schatter.android.core.flag
import de.schatter.android.core.text
import de.schatter.android.platform.Cut
import de.schatter.android.platform.Loudness
import de.schatter.android.platform.NoPicture
import de.schatter.android.platform.OwnPictures
import de.schatter.android.platform.SILENT
import de.schatter.android.platform.Settings
import de.schatter.android.platform.cardCut
import de.schatter.android.platform.prepareAvatar
import de.schatter.android.platform.prepareCard
import de.schatter.android.platform.sha256
import de.schatter.android.ui.Words
import de.schatter.android.ui.settings.ThemeName
import de.schatter.android.ui.cleanName
import de.schatter.android.ui.nameProblem
import de.schatter.android.ui.settings.parseChangelog
import de.schatter.android.ui.settings.themeName
import de.schatter.android.ui.theme.AccentPicks
import de.schatter.android.ui.theme.Themes
import kotlinx.coroutines.runBlocking
import kotlinx.serialization.json.JsonNull
import kotlinx.serialization.json.JsonObject
import kotlinx.serialization.json.jsonObject
import org.junit.Assert.assertArrayEquals
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNotNull
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Assert.fail
import org.junit.Rule
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.RobolectricTestRunner
import org.robolectric.Shadows.shadowOf
import org.robolectric.annotation.Config
import org.robolectric.annotation.GraphicsMode
import java.io.ByteArrayOutputStream
import java.io.File
import java.util.Base64
import kotlin.math.PI
import kotlin.math.sin

/** What the settings keep and what they send, without a screen. */
@RunWith(RobolectricTestRunner::class)
@GraphicsMode(GraphicsMode.Mode.NATIVE)
@Config(sdk = [36], application = android.app.Application::class)
class SettingsTest {
    @get:Rule(order = Apps.FIRST) val apps = Apps()
    private val door = ScriptDoor()
    private val app by lazy { Water.app(ApplicationProvider.getApplicationContext(), door) }
    private val gus get() = app.identities.value.first()

    /** Everything sent to a server as `ask`, by the name of the request. */
    private fun asked(t: String): List<JsonObject> = door.sent.toList().map { WireJson.parseToJsonElement(it).jsonObject }
        .filter { it.text("t") == "ask" }.mapNotNull { it["request"]?.jsonObject }.filter { it.text("t") == t }

    private fun commands(t: String): List<JsonObject> = door.sent.toList().map { WireJson.parseToJsonElement(it).jsonObject }.filter { it.text("t") == t }

    private fun until(what: String, holds: () -> Boolean) {
        val end = System.currentTimeMillis() + 5000
        while (!holds()) {
            check(System.currentTimeMillis() < end) { what }
            shadowOf(android.os.Looper.getMainLooper()).idle()
            Thread.sleep(5)
        }
    }

    /** The script calls the one who holds the phone `aaaa…`; here the server knows them by their real key. */
    private fun loginAs(id: String, more: String = "", role: String = "admin") {
        val me = Water.member(id, "Gus", role, more = more)
        door.tell("""{"area":"server","t":"status","server":"${Water.URL}","status":"connecting","tries":1,"changed":false}""")
        door.tell(Water.state(me = me))
        door.tell(Water.ready())
        // Told one after the other: seen once the last has come.
        until("the login") { app.core.server(Water.URL)?.let { it.ready && it.me?.id == id && it.me?.avatar == Regex(""""avatar":"(\w+)"""").find(more)?.groupValues?.get(1) } == true }
    }

    private fun photo(w: Int, h: Int, format: Bitmap.CompressFormat = Bitmap.CompressFormat.JPEG, paint: (Int, Int) -> Int = { x, _ -> if (x < w / 2) Color.RED else Color.BLUE }): ByteArray {
        val b = Bitmap.createBitmap(w, h, Bitmap.Config.ARGB_8888)
        b.setPixels(IntArray(w * h) { paint(it % w, it / w) }, 0, w, 0, 0, w, h)
        return ByteArrayOutputStream().also { b.compress(format, 95, it) }.toByteArray()
    }

    private val open = OwnPictures.Limit(256 * 1024, 1024, 1024)

    // ------------------------------------------------------------------ names

    @Test
    fun aNameIsHeldToWhatAServerTakes() {
        assertEquals("Gus of the lake", cleanName("  Gus\n of \u00a0 the\tlake\u0000 "))
        assertEquals("core.name.empty", nameProblem(" \u2003 ", 32))
        assertEquals("core.name.long", nameProblem("x".repeat(33), 32))
        // Counted as the server counts: an emoji is one.
        assertNull(nameProblem("🚣".repeat(32), 32))
        for (bad in listOf("a\u202eb", "a\u200bb", "a\u200db", "\u3164", "a\ud800")) assertEquals("core.name.invisible", nameProblem(bad, 32))
    }

    @Test
    fun aNewNameIsKeptAndSentWhereItIsWorn() {
        loginAs(gus.id)
        assertFalse(app.rename(gus.id, "a\u202eb"))
        assertTrue(app.rename(gus.id, "  Gus   the second "))
        assertEquals("Gus the second", gus.name)
        assertEquals(listOf("Gus the second"), asked("set_name").map { it.text("name") })
        // Kept, and there again at the next start.
        assertEquals("Gus the second", apps.add(AppState(app.context, ScriptDoor(), OpenSeal)).identities.value.first().name)
    }

    // ------------------------------------------------------------- identities

    @Test
    fun anotherIdentityGoesWhereItIsSentAndNowhereElse() {
        val other = app.core.newIdentity("Work").getOrThrow()
        assertNull(app.keepIdentity(other))
        assertEquals("android.settings.identity.already", app.keepIdentity(other))
        assertEquals(gus.id, app.goesTo(Water.URL)?.id)
        app.use(Water.URL, other.id)
        assertEquals(other.id, app.goesTo(Water.URL)?.id)
        assertEquals(other.id, commands("add").last().text("who"))
        // The first cannot be forgotten; the other can, and its server goes back to the first.
        app.forgetIdentity(gus.id)
        assertEquals(2, app.identities.value.size)
        app.forgetIdentity(other.id)
        // What it could read goes too, once the core knows that it is gone; of the first one nothing was asked.
        val told = door.sent.toList()
        assertEquals(1, told.count { "forget_identity" in it })
        assertTrue(told.indexOfLast { "\"identities\"" in it } < told.indexOfFirst { "forget_identity" in it && other.id in it })
        assertEquals(listOf(gus.id), app.identities.value.map { it.id })
        assertEquals("", commands("add").last().text("who"))
        assertEquals(gus.id, app.goesTo(Water.URL)?.id)
    }

    /** One identity did not open at this start: none is removed until it is clear whose what is, and no channel keys go. */
    @Test
    fun nothingIsForgottenWhileAnIdentityDoesNotOpen() {
        val other = app.core.newIdentity("Work").getOrThrow()
        assertNull(app.keepIdentity(other))
        app.use(Water.URL, other.id)
        app.context.getSharedPreferences("schatter", 0).edit().putString("identities", "what is no list").commit()
        app.readIdentities()
        assertTrue(app.store.unreadable)
        assertNull("nobody else in its place", app.goesTo(Water.URL))
        app.forgetIdentity(other.id)
        app.forgetIdentity(gus.id)
        assertTrue(commands("forget_identity").isEmpty())
    }

    @Test
    fun aFileMaySayAnyName() {
        val other = app.core.newIdentity("x").getOrThrow()
        assertNull(app.keepIdentity(other.copy(name = "a\u202e".repeat(500))))
        assertEquals("Gus", app.identities.value.last().name)
    }

    @Test
    fun thereIsAnEndToHowMany() {
        while (app.identities.value.size < MAX_IDENTITIES) assertNull(app.keepIdentity(app.core.newIdentity("n").getOrThrow()))
        assertEquals("android.settings.identity.tooMany", app.keepIdentity(app.core.newIdentity("n").getOrThrow()))
    }

    // --------------------------------------------------------------- pictures

    @Test
    fun aPhotoBecomesASmallSquareOfItsMiddle() {
        // Red, green, blue: only the green in the middle is left.
        val made = prepareAvatar(photo(3000, 1000) { x, _ -> if (x < 1000) Color.RED else if (x < 2000) Color.GREEN else Color.BLUE }, open)
        val b = BitmapFactory.decodeByteArray(made, 0, made.size)
        assertEquals(256 to 256, b.width to b.height)
        for (x in listOf(10, 128, 245)) b.getPixel(x, 128).let { assertTrue("at $x", Color.green(it) > 200 && Color.red(it) < 60 && Color.blue(it) < 60) }
        // A small one is not blown up, and a server that takes less gets less.
        assertEquals(100, prepareAvatar(photo(100, 300), open).let { BitmapFactory.decodeByteArray(it, 0, it.size).width })
        assertEquals(64, prepareAvatar(photo(500, 500), open.copy(width = 64, height = 64)).let { BitmapFactory.decodeByteArray(it, 0, it.size).width })
    }

    @Test
    fun aPhotoTakenSidewaysStandsUprightAndForgetsWhereItWas() {
        // The sensor's picture is red on the left; turned by 90° clockwise, the red is on top.
        val lying = photo(400, 400)
        val exif = byteArrayOf(
            0xff.toByte(), 0xe1.toByte(), 0, 34, 0x45, 0x78, 0x69, 0x66, 0, 0, 0x49, 0x49, 0x2a, 0, 8, 0, 0, 0,
            1, 0, 0x12, 0x01, 3, 0, 1, 0, 0, 0, 6, 0, 0, 0, 0, 0, 0, 0,
        )
        val made = prepareAvatar(lying.copyOfRange(0, 2) + exif + lying.copyOfRange(2, lying.size), open)
        val b = BitmapFactory.decodeByteArray(made, 0, made.size)
        assertTrue(Color.red(b.getPixel(128, 20)) > 200 && Color.blue(b.getPixel(128, 235)) > 200)
        assertFalse(made.decodeToString(throwOnInvalidSequence = false).contains("Exif"))
    }

    @Test
    fun whatSeesThroughStaysAPng() {
        val made = prepareAvatar(photo(300, 300, Bitmap.CompressFormat.PNG) { x, _ -> if (x < 150) Color.TRANSPARENT else Color.RED }, open)
        assertEquals("PNG", made.decodeToString(1, 4))
        assertEquals(0, Color.alpha(BitmapFactory.decodeByteArray(made, 0, made.size).getPixel(10, 10)))
    }

    private fun gif(w: Int, h: Int) = "GIF89a".toByteArray() + byteArrayOf(w.toByte(), (w shr 8).toByte(), h.toByte(), (h shr 8).toByte(), 0x80.toByte(), 0, 0, 0, 0, 0, -1, -1, -1) +
        byteArrayOf(0x2c, 0, 0, 0, 0, w.toByte(), (w shr 8).toByte(), h.toByte(), (h shr 8).toByte(), 0, 2, 2, 0x44, 1, 0, 0x3b)

    private fun refused(key: String, run: () -> Unit) = try {
        run()
        fail("not refused: $key")
    } catch (e: NoPicture) {
        assertEquals(key, e.key)
    }

    @Test
    fun aGifIsSentAsItIsOrNotAtAll() {
        assertArrayEquals(gif(90, 60), prepareAvatar(gif(90, 60), open))
        refused("core.picture.gifSize") { prepareAvatar(gif(1025, 60), open) }
        refused("core.card.gifShape") { prepareCard(gif(90, 60), OwnPictures.Limit(1 shl 18, 1536, 512)) }
        assertArrayEquals(gif(300, 100), prepareCard(gif(300, 100), OwnPictures.Limit(1 shl 18, 1536, 512)))
    }

    @Test
    fun whatIsNoPictureIsSaid() {
        for (bad in listOf(ByteArray(0), "GIF8".toByteArray(), "hello".toByteArray(), photo(50, 50).copyOf(30))) refused("android.settings.pictureUnreadable") { prepareAvatar(bad, open) }
        refused("core.picture.tooLarge") { prepareAvatar(photo(400, 400), open.copy(bytes = 100)) }
        refused("core.card.shape") { prepareCard(photo(1, 1), OwnPictures.Limit(1 shl 18, 1536, 512)) }
    }

    @Test
    fun aCardIsCutAsTheWebClientCutsIt() {
        // What `cardCut` of client/src/lib/look.ts gives for the same sizes.
        assertEquals(Cut(0, 250, 1000, 500, 900, 450), cardCut(1000, 1000, 1536, 512))
        assertEquals(Cut(500, 0, 2000, 500, 900, 225), cardCut(3000, 500, 1536, 512))
        assertEquals(Cut(0, 0, 300, 100, 300, 100), cardCut(300, 100, 1536, 512))
        assertNull(cardCut(1, 1, 1536, 512))
        val made = prepareCard(photo(1200, 1200), OwnPictures.Limit(1 shl 18, 1536, 512))
        BitmapFactory.decodeByteArray(made, 0, made.size).let { assertEquals(900 to 450, it.width to it.height) }
    }

    @Test
    fun aPictureGoesToEveryServerThatHasNone() = runBlocking {
        val face = prepareAvatar(photo(300, 300), open)
        app.ownPictures.set(gus.id, OwnPictures.AVATAR, face)
        app.ownPictures.set(gus.id, OwnPictures.CARD, face)
        // Not under a key it was not chosen for: the script's server still knows someone else.
        assertEquals(0, asked("set_avatar").size + asked("set_card").size)
        loginAs(gus.id)
        until("the picture") { asked("set_avatar").size == 1 && asked("set_card").size == 1 }
        assertArrayEquals(face, Base64.getDecoder().decode(asked("set_avatar").single().text("data")))
        // One that has a picture keeps it, and a card that is the one chosen is not sent again.
        loginAs(gus.id, ""","avatar":"${"9".repeat(64)}","card":"${sha256(face)}"""")
        assertEquals(1 to 1, asked("set_avatar").size to asked("set_card").size)
        // Taken away here, a card is taken away there, also at the next login; it was decided.
        app.ownPictures.set(gus.id, OwnPictures.CARD, null)
        assertEquals(JsonNull, asked("set_card").last()["data"])
        assertTrue(apps.add(AppState(app.context, ScriptDoor(), OpenSeal)).ownPictures.kept.value.getValue(gus.id).let { it.card == null && it.cardDecided && it.avatar.contentEquals(face) })
    }

    @Test
    fun aGuestBringsNoPictureUntilLetIn() = runBlocking {
        app.ownPictures.set(gus.id, OwnPictures.AVATAR, prepareAvatar(photo(300, 300), open))
        fun state(role: String) = Water.state(me = Water.member(gus.id, "Gus", role)).replace(""""version":"0.1.0"""", """"version":"0.1.0","guests":true""")
        door.tell(state("member"))
        until("a guest") { app.core.server(Water.URL)?.let { it.isGuest && it.me?.id == gus.id } == true }
        assertEquals(0, asked("set_avatar").size)
        door.tell(state("regular"))
        until("the picture") { asked("set_avatar").size == 1 }
    }

    // ------------------------------------------------------------------ voice

    @Test
    fun theCoreIsToldWhatOfTheMicrophoneIsSent() {
        app.store.set { it.copy(mode = "ptt", gateThreshold = -30f, gateHold = 9999, noiseSuppression = false) }
        app.store.set { it.copy(theme = "plum") }
        val told = commands("gate")
        // Once at the start and once for the change; a theme is none of its business.
        assertEquals(listOf("voice", "push"), told.map { it.text("mode") })
        assertEquals("-30.0 1500", told.last().let { "${it.text("threshold")} ${it.text("hold")}" })
        assertFalse(told.last().flag("suppress"))
    }

    @Test
    fun loudnessIsOfTheVoiceAndNotOfTheRumble() {
        fun tone(hz: Double, loud: Double): Float {
            val meter = Loudness()
            var last = SILENT
            repeat(20) { f -> last = meter.of(FloatArray(960) { (loud * sin(2 * PI * hz * (f * 960 + it) / 48_000)).toFloat() }, 960) }
            return last
        }
        // A sine is 3 dB below its peak.
        assertEquals(-23f, tone(1000.0, 0.1), 0.2f)
        assertTrue(tone(30.0, 0.1) < -40f)
        assertEquals(SILENT, Loudness().of(FloatArray(960), 960), 0f)
        assertTrue(Loudness().of(FloatArray(960) { Float.NaN }, 960).isFinite())
    }

    // ------------------------------------------------------------------ words

    @Test
    fun everythingThatIsNamedHasAName() {
        app
        assertEquals(Themes.map { it.id }.toSet(), ThemeName.keys)
        for (key in ThemeName.values) assertNotNull(key, Words.find(key))
        for ((key, _) in AccentPicks) assertNotNull(key, Words.find(key))
        for (key in listOf("identity.locked", "identity.already", "identity.tooMany", "pictureUnreadable", "fileUnread")) assertNotNull(key, Words.find("android.settings.$key"))
        assertEquals("Moos", Words.also { it.use("de") }.let { themeName("moss-dark") })
        Words.use("en")
    }

    @Test
    fun thePatchNotesAreReadIntoVersions() {
        val r = parseChangelog("# Title\npreface\n## Unreleased\nA word\nmore of it.\n\n**Voice**\n- One\n  goes on\n- Two\n\n### Empty\n## v0.1.3 (2026-11-24)\r\n* Star\n")
        assertEquals(listOf("Unreleased", "0.1.3"), r.map { it.version })
        assertTrue(r[0].unreleased)
        assertEquals("2026-11-24", r[1].date)
        assertEquals(listOf("A word more of it."), r[0].groups[0].notes)
        assertEquals("Voice" to listOf("One goes on", "Two"), r[0].groups[1].let { it.title to it.items })
        assertEquals(2, r[0].groups.size)
        val own = parseChangelog(app.context.assets.open("CHANGELOG.md").bufferedReader().readText())
        assertEquals(File("../../CHANGELOG.md").readLines().count { it.startsWith("## ") }, own.size)
        assertTrue(own.all { it.groups.isNotEmpty() })
    }

    @Test
    fun theLicencesOfWhatIsInsideAreInside() {
        val text = app.context.assets.open("notices.txt").bufferedReader().readText()
        for (part in listOf("androidx.compose.foundation:foundation", "org.jetbrains.kotlin:kotlin-stdlib", "tokio 1.", "nnnoiseless", "TERMS AND CONDITIONS FOR USE, REPRODUCTION, AND DISTRIBUTION", "Permission is hereby granted")) {
            assertTrue(part, part in text)
        }
        // Not what is Schatter's own, nor what only the tests need.
        assertFalse(text.contains("schatter-core") || text.contains("tempfile 3"))
    }
}
