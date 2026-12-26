package de.schatter.android

import de.schatter.android.core.Message
import de.schatter.android.core.MetaFile
import de.schatter.android.core.Role
import de.schatter.android.core.Server
import de.schatter.android.core.Member
import de.schatter.android.core.FileRef
import de.schatter.android.core.filesPart
import de.schatter.android.core.validFileName
import de.schatter.android.core.validFolder
import de.schatter.android.platform.PickedFolder
import de.schatter.android.ui.chat.filesLabel
import de.schatter.android.ui.files.FileEntry
import de.schatter.android.ui.files.SortBy
import de.schatter.android.ui.files.canActOnFile
import de.schatter.android.ui.files.clock
import de.schatter.android.ui.files.filesOf
import de.schatter.android.ui.files.folderTree
import de.schatter.android.ui.files.opensAs
import de.schatter.android.ui.files.sorted
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Test
import java.io.File

/** Where files lie, who may change them and what is opened, as the web client has it (client/src/lib/files.ts); how a message lists them is in [FilesTest]. */
class FileNamesTest {
    private val h = "ab".repeat(32)

    private fun message(files: String, held: List<FileRef> = emptyList()) = Message(1, "m", "c", "u", "", """{"files":$files}""", 0, 0, files = held)

    @Test
    fun whatIsWrittenReadsTheSame() {
        val files = listOf(MetaFile(h, "a \"b\".jpg", 5, "image/jpeg", 4, 3, "cd".repeat(32), true), MetaFile("cd".repeat(32), "ü", 1, "text/plain"))
        assertEquals("""{"h":"${files[1].h}","n":"ü","s":1,"m":"text/plain"}""", filesPart(files.drop(1)).removeSurrounding("[", "]"))
        assertEquals(files, filesOf(message(filesPart(files))).map { MetaFile(it.hash, it.name, it.size, it.type, it.width, it.height, it.thumb, it.spoiler) })
                assertEquals("📎 ü", filesLabel(message(filesPart(files.drop(1)))))
        assertEquals("", filesLabel(message("[]")))
    }

    @Test
    fun namesAreHeldToTheServersRules() {
        assertTrue(validFileName("a.txt") && validFileName("x".repeat(255)))
        for (bad in listOf("", ".", "..", "a/b", "a\\b", "a\nb", "\uD800", "ü".repeat(128))) assertFalse(bad, validFileName(bad))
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
