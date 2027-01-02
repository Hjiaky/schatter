package de.schatter.android.platform

import android.content.Context
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.setValue
import de.schatter.android.core.WireJson
import de.schatter.android.core.isEncrypted
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Job
import kotlinx.coroutines.delay
import kotlinx.coroutines.launch
import kotlinx.serialization.SerialName
import kotlinx.serialization.Serializable
import kotlinx.serialization.encodeToString
import kotlinx.serialization.json.JsonArray
import kotlinx.serialization.json.JsonElement
import kotlinx.serialization.json.decodeFromJsonElement

// The list of notifications behind the bell, as the web client keeps it (client/src/lib/inbox.ts):
// what was said to this person or done to what they wrote, on every server, made of frames every
// client gets anyway.

@Serializable
enum class InboxKind {
    /** A message that names them. */
    @SerialName("mention") MENTION,
    @SerialName("dm") DM,
    @SerialName("poke") POKE,
    /** To a message of theirs. */
    @SerialName("reaction") REACTION,
}

@Serializable
data class InboxEntry(
    val kind: InboxKind,
    /** The server's address. */
    val base: String,
    /** Empty for a poke. */
    val channel: String,
    /** The message it is about; the poke's own id for a poke. */
    val msg: String,
    /** Who did it. */
    val from: String,
    /** A reaction's emoji; empty otherwise. */
    val emoji: String = "",
    /** A few words: what the message says, the poke's line, or the message reacted to. */
    val text: String = "",
    /** When it reached this phone, in milliseconds. */
    val at: Long,
    val read: Boolean = false,
) {
    /** What makes two entries the same one: one per message; for a reaction, one per person, message and emoji. */
    val key: String
        get() = when (kind) {
            InboxKind.REACTION -> reactionKey(base, msg, from, emoji)
            InboxKind.POKE -> "p $base $msg"
            else -> "m $base $msg"
        }

    /** The entry, if it has the shape of one, with its words cut to size: a server, or an older version of the app, wrote it. */
    fun checked(now: Long): InboxEntry? {
        val sound = BASE.matches(base) && USER.matches(from) && ID.matches(msg) &&
            (if (kind == InboxKind.POKE) channel.isEmpty() else ID.matches(channel)) &&
            (if (kind == InboxKind.REACTION) emoji.length in 1..64 else emoji.isEmpty()) &&
            at in 0..now + 60_000
        return if (sound) copy(text = clean(text, SNIPPET_MAX)) else null
    }

    companion object {
        private val ID = Regex("""[\w-]{1,128}""")
        private val USER = Regex("[0-9a-f]{64}")
        private val BASE = Regex("""https?://\S{1,250}""")
        fun reactionKey(base: String, msg: String, from: String, emoji: String) = "r $base $msg $from $emoji"
    }
}

/** Entries kept; an older one gives way to a newer. */
const val INBOX_MAX = 100
/** Characters of an entry's words. */
const val SNIPPET_MAX = 140
/** Messages of one's own remembered per server, so that a reaction to one is known while its channel is not loaded. */
const val MINE_MAX = 500

/**
 * The list with [entry] on top. The same entry again takes the place of the earlier one. What is
 * beyond [max] goes from the server that has the most entries, its oldest first, so that no
 * server can push every other one's off the list. An entry without the shape of one is not added.
 */
fun List<InboxEntry>.with(entry: InboxEntry, now: Long, max: Int = INBOX_MAX): List<InboxEntry> {
    val e = entry.checked(now) ?: return this
    val next = (listOf(e) + filter { it.key != e.key }).toMutableList()
    while (next.size > max) {
        val counts = next.groupingBy(InboxEntry::base).eachCount()
        val most = counts.values.max()
        next.removeAt(next.indexOfLast { counts[it.base] == most })
    }
    return next
}

/** The list with the entries [pick] picks read; the same list if nothing changed. */
fun List<InboxEntry>.readWhere(pick: (InboxEntry) -> Boolean): List<InboxEntry> =
    if (any { !it.read && pick(it) }) map { if (!it.read && pick(it)) it.copy(read = true) else it } else this

/** The list without the entries [drop] picks; the same list if there were none. */
fun List<InboxEntry>.without(drop: (InboxEntry) -> Boolean): List<InboxEntry> = if (any(drop)) filterNot(drop) else this

/** What was kept, as a list: what has the wrong shape is left out, as is anything from the future or beyond [max]. */
fun parseInbox(kept: JsonElement?, now: Long, max: Int = INBOX_MAX): List<InboxEntry> =
    (kept as? JsonArray).orEmpty().asSequence().take(max * 2).mapNotNull {
        try {
            WireJson.decodeFromJsonElement<InboxEntry>(it).checked(now)
        } catch (_: IllegalArgumentException) {
            null
        }
    }.distinctBy(InboxEntry::key).take(max).sortedByDescending(InboxEntry::at).toList()

