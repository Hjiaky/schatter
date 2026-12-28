package de.schatter.android

import de.schatter.android.core.CaseGain
import de.schatter.android.core.Core
import de.schatter.android.core.Server
import de.schatter.android.core.Status
import de.schatter.android.core.casesOn
import de.schatter.android.core.fuseTakes
import de.schatter.android.ui.cards.art
import kotlinx.coroutines.flow.first
import kotlinx.coroutines.flow.mapNotNull
import kotlinx.coroutines.runBlocking
import kotlinx.coroutines.withTimeout
import kotlinx.serialization.json.put
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.RobolectricTestRunner
import org.robolectric.annotation.Config
import java.nio.file.Files

/** Cases all the way through the real server: given, opened by its dice, worn, thrown away, switched off. */
@RunWith(RobolectricTestRunner::class)
@Config(sdk = [36], application = android.app.Application::class)
class CasesServerTest {
    private val core = Core()

    private suspend fun until(what: (Server) -> Boolean): Server =
        core.servers.mapNotNull { all -> all.firstOrNull()?.takeIf(what) }.first()

    @Test
    fun aCaseIsGivenOpenedWornAndItsItemThrownAway() {
        val data = Files.createTempDirectory("schatter-android").toFile()
        val server = ProcessBuilder(
            System.getProperty("schatter.server"), "--listen", "127.0.0.1:0", "--voice-port", "0", "--voice-ip", "127.0.0.1",
            "--data-dir", data.path, "--guest-mode", "off",
        ).redirectErrorStream(true).apply { environment()["NO_COLOR"] = "1" }.start()
        try {
            val out = server.inputStream.bufferedReader()
            val claim = generateSequence { out.readLine() }.firstNotNullOf { Regex("""https?://\S+#claim=\S+""").find(it)?.value }
            Thread { out.forEachLine { } }.apply { isDaemon = true }.start()
            runBlocking { withTimeout(30_000) { through(claim, data.resolve("cache").path) } }
        } finally {
            core.stop()
            server.destroy()
            data.deleteRecursively()
        }
    }

    private suspend fun through(claim: String, cache: String) {
        val gus = core.newIdentity("Gus").getOrThrow()
        assertNull(core.start(listOf(gus), emptyList(), cache))
        val link = core.link(claim).getOrThrow()
        core.add(link.address, link.invite, link.claim)
        val s = until { it.status == Status.READY && it.info != null && it.cases != null }
        val at = s.address
        // A new server has cases off until its owner switches them on.
        assertFalse(s.casesOn)
        assertNull(core.act(at, "cases") { put("on", true) })
        until { it.casesOn }
        assertEquals(0, s.cases?.n)
        assertEquals("cases.refused.none", core.cases.open(at).refused)

        // Whoever claimed the server owns it, and may give; no more than the server says at once.
        assertNull(core.cases.gift(at, gus.id, 2))
        assertEquals(CaseGain(2, gift = true), until { it.cases?.n == 2 }.caseGain)
        assertTrue(core.cases.gift(at, gus.id, 1000)!!.isNotEmpty())

        val item = core.cases.open(at).item!!
        val held = until { it.cases?.items?.isNotEmpty() == true }
        assertEquals(listOf(item), held.cases?.items)
        assertEquals(1, held.cases?.n)
        assertEquals(item.seed.toString(16), item.art().seed)

        // What is worn, everyone sees on the card.
        core.cases.wear(at, item.id)
        val worn = until { it.cases?.worn == item.id && it.members[gus.id]?.skin != null }
        assertEquals(item.art(), worn.members[gus.id]?.skin?.art())

        // Ten that are not there, and too few: the server's word, said in ours, and nothing is taken.
        assertEquals(10, s.fuseTakes)
        assertEquals("cases.fuse.refused.gone", core.cases.fuse(at, List(10) { "0".repeat(15) + it }).refused)
        assertEquals("cases.fuse.refused.other", core.cases.fuse(at, listOf(item.id)).refused)
        assertEquals(listOf(item), core.servers.value.first().cases?.items)

        core.cases.drop(at, item.id)
        val gone = until { it.cases?.items?.isEmpty() == true && it.members[gus.id]?.skin == null }
        assertNull(gone.cases?.worn)

        assertNull(core.act(at, "cases") { put("on", false) })
        until { !it.casesOn }
        assertEquals("cases.refused.off", core.cases.open(at).refused)
    }
}
