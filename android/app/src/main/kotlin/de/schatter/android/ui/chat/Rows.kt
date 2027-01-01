package de.schatter.android.ui.chat

import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableIntStateOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.saveable.listSaver
import androidx.compose.runtime.setValue
import de.schatter.android.core.Line
import de.schatter.android.core.Log
import de.schatter.android.core.Message
import de.schatter.android.core.Shut
import de.schatter.android.core.Unsent
import de.schatter.android.core.WireJson
import kotlinx.serialization.json.JsonObject
import java.time.Instant
import java.time.LocalDate
import java.time.ZoneId

// What the message list works out before it draws: its rows, where it has to stand after they
// changed, and how far one has read. Without Compose's list in it, so that it can be tried alone.

/** One message in the list, and what stands above it. */
class Row(
    val key: String,
    val message: Message,
    /** The first of its author's in a run: with their picture and name. */
    val first: Boolean,
    /** The day that begins with it. */
    val day: LocalDate?,
    /** What is unread begins with it. */
    val line: Boolean,
    /** Set while the server has not confirmed it. */
    val unsent: Unsent? = null,
    /** What happened in an encrypted channel before it. */
    val lines: List<Line> = emptyList(),
    /** Not empty: the messages this row stands for, [message] the last of them, which this phone has no key for. */
    val closed: List<String> = emptyList(),
) {
    /** What happened after it, where it is the last there is. */
    var after: List<Line> = emptyList()
        internal set

    fun holds(id: String) = message.id == id || id in closed
}

/** Messages of one author further apart than this stand apart, as in Chat.svelte. */
private const val GROUP_MS = 5 * 60_000L

/** Whether a message answers another one. Its `meta` is read only where it may say so. */
private fun answers(m: Message): Boolean {
    val meta = m.meta ?: return false
    if ("\"re\"" !in meta) return false
    return runCatching { "re" in (WireJson.parseToJsonElement(meta) as JsonObject) }.getOrDefault(false)
}

/**
 * The rows of a channel, newest first. [line]: the place up to which it was read; what is unread
 * begins with the first message after it that is not one's own ([me]), if that is known to be the first.
 */
fun rowsOf(log: Log, unsent: List<Unsent>, line: Long?, me: String, zone: ZoneId = ZoneId.systemDefault()): List<Row> {
    val rows = ArrayList<Row>(log.messages.size + unsent.size)
    var before: Message? = null
    // The day of the message before, from its first moment to the next day's.
    var from = 0L
    var until = 0L
    var drawn = line == null
    // What happened before the oldest message there is stands further up, once that is loaded.
    val happened = log.lines.filter { !log.moreBefore || log.messages.isEmpty() || it.after >= log.messages.first().seq }.sortedBy(Line::after)
    var told = 0
    var closed = ArrayList<String>()

    fun add(m: Message, waits: Unsent?) {
        val b = before
        val since = told
        while (told < happened.size && happened[told].after < m.seq) told++
        val lines = happened.subList(since, told)
        var day: LocalDate? = null
        // A clock that is behind the server's does not put what is said now on the day before.
        if (b == null || m.at >= until || (m.at < from && waits == null)) {
            val date = Instant.ofEpochMilli(m.at).atZone(zone).toLocalDate()
            from = date.atStartOfDay(zone).toInstant().toEpochMilli()
            until = date.plusDays(1).atStartOfDay(zone).toInstant().toEpochMilli()
            day = date
        }
        val here = !drawn && waits == null && m.seq > line!! && m.author != me && (b != null || !log.moreBefore)
        // Everything held is unread, and there is more above: it begins further up.
        if (b == null && log.moreBefore && line != null && m.seq > line) drawn = true
        if (here) drawn = true
        // Under one that failed stands what to do about it: what follows begins anew.
        val after = waits != null && rows.lastOrNull()?.unsent?.failed != null
        // Those this phone has no key for are one row, however many; what happened between them stands above it.
        val run = rows.lastOrNull()?.takeIf { it.closed.isNotEmpty() }
        if (m.shut != Shut.NO_KEY) closed = ArrayList()
        else {
            closed += m.id
            if (run != null) {
                rows[rows.lastIndex] = Row("m:" + m.id, m, true, day ?: run.day, run.line || here, null, if (lines.isEmpty()) run.lines else run.lines + lines, closed)
                before = m
                return
            }
        }
        val first = b == null || after || lines.isNotEmpty() || rows.last().after.isNotEmpty() || run != null || day != null || here || b.author != m.author || m.at - b.at > GROUP_MS || answers(m)
        // Two kinds of keys: whatever ids a server makes up, no two rows have one.
        rows += Row((if (waits == null) "m:" else "u:") + m.id, m, first, day, here, waits, lines, if (m.shut == Shut.NO_KEY) closed else emptyList())
        before = m
    }
    for (m in log.messages) add(m, null)
    // After the last message, and before what is still on its way.
    if (rows.isNotEmpty() && !log.moreAfter) {
        rows.last().after = happened.drop(told)
        told = happened.size
    }
    // At an older place the newest is not in view, and what was just said comes after it.
    if (!log.moreAfter) for (u in unsent) add(u.message(me), u)
    rows.reverse()
    return rows
}

