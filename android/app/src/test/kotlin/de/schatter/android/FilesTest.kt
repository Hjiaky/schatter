package de.schatter.android

import de.schatter.android.core.Message
import de.schatter.android.core.MetaFile
import de.schatter.android.core.Role
import de.schatter.android.core.Server
import de.schatter.android.core.Member
import de.schatter.android.core.FileRef
import de.schatter.android.core.filesOf
import de.schatter.android.core.filesPart
import de.schatter.android.core.metaFiles
import de.schatter.android.core.safeFileName
import de.schatter.android.core.validFileName
import de.schatter.android.core.validFolder
import de.schatter.android.platform.PickedFolder
import de.schatter.android.ui.chat.filesLabel
import de.schatter.android.ui.files.FileEntry
import de.schatter.android.ui.files.SortBy
import de.schatter.android.ui.files.canActOnFile
import de.schatter.android.ui.files.clock
import de.schatter.android.ui.files.folderTree
import de.schatter.android.ui.files.opensAs
import de.schatter.android.ui.files.sorted
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Test
import java.io.File

/** What files are called and where they lie, as the web client reads it (client/src/lib/files.ts). */
class FilesTest {
    private val h = "ab".repeat(32)
    private fun meta(file: String) = """{"files":[$file]}"""

    @Test
    fun aListOfFilesIsReadStrictly() {
        val t = "cd".repeat(32)
        val good = metaFiles(meta("""{"h":"$h","n":"a.jpg","s":5,"m":"image/jpeg","w":4,"ht":3,"t":"$t","sp":true}""")).single()
        assertEquals(MetaFile(h, "a.jpg", 5, "image/jpeg", 4, 3, t, true), good)
        assertTrue(good.isPicture)
        for (bad in listOf(
            """{"h":"x","n":"a","s":5}""", """{"h":"$h","n":"a/b","s":5}""", """{"h":"$h","n":"..","s":5}""", """{"h":"$h","n":"","s":5}""",
            """{"h":"$h","n":"a","s":0}""", """{"h":"$h","n":"a","s":-1}""", """{"h":"$h","n":"a","s":"5"}""", """{"h":"$h","n":"a","s":1e99}""",
            """{"h":"$h","n":5,"s":5}""", """{"n":"a","s":5}""", "null", "[]", "7",
        )) assertEquals(bad, emptyList<MetaFile>(), metaFiles(meta(bad)))
        for (bad in listOf(null, "", "nonsense", "[]", "{}", """{"files":{}}""", """{"files":null}""", "[".repeat(5000))) assertEquals(emptyList<MetaFile>(), metaFiles(bad))
        // A size that is none is no size, and half of one neither.
        val odd = metaFiles(meta("""{"h":"$h","n":"a","s":5,"m":7,"w":70000,"ht":3,"t":"x","sp":"true"}""")).single()
        assertEquals(MetaFile(h, "a", 5, "application/octet-stream"), odd)
        // Ten at most, each once.
        val many = (0 until 40).joinToString(",") { """{"h":"${"%064x".format(it % 20)}","n":"$it","s":1}""" }
        assertEquals((0 until 10).map { "$it" }, metaFiles(meta(many)).map { it.n })
    }

    @Test
    fun whatIsWrittenReadsTheSame() {
        val files = listOf(MetaFile(h, "a \"b\".jpg", 5, "image/jpeg", 4, 3, "cd".repeat(32), true), MetaFile("cd".repeat(32), "ü", 1, "text/plain"))
        assertEquals("""{"h":"${files[1].h}","n":"ü","s":1,"m":"text/plain"}""", filesPart(files.drop(1)).removeSurrounding("[", "]"))
        assertEquals(files, metaFiles("""{"files":${filesPart(files)}}"""))
    }

    @Test
    fun aFileIsShownUnderTheNameItsAuthorSigned() {
        fun shown(name: String, vararg refs: FileRef, pending: Boolean = false) = filesOf(
            Message(1, "m", "c", "u", "", meta("""{"h":"$h","n":"$name","s":5}"""), 0, 0, files = refs.toList()), pending,
        ).single()
        val same = shown("a.txt", FileRef("1", h, "a.txt"))
        assertEquals(Triple("a.txt", null, false), Triple(same.name, same.filed, same.gone))
        assertEquals("b.txt", shown("a.txt", FileRef("1", h, "b.txt")).filed)
        // A name of the server's that pretends to be another is not repeated.
        assertNull(shown("a.txt", FileRef("1", h, "gpj\u202Eexe")).filed)
        assertEquals("photo_gpj.exe", shown("photo\u202Egpj.exe", FileRef("1", h, "x")).name)
        assertTrue(shown("a.txt").gone)
        assertTrue(shown("a.txt", FileRef("1", "cd".repeat(32), "a.txt")).gone)
        assertFalse(shown("a.txt", pending = true).gone)
        assertEquals("📎 a.txt", filesLabel(meta("""{"h":"$h","n":"a.txt","s":5}""")))
        assertEquals("", filesLabel("{}"))
    }

