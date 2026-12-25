package de.schatter.android

import de.schatter.android.core.FileRef
import de.schatter.android.core.Message
import de.schatter.android.ui.files.Frame
import de.schatter.android.ui.files.MAX_SCALE
import de.schatter.android.ui.files.View
import de.schatter.android.ui.files.filesOf
import de.schatter.android.ui.files.formatBytes
import de.schatter.android.ui.files.safeFileName
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Test

/** What needs no phone: the arithmetic of the viewer, names, and what a message says of its files. */
class FilesTest {
    private val big = Frame(2000f, 1000f, 1000f, 800f)

    @Test
    fun aPictureFitsAndASmallOneIsNotBlownUp() {
        assertEquals(View(0.5f, 0f, 150f), big.fit())
        assertFalse(big.zoomedIn(big.fit()))
        assertEquals(View(1f, 480f, 385f), Frame(40f, 30f, 1000f, 800f).fit())
    }

    @Test
    fun zoomingKeepsThePointUnderTheFingersAndStaysInBounds() {
        val before = big.fit()
        val after = big.zoomTo(before, 2f, 300f, 420f)
        assertEquals((300 - before.x) / before.scale, (300 - after.x) / after.scale, 0.01f)
        assertEquals((420 - before.y) / before.scale, (420 - after.y) / after.scale, 0.01f)
        assertEquals(MAX_SCALE, big.zoomBy(before, 1000f, 500f, 400f).scale)
        assertEquals(before, big.zoomBy(before, 0.1f, 500f, 400f))
        val own = big.zoomTo(before, 1f, 500f, 400f)
        assertEquals(View(1f, 0f, 0f), big.panBy(own, 1e6f, 1e6f))
        assertEquals(View(1f, -1000f, -200f), big.panBy(own, -1e6f, -1e6f))
        assertEquals(1f, big.toggleAt(before, 500f, 400f).scale)
        assertEquals(before, big.toggleAt(own, 10f, 10f))
    }

    @Test
    fun numbersThatAreNoneLeadNowhere() {
        val odd = floatArrayOf(Float.NaN, Float.POSITIVE_INFINITY, Float.NEGATIVE_INFINITY, 0f, -1f)
        for (a in odd) for (b in odd) {
            for (f in listOf(big, Frame(a, b, 1000f, 800f), Frame(10f, 10f, a, b))) {
                for (v in listOf(f.fit(), f.clamp(View(a, b, a)), f.zoomBy(f.fit(), a, b, b), f.panBy(f.fit(), a, b), f.toggleAt(View(b, a, a), a, b))) {
                    assertTrue("$f $v", v.scale.isFinite() && v.x.isFinite() && v.y.isFinite())
                }
            }
        }
    }

    @Test
    fun aNameIsNoPath() {
        for ((raw, safe) in listOf(
            "boat.jpg" to "boat.jpg", "../../etc/passwd" to ".._.._etc_passwd", ".." to "file", "" to "file", " . " to "file",
            "a\\b\u0000\n.png" to "a_b__.png", "photo\u202Egpj.exe" to "photo_gpj.exe", "Übergröße ⛵.png" to "Übergröße ⛵.png", "\uD83D.png" to "_.png",
        )) assertEquals(safe, safeFileName(raw))
        assertEquals(255, safeFileName("a".repeat(1000)).length)
        assertEquals("⛵".repeat(85), safeFileName("⛵".repeat(400)))
    }

    private fun files(meta: String?, held: List<FileRef> = emptyList()) =
        filesOf(Message(seq = 1, id = "m", channel = "c", author = "a", content = "", meta = meta, ts = 0, at = 0, files = held))

    @Test
    fun whatDoesNotFitIsNoFile() {
        val h = "ab".repeat(32)
        for (bad in listOf(
            null, "", "nonsense", "[]", "{}", """{"files":{}}""", """{"files":[1,null,[],{}]}""", "[".repeat(100_000),
            """{"files":[{"h":"../x","n":"a","s":1}]}""", """{"files":[{"h":"$h","n":"a/b","s":1}]}""", """{"files":[{"h":"$h","n":"..","s":1}]}""",
            """{"files":[{"h":"$h","n":"a","s":0}]}""", """{"files":[{"h":"$h","n":"a","s":-5}]}""", """{"files":[{"h":["$h"],"n":"a","s":1}]}""",
        )) assertEquals(bad?.take(80), 0, files(bad).size)
        val one = files("""{"files":[{"h":"$h","n":"a.png","s":5,"m":"image/png","w":99999999,"ht":3,"t":"$h"},{"h":"$h","n":"again","s":1}]}""", listOf(FileRef("id", h, "other"))).single()
        assertEquals(listOf("a.png", null, null, "id"), listOf(one.name, one.width, one.height, one.id))
        assertTrue(one.isPicture)
        val many = (0..50).joinToString { """{"h":"${"%064x".format(it)}","n":"a","s":1}""" }
        assertEquals(10, files("""{"files":[$many]}""").size)
    }

    @Test
    fun sizesAreWritten() {
        assertEquals(listOf("5 B", "1.5 KB", "2.0 MB"), listOf(formatBytes(5), formatBytes(1536), formatBytes(2L shl 20)))
    }
}
