package de.schatter.android.ui

import android.content.res.AssetManager
import android.icu.text.PluralRules
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.setValue
import de.schatter.android.core.WireJson
import java.util.Locale

/**
 * The words of the app: the web client's (client/src/locales) and its own (android/locales), which
 * the build puts into the assets. A text is looked up where it is shown, so a change of language
 * shows at once.
 */
object Words {
    /** Each under its own name. */
    val languages = listOf("en" to "English", "de" to "Deutsch")

    private var tables: Map<String, Map<String, String>> = emptyMap()

    /** The language in use. */
    var language by mutableStateOf("en")
        private set

    fun load(assets: AssetManager) {
        if (tables.isNotEmpty()) return
        tables = languages.associate { (id, _) ->
            id to WireJson.decodeFromString<Map<String, String>>(assets.open("words/$id.json").bufferedReader().use { it.readText() })
        }
    }

    /** Takes the setting: a language, or `system` for the phone's. */
    fun use(choice: String) {
        language = choice.takeIf { c -> languages.any { it.first == c } }
            ?: Locale.getDefault().language.takeIf { c -> languages.any { it.first == c } }
            ?: "en"
    }

    val locale: Locale get() = Locale.forLanguageTag(language)

    fun find(key: String): String? = tables[language]?.get(key) ?: tables["en"]?.get(key)

    internal fun form(count: Int): String = PluralRules.forLocale(locale).select(count.toDouble())
}

private fun fill(text: String, values: Array<out Pair<String, Any?>>): String =
    if (values.isEmpty()) text else Regex("\\{(\\w+)\\}").replace(text) { m -> values.firstOrNull { it.first == m.groupValues[1] }?.second?.toString() ?: m.value }

/** The text for [key], with `{name}` in it replaced by what stands beside `name` in [values]. */
fun t(key: String, vararg values: Pair<String, Any?>): String = fill(Words.find(key) ?: key, values)

/** The text for [count] things: `key_one`, `key_other`; `{count}` is filled in. */
fun tn(key: String, count: Int, vararg values: Pair<String, Any?>): String =
    fill(Words.find("${key}_${Words.form(count)}") ?: Words.find("${key}_other") ?: key, arrayOf(*values, "count" to count))

/** What came back from the core or a server: a key of the words, or words already. */
fun said(text: String): String = Words.find(text) ?: text