    @Test
    fun namesAreMadeFitForTheServer() {
        for ((raw, clean) in listOf(
            " a.txt " to "a.txt", "../../etc/passwd" to ".._.._etc_passwd", "a\\b" to "a_b", "a\nb\u0000" to "a_b_",
            "" to "file", "." to "file", ".." to "file", "  " to "file", "\uD800x" to "_x", "Ünï 🌊.png" to "Ünï 🌊.png",
        )) assertEquals(clean, safeFileName(raw))
        val long = safeFileName("🌊".repeat(100) + ".png")
        assertTrue(long.toByteArray().size <= 255 && validFileName(long))
        assertEquals("🌊".repeat(63), long)
        assertTrue(validFolder("/") && validFolder("/a/b c") && validFolder("/1/2/3/4/5/6/7/8"))
        for (bad in listOf("", "a", "//", "/a/", "/a/../b", "/1/2/3/4/5/6/7/8/9", "/" + "x".repeat(65))) assertFalse(bad, validFolder(bad))
    }

    @Test
    fun foldersStandBelowTheirParents() {
        assertEquals(listOf("/", "/a", "/a/b", "/a/b/c", "/a-b", "/z"), folderTree(listOf("/z", "/a-b", "/a/b/c", "/", "/a")))
        // What is no folder leads to an end all the same.
        assertTrue(folderTree(listOf("", "x", "x/y", "//")).size < 9)
        val odd = FileEntry("1", folder = "no folder", name = "a/b", hash = h)
        assertEquals("/", odd.at)
        assertEquals("a_b", odd.shown)
        assertEquals("no folder/a/b", odd.place)
    }

    @Test
    fun whoMayChangeAFile() {
        fun server(role: Role) = Server("s", me = Member("me", "Me", role), members = mapOf("mod" to Member("mod", "M", Role.MOD), "reg" to Member("reg", "R", Role.REGULAR)))
        assertTrue(canActOnFile(server(Role.MEMBER), "me"))
        assertTrue(canActOnFile(server(Role.MOD), "reg") && canActOnFile(server(Role.MOD), "gone"))
        assertFalse(canActOnFile(server(Role.MOD), "mod") || canActOnFile(server(Role.REGULAR), "mod"))
        assertTrue(canActOnFile(server(Role.ADMIN), "mod") && canActOnFile(server(Role.REGULAR), "reg"))
        assertFalse(canActOnFile(Server("s"), "reg"))
    }

    @Test
    fun filesAreSorted() {
        val files = listOf(FileEntry("1", name = "b", hash = h, size = 1, ts = 3), FileEntry("2", name = "A", hash = h, size = 9, ts = 2), FileEntry("3", name = "c", hash = h, size = 5, ts = 1))
        fun ids(by: SortBy, up: Boolean) = sorted(files, Server("s"), by, up).joinToString("") { it.id }
        assertEquals("213", ids(SortBy.NAME, true))
        assertEquals("231", ids(SortBy.SIZE, false))
        assertEquals("321", ids(SortBy.DATE, true))
    }

    @Test
    fun whatCanDoHarmIsOnlySaved() {
        for (name in listOf("a.apk", "photo.jpg.apk", "a.html", "a.svg", "a.xml", "a.js", "a.jar", "a.exe", "a", "a.", ".pdf ", "a.docm", "pdf", "a.zip")) assertNull(name, opensAs(name))
        assertEquals("application/pdf", opensAs("Bill.PDF"))
        assertEquals("image/jpeg", opensAs("a.b.jpg"))
    }

    @Test
    fun timesAreShort() {
        assertEquals(listOf("0:00", "0:59", "3:07", "1:02:07"), listOf(999L, 59_999, 187_000, 3_727_000).map(::clock))
    }

    @Test
    fun anIdentityIsKnownByWhatIsInIt() {
        fun holds(text: String) = File.createTempFile("holds", null).run {
            writeText(text)
            PickedFolder.holdsIdentity(this).also { delete() }
        }
        assertTrue(holds("""{"type":"schatter-identity","v":1}""") && holds("""{"secret":"x"}""") && holds("""{"secretKey":null}"""))
        assertFalse(holds("") || holds("secret") || holds("[]") || holds("""{"name":"secret"}"""))
    }
}
