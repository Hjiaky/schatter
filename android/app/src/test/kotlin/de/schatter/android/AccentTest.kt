package de.schatter.android

import de.schatter.android.ui.theme.Accent
import de.schatter.android.ui.theme.AccentPicks
import de.schatter.android.ui.theme.Look
import de.schatter.android.ui.theme.Themes
import de.schatter.android.ui.theme.worn
import org.junit.Assert.assertEquals
import org.junit.Assert.assertTrue
import org.junit.Test
import java.io.File
import java.security.MessageDigest

/** An accent of one's own is worn as client/public/theme.js wears it: resources/accent.txt is what the JavaScript worked out. */
class AccentTest {
    private val lines = File("src/test/resources/accent.txt").readLines().filter { it.isNotEmpty() }

    @Test
    fun theValuesAreOfTheScriptAsItIs() {
        val script = File("../../client/public/theme.js").readText().replace("\r\n", "\n")
        val hash = MessageDigest.getInstance("SHA-256").digest(script.toByteArray()).joinToString("") { "%02x".format(it) }
        assertEquals("theme.js has changed: node android/app/src/test/accent.mjs, and see that Theme.kt follows", hash, lines.first())
    }

    @Test
    fun everyAccentIsWornAsInTheBrowser() {
        val rows = lines.drop(1)
        assertEquals(Themes.map { it.id }.toSet(), rows.map { it.substringBefore(' ') }.toSet())
        for (row in rows) {
            val part = row.split(' ')
            val (hue, chroma, l, c, h) = part.drop(1).map(String::toDouble)
            val worn = Themes.first { it.id == part[0] }.worn(Accent(hue, chroma))
            assertEquals(row, l, worn.l, 1e-9)
            assertEquals(row, c, worn.c, 1e-9)
            assertEquals(row, h, worn.h, 1e-9)
        }
    }

    @Test
    fun whatIsNoColourIsWornAllTheSame() {
        for (theme in Themes) for (v in listOf(Double.NaN, Double.POSITIVE_INFINITY, -1e300)) {
            val worn = theme.worn(Accent(v, v))
            assertTrue(worn.h in 0.0..360.0 && worn.c in 0.0..0.3)
        }
    }

    @Test
    fun thePicksAreThoseOfTheWebClient() {
        val source = File("../../client/src/lib/themes.ts").readText()
        val there = Regex("""\{ key: '(\w+)', hue: ([\d.]+), chroma: ([\d.]+) }""").findAll(source)
            .map { "settings.look.pick.${it.groupValues[1]}" to Accent(it.groupValues[2].toDouble(), it.groupValues[3].toDouble()) }.toList()
        assertEquals(there, AccentPicks)
    }

    @Test
    fun withoutOneTheThemeKeepsItsOwn() {
        for (theme in Themes) {
            val look = Look(theme)
            assertEquals(theme.accentL, look.worn.l, 0.0)
            assertEquals(theme.accentC, look.worn.c, 0.0)
        }
    }
}
