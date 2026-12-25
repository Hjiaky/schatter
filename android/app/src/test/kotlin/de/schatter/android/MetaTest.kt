package de.schatter.android

import de.schatter.android.ui.chat.Meta
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Test

/** `meta` is JSON that anyone wrote: what does not read is not there, and nothing throws. */
class MetaTest {
    private val here = "general"
    private val hash = "a".repeat(64)
    private fun of(meta: String?) = Meta.of(meta, here)

    @Test
    fun whatIsWellFormedIsRead() {
        val m = of("""{"re":"01J","at":["me"],"files":[{"h":"$hash","n":"holiday.jpg","s":5}]}""")
        assertEquals("01J", m.re)
        assertTrue(m.mentions("me"))
        assertFalse(m.mentions("you"))
        assertEquals(listOf("holiday.jpg"), m.files)
        assertTrue(of("""{"all":true}""").mentions("you"))
    }

    @Test
    fun whatIsNotIsNothing() {
        val odd = listOf(
            null, "", "x", "[]", "1", "null", "\"re\"", "{", """{"re":5,"at":"me","all":"yes","files":{},"game":[]}""",
            """{"re":"../../x","at":[1,null,{}],"files":[1,null,[],{"h":"$hash"}],"game":{"v":"1"}}""",
            """{"re":"${"a".repeat(65)}"}""", "[".repeat(50_000), "{\"a\":".repeat(20_000),
        )
        for (meta in odd) {
            val m = of(meta)
            assertNull(meta?.take(80), m.re)
            assertFalse(m.mentions("me") || m.game)
            assertEquals(emptyList<String>(), m.files)
        }
    }

    @Test
    fun aFileIsNamedOnlyByWhatCanBeAName() {
        fun file(n: String, h: String = hash) = """{"h":"$h","n":"$n","s":1}"""
        for (bad in listOf("", ".", "..", "a/b", "a\\\\b", "a\\nb", "\\ud800", "x".repeat(256))) assertEquals(bad, emptyList<String>(), of("""{"files":[${file(bad)}]}""").files)
        // One file twice is one, and there are ten at most.
        assertEquals(1, of("""{"files":[${file("a")},${file("b")}]}""").files.size)
        assertEquals(10, of("""{"files":[${(10..40).joinToString(",") { file("f$it", "$it".repeat(32)) }}]}""").files.size)
    }

    @Test
    fun aGameIsOneOnlyInItsOwnChannel() {
        fun game(channel: String = here, seats: String = "2", name: String = "Pool") =
            """{"game":{"v":1,"name":"$name","wasm":"$hash","table":"${"T".repeat(16)}","channel":"$channel","seats":$seats}}"""
        assertTrue(of(game()).game)
        for (bad in listOf(game("other"), game(seats = "0"), game(seats = "\"2\""), game(seats = "2.5"), game(name = ""), game(name = "x".repeat(33)))) assertFalse(bad, of(bad).game)
    }
}