/** A row on the screen: how far its lower edge is above that of the list. */
class Seen(val key: String, val index: Int, val offset: Int)

/** Where the list is to stand: a row, and how far below the list's lower edge its own is. */
data class Stand(val index: Int, val offset: Int)

/** Further than this the list does not look for the row it stood on once its rows changed. */
private const val FINDS = 90

/**
 * Where a list has to be put after its rows changed from [old] to [new], so that what is on the
 * screen ([seen], lowest first) stays where it is. Null where it stays by itself: the list finds the
 * lowest row again by its key if that did not go far.
 */
fun hold(old: List<Row>, new: List<Row>, seen: List<Seen>): Stand? {
    if (new.isEmpty() || seen.isEmpty()) return null
    val lowest = seen.first()
    if (new.getOrNull(lowest.index)?.key == lowest.key) return null
    val places = HashMap<String, Int>(new.size * 2)
    new.forEachIndexed { at, row -> places[row.key] = at }
    for (s in seen) {
        val at = places[s.key] ?: continue
        if (s === lowest && at - s.index in -FINDS..FINDS) return null
        return Stand(at, -s.offset)
    }
    // None of them is left: the message that took their place, by its number.
    val seq = old.getOrNull(lowest.index)?.message?.seq ?: return null
    val at = new.indexOfFirst { it.message.seq <= seq }
    return Stand(if (at < 0) new.lastIndex else at, -lowest.offset)
}

/**
 * How far one has read while a channel is on the screen, and where the line stands that says from
 * where on it was unread. The line is put when one comes: to the channel, back to the app, or back
 * to the server. After that it stays where it is, however much of what follows is read.
 */
class Reading(line: Long? = null, seen: Long = Long.MIN_VALUE) {
    var line: Long? by mutableStateOf(line)
        private set
    /** The last message that was in view at the newest: what is after it is new. */
    var seen: Long by mutableStateOf(seen)
        private set
    /** Messages that came while older ones were on the screen and this one is not held. */
    var came: Int by mutableIntStateOf(0)

    private var away = true
    private var read: Long? = null
    private var told = Long.MIN_VALUE
    /** Marked as unread by hand: only a message after this one is read by looking. */
    private var kept = Long.MIN_VALUE

    /**
     * Takes in how things are. [read] and [last]: how far the channel is read and goes, as the core
     * knows it; [here]: the app is in front, and connected; [newest]: the newest message is in view.
     * Returns how far to mark it as read, or null.
     */
    fun look(read: Long, last: Long, here: Boolean, newest: Boolean): Long? {
        val back = this.read?.let { read < it } == true
        this.read = read
        if (back) {
            line = read
            kept = last
            told = read
        }
        if (!here) {
            away = true
            return null
        }
        if (last > read && (away || (line == null && !newest))) line = read
        if (away && seen == Long.MIN_VALUE) seen = read
        away = false
        if (!newest) return null
        came = 0
        seen = maxOf(seen, last)
        if (last <= read || last <= told || last <= kept) return null
        told = last
        return last
    }

    companion object {
        /** Over a turn of the phone the line stays. */
        val Saver = listSaver<Reading, Long>({ listOf(it.line ?: -1, it.seen) }, { Reading(it[0].takeIf { l -> l >= 0 }, it[1]) })
    }
}
