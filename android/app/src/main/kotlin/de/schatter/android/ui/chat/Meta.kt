package de.schatter.android.ui.chat

import de.schatter.android.core.Message
import de.schatter.android.core.WireJson
import de.schatter.android.core.flag
import de.schatter.android.core.text
import kotlinx.serialization.json.JsonArray
import kotlinx.serialization.json.JsonElement
import kotlinx.serialization.json.JsonObject
import kotlinx.serialization.json.JsonPrimitive
import kotlinx.serialization.json.intOrNull
import kotlinx.serialization.json.longOrNull

/**
 * What a row reads out of a message's `meta`. Its author signed it, which makes it theirs and
 * nothing more: whatever does not have the form it should is not there (`decodeMeta`,
 * `parseMetaFiles` and `readInvitation` of the web client).
 */
class Meta(
    /** The message this one answers. */
    val re: String? = null,
    private val at: Set<String> = emptySet(),
    private val all: Boolean = false,
    /** The names of its files. */
    val files: List<String> = emptyList(),
    /** It invites to a game in the channel it stands in. */
    val game: Boolean = false,
) {
    fun mentions(user: String?): Boolean = all || user in at

    companion object {
        private val NONE = Meta()
        private val ID = Regex("[0-9A-Za-z]{1,64}")
        private val HASH = Regex("[0-9a-f]{64}")
        private val TABLE = Regex("[A-Za-z0-9]{16,40}")

        fun of(message: Message): Meta = of(message.meta, message.channel)

        fun of(meta: String?, channel: String): Meta {
            if (meta.isNullOrEmpty()) return NONE
            val m = try {
                WireJson.parseToJsonElement(meta) as? JsonObject
            } catch (_: Exception) {
                null
            } ?: return NONE
            return Meta(
                re = m.string("re")?.takeIf(ID::matches),
                at = (m["at"] as? JsonArray).orEmpty().mapNotNullTo(HashSet()) { (it as? JsonPrimitive)?.takeIf(JsonPrimitive::isString)?.content },
                all = m.flag("all"),
                files = files(m["files"]),
                game = invites(m["game"] as? JsonObject, channel),
            )
        }

        private fun JsonObject.string(key: String): String? = if ((this[key] as? JsonPrimitive)?.isString == true) text(key) else null
        private fun JsonObject.whole(key: String): Long? = (this[key] as? JsonPrimitive)?.takeIf { !it.isString }?.longOrNull

        private fun files(list: JsonElement?): List<String> {
            val seen = HashSet<String>()
            return (list as? JsonArray).orEmpty().asSequence().filterIsInstance<JsonObject>()
                .filter { f -> f.string("h")?.takeIf(HASH::matches) != null && (f.whole("s") ?: 0) >= 1 }
                .filter { f -> f.string("n")?.let(::isFileName) == true && seen.add(f.string("h")!!) }
                .take(10).map { it.string("n")!! }.toList()
        }

        private fun isFileName(n: String) =
            n.isNotEmpty() && n.toByteArray().size <= 255 && n != "." && n != ".." && n.none { it == '/' || it == '\\' || it.isISOControl() || it.isSurrogateAlone(n) }

        /** Half a character is what no honest text has; it makes the bytes of a name another name. */
        private fun Char.isSurrogateAlone(within: String) = isSurrogate() && !within.toByteArray().decodeToString().contentEquals(within)

        private fun invites(g: JsonObject?, channel: String): Boolean {
            if (g == null || (g["v"] as? JsonPrimitive)?.takeIf { !it.isString }?.intOrNull != 1) return false
            val name = g.string("name") ?: return false
            return name.isNotEmpty() && name.codePointCount(0, name.length) <= 32 && name.none(Char::isISOControl) &&
                g.string("wasm")?.matches(HASH) == true && g.string("table")?.matches(TABLE) == true &&
                g.whole("seats") in 1L..16L && g.string("channel") == channel
        }
    }
}
