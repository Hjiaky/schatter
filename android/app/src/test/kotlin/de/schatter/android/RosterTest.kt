package de.schatter.android

import android.app.Application
import androidx.compose.ui.graphics.toArgb
import de.schatter.android.core.Group
import de.schatter.android.core.Member
import de.schatter.android.core.Role
import de.schatter.android.core.Skin
import de.schatter.android.ui.people.Presence
import de.schatter.android.ui.people.cssColour
import de.schatter.android.ui.people.fingerprint
import de.schatter.android.ui.people.formatBytes
import de.schatter.android.ui.people.formatDay
import de.schatter.android.ui.people.formatShare
import de.schatter.android.ui.people.formatSpan
import de.schatter.android.ui.people.pokeLine
import de.schatter.android.ui.people.readOrNull
import de.schatter.android.ui.people.rosterOf
import de.schatter.android.ui.people.sharedNames
import org.junit.Assert.assertEquals
import org.junit.Assert.assertNotNull
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.RobolectricTestRunner
import org.robolectric.annotation.Config
import java.util.Locale

@RunWith(RobolectricTestRunner::class)
@Config(sdk = [36], application = Application::class)
class RosterTest {
    private fun m(id: String, name: String, role: Role = Role.REGULAR, online: Boolean = true, groups: List<String> = emptyList()) =
        Member(id, name, role, online, groups = groups)

    private fun roster(vararg all: Member, former: Map<String, String> = emptyMap(), guests: Boolean = true) =
        rosterOf(all.toList(), former, listOf(Group("a", "A"), Group("b", "B")), guests, Locale.ENGLISH)

    @Test
    fun byRoleThenByNameWithGuestsAtTheEnd() {
        val r = roster(
            m("1", "zoe"), m("2", "Émile"), m("3", "Anna", online = false), m("4", "Fred"), m("5", "Zed", Role.OWNER), m("6", "Mo", Role.MOD),
            m("7", "Aaron", Role.MEMBER, online = false), m("8", "Yan", Role.MEMBER), m("9", "Fred"),
        )
        assertEquals(listOf("5", "6", "2", "4", "9", "1"), r.online.map { it.member.id })
        assertEquals(listOf("3"), r.offline.map { it.member.id })
        assertEquals("who is online first", listOf("8", "7"), r.guests.map { it.member.id })
        assertEquals(9, r.size)
        assertEquals("on a server without that role nobody is a guest", 0, roster(m("7", "Aaron", Role.MEMBER), guests = false).guests.size)
    }

    @Test
    fun namesakesAreToldApartByTheirKeys() {
        assertEquals(setOf("a", "b"), sharedNames(listOf("a" to "Mo", "b" to "  mo ", "c" to "Ines", "d" to "Ｉｎａ")))
        assertEquals(setOf("x", "y"), sharedNames(listOf("x" to "Anna  Maria", "y" to "anna maria")))
        assertEquals(emptySet<String>(), sharedNames(listOf("a" to "Mo", "a" to "Mo")))
        val id = "1a2b3c4d5e6f7788" + "0".repeat(48)
        val r = roster(m(id, "Mo"), m("2", "Ines"), former = mapOf("9" to "MO", "2" to "Mo"))
        assertEquals("1a2b·3c4d", r.online.first { it.member.id == id }.tag)
        assertNull(r.online.first { it.member.id == "2" }.tag)
        assertEquals("1a2b 3c4d 5e6f 7788", fingerprint(id))
    }

    @Test
    fun aGroupThatIsGoneIsNotShown() =
        assertEquals(listOf("A", "B"), roster(m("1", "Mo", groups = listOf("b", "gone", "a"))).online[0].groups.map { it.name })

    @Test
    fun findsByNameAndByKey() {
        val r = roster(m("1a2b3c4d", "Émile"), m("ffff0000", "Mo", Role.MEMBER), m("ffff1111", "Moritz", online = false))
        assertEquals(listOf("Moritz", "Mo"), r.find(" MO ").map { it.member.name })
        assertEquals(listOf("Émile"), r.find("1a2b·3c").map { it.member.name })
        assertEquals("three signs of a key are no key", 0, r.find("fff").size)
    }

    @Test
    fun thousandsAreSortedInAMoment() {
        val many = List(10_000) { m("%064x".format(it * 7919L), "Person ${it * 31 % 9_973}", Role.entries[1 + it % 5], it % 3 == 0) }
        rosterOf(many, emptyMap(), emptyList(), true, Locale.GERMAN)
        val from = System.nanoTime()
        val r = rosterOf(many, emptyMap(), emptyList(), true, Locale.GERMAN)
        assertEquals(10_000, r.size)
        // Far above what it takes; it catches a list that is walked once for each person in it.
        assertTrue((System.nanoTime() - from) / 1_000_000 < 3_000)
    }

    @Test
    fun aPokeIsOneLine() {
        assertEquals("come here", pokeLine("  come here "))
        assertEquals("", pokeLine("  "))
        assertEquals(100, pokeLine("⛵".repeat(300))!!.codePointCount(0, pokeLine("⛵".repeat(300))!!.length))
        assertEquals("😀".repeat(100), pokeLine("😀".repeat(101)))
        for (bad in listOf("a\nb", "a\u202Eb", "a\u2067b", "a\u2028b", "a\u0000b", "a\u0085b")) assertNull(pokeLine(bad))
    }
}
