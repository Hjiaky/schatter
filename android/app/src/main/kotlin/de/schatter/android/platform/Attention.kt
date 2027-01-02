package de.schatter.android.platform

import android.icu.text.IDNA
import de.schatter.android.core.ChannelKind
import de.schatter.android.core.Message
import de.schatter.android.core.Node
import de.schatter.android.core.Seal
import de.schatter.android.core.Server
import de.schatter.android.core.WireJson
import de.schatter.android.core.flag
import de.schatter.android.core.isEncrypted
import de.schatter.android.core.text
import de.schatter.android.ui.shutText
import de.schatter.android.ui.t
import de.schatter.android.ui.tn
import kotlinx.serialization.json.JsonArray
import kotlinx.serialization.json.JsonObject
import kotlinx.serialization.json.JsonPrimitive
import java.security.MessageDigest

// What wants attention, decided as the web client does (client/src/lib/server.svelte.ts,
// `onMessage` and `notifyLevel`; app.svelte.ts, `notify`), and what is said of it. Nothing here
// touches the phone.

private val LEVELS = setOf("all", "mentions", "none")

/** When to notify for a channel: its own setting, else the server's. */
fun Server.notifyLevel(channel: String): String =
    prefs[channel]?.takeIf(LEVELS::contains)
        // Someone writing to us directly is always worth telling, unless muted.
        ?: if (dm(channel) != null) "all" else prefs["server"]?.takeIf(LEVELS::contains) ?: "mentions"

/** Whether something can be written, and so read, in a channel that is here. */
fun Server.hasChat(channel: String): Boolean =
    dm(channel) != null || channel(channel)?.let { it.kind != ChannelKind.VOICE || has("voice_text") } == true &&
        // An encrypted one is also listed to admins who are not in it.
        (!isEncrypted(channel) || can("view", channel))

/** What came with a message, as its author signed it; empty if it is not what it should be. */
private fun meta(m: Message): JsonObject = try {
    m.meta?.let { WireJson.parseToJsonElement(it) as? JsonObject }
} catch (_: Exception) {
    null
} ?: JsonObject(emptyMap())

/** Whether a message names [user]: from what its author signed, not from what the server says. */
fun Message.names(user: String): Boolean {
    val meta = meta(this)
    return meta.flag("all") || meta.flag("here") || (meta["at"] as? JsonArray).orEmpty().any { (it as? JsonPrimitive)?.takeIf(JsonPrimitive::isString)?.content == user }
}

/** What a message is to whoever holds the phone: [ping] it is meant for them, [list] it goes behind the bell, [tell] it may notify. */
data class News(val ping: Boolean, val list: Boolean, val tell: Boolean)

/**
 * What to make of a message that came; null: nothing. [seen]: it came where they are looking.
 * Only what its author signed counts: it is shown under their name before anyone has opened the
 * channel, where a mark would say that it is forged.
 */
fun Server.newsOf(m: Message, seen: Boolean): News? {
    val me = me?.id ?: return null
    if (seen || m.author == me || m.author in blocked || !m.verified || !hasChat(m.channel)) return null
    val ping = dm(m.channel) != null || m.names(me)
    val level = notifyLevel(m.channel)
    return News(ping, list = ping && level != "none", tell = level == "all" || (level == "mentions" && ping))
}

/** The id the conversation of two people has, as server and clients derive it. */
fun dmChannelId(server: String, a: String, b: String): String =
    MessageDigest.getInstance("SHA-256").digest("schatter-dm-v1\n$server\n${minOf(a, b)}\n${maxOf(a, b)}".toByteArray())
        .take(12).joinToString("") { "%02x".format(it) }

// ------------------------------------------------------------------- words

private val SPACES = Regex("""[\s\u0085\u00a0\u1680\u2000-\u200a\u2028\u2029\u202f\u205f\u3000\ufeff]+""")
/** Signs one does not see, and those that turn the text around: outside the app nothing keeps them to their own line. */
private val UNSEEN = Regex("""[\p{Cc}\u202a-\u202e\u2066-\u2069]""")

/** At most [max] characters of one line, without what hides or turns text, cut between characters. */
fun clean(text: String, max: Int): String {
    // Never longer to go through than a few of what is shown, whatever a server sent.
    val line = text.take(max * 8).dropLastWhile(Char::isHighSurrogate).replace(SPACES, " ").replace(UNSEEN, "").trim()
    return if (line.codePointCount(0, line.length) <= max) line else line.substring(0, line.offsetByCodePoints(0, max - 1)) + "…"
}

/** A link as it is shown: a host that is not plain ASCII as the browser goes to it, so that a look-alike shows. */
fun linkLabel(url: String): String {
    val start = url.indexOf("://").takeIf { it >= 0 }?.plus(3) ?: return url
    val end = url.indexOfAny(charArrayOf('/', '?', '#', '\\'), start).takeIf { it >= 0 } ?: url.length
    val host = url.substring(start, end)
    if (host.all { it in '!'..'~' }) return url
    val ascii = StringBuilder()
    val info = IDNA.Info()
    // The rules browsers go by; java.net.IDN knows older ones, and gives up on letters added since.
    IDNA.getUTS46Instance(IDNA.NONTRANSITIONAL_TO_ASCII).nameToASCII(host, ascii, info)
    return if (info.hasErrors()) url else url.substring(0, start) + ascii + url.substring(end)
}

/** The text of a message without its marks, on one line; what is hidden in it stays hidden. */
fun plainText(blocks: List<Node>, nameOf: (String) -> String): String {
    fun flat(n: Node): String = when (n.t) {
        "spoiler" -> "▒▒▒"
        "mention" -> "@" + nameOf(n.id)
        "link" -> linkLabel(n.text)
        else -> n.text + n.c.joinToString("", transform = ::flat)
    }
    return blocks.joinToString(" ", transform = ::flat)
}

/** What a message says, or the files it carries. */
fun Server.wordsOf(m: Message, max: Int): String {
    if (m.seal == Seal.SHUT) return shutText(m.shut)
    if (m.content.isNotEmpty()) return clean(plainText(m.blocks, ::nameOf), max)
    val files = (meta(m)["files"] as? JsonArray).orEmpty().mapNotNull { (it as? JsonObject)?.text("n") }
    return when (files.size) {
        0 -> ""
        1 -> clean("📎 ${files[0]}", max)
        else -> "📎 " + tn("files.count", files.size)
    }
}
