package de.schatter.android

import de.schatter.android.core.WireJson
import org.junit.Assert.assertEquals
import org.junit.Assert.assertTrue
import org.junit.Test
import java.io.File

class WordsTest {
    private fun table(language: String): Map<String, String> =
        WireJson.decodeFromString(File("build/generated/assets/fromClient/words/$language.json").readText())

    /** `t("a.b")`, `tn("a.b")`: a key nobody has words for would show as it is. */
    @Test
    fun everyKeyTheAppUsesHasWords() {
        val en = table("en").keys
        val used = File("src/main/kotlin").walk().filter { it.extension == "kt" }.flatMap { file ->
            Regex("""\b(tn?)\(\s*"([\w.]+)"""").findAll(file.readText()).map { Triple(file.name, it.groupValues[1], it.groupValues[2]) }
        }.toList()
        assertTrue(used.size > 10)
        val missing = used.filter { (_, f, key) -> if (f == "tn") "${key}_other" !in en else key !in en }
        assertEquals(emptyList<Any>(), missing)
    }

    /** What is chosen first and put into words later, in the Rust side too, is no `t("a.b")`. */
    @Test
    fun everyKeyOfEncryptedChannelsHasWords() {
        val en = table("en").keys
        val used = listOf("src/main/kotlin", "../rust/src").associateWith { root ->
            File(root).walk().filter { it.extension in setOf("kt", "rs") }
                .flatMap { Regex(""""((?:android\.)?encrypted\.\w+)"""").findAll(it.readText()).map { m -> m.groupValues[1] } }
                .toSet() - "encrypted.made" // What an update is called, no text.
        }
        for ((root, keys) in used) {
            assertTrue(root, keys.size > 5)
            assertEquals(root, emptySet<String>(), keys.filter { it !in en && "${it}_other" !in en }.toSet())
        }
    }

    @Test
    fun bothLanguagesSayTheSameThings() {
        val en = table("en")
        val de = table("de")
        assertEquals(en.keys, de.keys)
        val holes = Regex("""\{\w+}""")
        // A German plural may name the count where English says "one", never something English has not.
        for ((key, text) in de) {
            val known = holes.findAll(en.getValue(key)).map { it.value }.toSet() + "{count}"
            assertTrue(key, holes.findAll(text).all { it.value in known })
        }
    }

    /** `has("x")`: what no server says is never offered, and nobody notices. */
    @Test
    fun everyFeatureAskedForIsOneAServerHas() {
        val proto = File("../../server/src/proto.rs").readText().substringAfter("pub const FEATURES").substringBefore("];")
        val known = Regex(""""(\w+)"""").findAll(proto).map { it.groupValues[1] }.toSet()
        val asked = File("src/main/kotlin").walk().filter { it.extension == "kt" }
            .flatMap { f -> Regex("""\bhas\("(\w+)"\)""").findAll(f.readText()).map { f.name to it.groupValues[1] } }.toList()
        assertTrue(known.size > 20 && asked.size > 10)
        assertEquals(emptyList<Any>(), asked.filter { it.second !in known })
    }
}