/** A message of one's own, as far as a reaction to it needs it. */
@Serializable
data class Mine(val id: String, val channel: String, val text: String)

/** The bell's list, kept on the phone. [entries] and [unread] can be read where something is drawn. */
class Inbox(context: Context, private val scope: CoroutineScope) {
    private val prefs = context.getSharedPreferences("inbox", Context.MODE_PRIVATE)

    /** Newest first. */
    var entries: List<InboxEntry> by mutableStateOf(parseInbox(read("entries"), System.currentTimeMillis()))
        private set
    val unread: Int get() = entries.count { !it.read }

    /** Whom the entries of a server were meant for: someone else who goes there starts with none. */
    private val who: MutableMap<String, String> = read("who")?.let { WireJson.decodeFromJsonElement(it) } ?: mutableMapOf()
    private val mine = HashMap<String, LinkedHashMap<String, Mine>>()
    private val unsaved = HashSet<String>()
    private var saving: Job? = null

    private fun read(key: String): JsonElement? = try {
        prefs.getString(key, null)?.let(WireJson::parseToJsonElement)
    } catch (_: Exception) {
        null
    }

    private fun set(next: List<InboxEntry>) {
        if (next === entries) return
        entries = next
        saveSoon("entries")
    }

    /** Written once for a burst of changes. */
    private fun saveSoon(what: String) {
        unsaved += what
        if (saving?.isActive != true) saving = scope.launch { delay(500); save() }
    }

    internal fun save() {
        val edit = prefs.edit()
        for (what in unsaved) when (what) {
            // What was written in an encrypted channel is on this phone only sealed: here it would lie open.
            "entries" -> edit.putString(what, WireJson.encodeToString(entries.map { if (isEncrypted(it.channel)) it.copy(text = "") else it }))
            "who" -> edit.putString(what, WireJson.encodeToString(who.toMap()))
            else -> edit.putString(what, WireJson.encodeToString(mine[what]?.values?.map { if (isEncrypted(it.channel)) it.copy(text = "") else it }.orEmpty()))
        }
        unsaved.clear()
        edit.apply()
    }

    /** Who one is on a server, now that it said so. */
    fun meantFor(base: String, user: String) {
        val before = who.put(base, user)
        if (before == user) return
        saveSoon("who")
        if (before != null) forget(base, whole = false)
    }

    fun add(entry: InboxEntry) = set(entries.with(entry, System.currentTimeMillis()))

    /** A reaction was taken back: read or not, it no longer is. */
    fun takeBack(base: String, msg: String, from: String, emoji: String) =
        InboxEntry.reactionKey(base, msg, from, emoji).let { key -> set(entries.without { it.key == key }) }

    /** What was said to us in a channel is read once the channel is; reactions are looked at one by one. */
    fun channelRead(base: String, channel: String) =
        set(entries.readWhere { it.base == base && it.channel == channel && (it.kind == InboxKind.MENTION || it.kind == InboxKind.DM) })

    fun markRead(key: String) = set(entries.readWhere { it.key == key })
    fun markAllRead() = set(entries.readWhere { true })
    fun clear() = set(entries.without { true })

    /** The message is gone, and with it what there was to say about it. */
    fun gone(base: String, msg: String) {
        set(entries.without { it.base == base && it.msg == msg && it.kind != InboxKind.POKE })
        if (mineOf(base).remove(msg) != null) saveSoon("mine.$base")
    }

    fun forget(base: String, whole: Boolean = true) {
        set(entries.without { it.base == base })
        mine.remove("mine.$base")
        unsaved -= "mine.$base"
        prefs.edit().remove("mine.$base").apply()
        if (whole && who.remove(base) != null) saveSoon("who")
    }

    /** Forgets every server that is not one of [there]. */
    fun keepOnly(there: Set<String>) = (who.keys + entries.map(InboxEntry::base)).filter { it !in there }.forEach { forget(it) }

    // ------------------------------------------------------------ one's own

    private fun mineOf(base: String) = mine.getOrPut("mine.$base") {
        val kept = try {
            read("mine.$base")?.let { WireJson.decodeFromJsonElement<List<Mine>>(it) }
        } catch (_: IllegalArgumentException) {
            null
        }
        LinkedHashMap<String, Mine>().apply { kept?.takeLast(MINE_MAX)?.forEach { put(it.id, it) } }
    }

    fun mine(base: String, msg: String): Mine? = mineOf(base)[msg]

    /** A message of ours, from any of our devices, sent now or read with a page: only as we signed it. */
    fun noteMine(base: String, of: Mine) {
        val all = mineOf(base)
        if (of.id in all) return
        all[of.id] = of
        if (all.size > MINE_MAX) all.remove(all.keys.first())
        saveSoon("mine.$base")
    }
}
