package de.schatter.android.ui.chat

import android.content.Context
import android.net.Uri
import androidx.compose.foundation.text.input.TextFieldState
import androidx.compose.foundation.text.input.setTextAndPlaceCursorAtEnd
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableIntStateOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.setValue
import androidx.compose.ui.text.TextRange
import de.schatter.android.core.Core
import de.schatter.android.core.Limits
import de.schatter.android.core.Member
import de.schatter.android.core.Message
import de.schatter.android.core.Role
import de.schatter.android.core.Server
import de.schatter.android.core.WireJson
import de.schatter.android.core.isEncrypted
import de.schatter.android.core.text
import de.schatter.android.ui.Nav
import de.schatter.android.ui.t
import de.schatter.android.ui.tn
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.launch
import kotlinx.serialization.Serializable
import kotlinx.serialization.encodeToString
import kotlinx.serialization.json.JsonObject
import kotlinx.serialization.json.add
import kotlinx.serialization.json.buildJsonObject
import kotlinx.serialization.json.put
import kotlinx.serialization.json.putJsonArray
import java.text.Collator
import java.util.Locale

// What is being written, by channel, and what becomes of it when it is sent
// (client/src/components/Chat.svelte, client/src/lib/server.svelte.ts). Nothing here draws.

/** Someone chosen from the list while typing `@`: a member, or everyone there is or is online. */
@Serializable
data class Pick(val label: String, val id: String? = null, val group: String? = null) {
    companion object {
        val ALL = Pick("everyone", group = "all")
        val HERE = Pick("here", group = "here")
    }
}

/** Unsent text with the people picked in it: a name in a draft means nobody without its pick. */
@Serializable
data class Draft(val text: String, val picks: List<Pick> = emptyList(), val at: Long = 0)

/** What to send for a text as typed: tokens instead of names, and who is pinged. */
data class Resolved(val content: String, val at: List<String> = emptyList(), val all: Boolean = false, val here: Boolean = false)

/**
 * Every name picked that stands in [text], and where its `@` is. The longest name that stands
 * somewhere is the one meant, so `@Ann` does not eat the start of `@Anna`.
 */
internal inline fun eachMention(text: String, picks: List<Pick>, met: (at: Int, pick: Pick) -> Unit) {
    val longest = longestFirst(picks)
    var i = text.indexOf('@')
    while (i >= 0) {
        val pick = longest.firstOrNull { text.startsWith(it.label, i + 1) }
        if (pick != null) met(i, pick)
        i = text.indexOf('@', i + 1 + (pick?.label?.length ?: 0))
    }
}

internal fun longestFirst(picks: List<Pick>) = picks.filter { it.label.isNotEmpty() }.sortedByDescending { it.label.length }

fun resolveMentions(text: String, picks: List<Pick>): Resolved {
    val met = HashSet<Pick>()
    val out = StringBuilder()
    var from = 0
    eachMention(text, picks) { at, pick ->
        met += pick
        if (pick.id != null) {
            out.append(text, from, at).append("<@").append(pick.id).append('>')
            from = at + 1 + pick.label.length
        }
    }
    out.append(text, from, text.length)
    // In the order the web client names them.
    val there = longestFirst(picks).filter { it in met }
    return Resolved(out.toString(), there.mapNotNull { it.id }.distinct(), there.any { it.group == "all" }, there.any { it.group == "here" })
}

private val TOKEN = Regex("<@([0-9a-f]{64})>")

/** The reverse, for editing: names instead of tokens, and who they are. */
fun showMentions(content: String, nameOf: (String) -> String): Pair<String, List<Pick>> {
    val picks = LinkedHashMap<String, Pick>()
    val text = TOKEN.replace(content) { m ->
        val id = m.groupValues[1]
        "@" + picks.getOrPut(id) { Pick(nameOf(id), id) }.label
    }
    return text to picks.values.toList()
}

/** Most people one message names, as the web client cuts it. */
private const val MAX_AT = 20

/**
 * The `meta` of a message as compact JSON, in the order the web client writes it (`encodeMeta`), or
 * null if it would say nothing. [files] are as the protocol names them (`{h, n, s, m, …}`), and
 * go by themselves after [ttl] seconds unless that is 0.
 */
fun encodeMeta(
    re: String? = null,
    at: List<String> = emptyList(),
    all: Boolean = false,
    here: Boolean = false,
    files: List<JsonObject> = emptyList(),
    ttl: Int = 0,
): String? {
    val out = buildJsonObject {
        if (re != null) put("re", re)
        if (at.isNotEmpty()) putJsonArray("at") { at.distinct().take(MAX_AT).forEach { add(it) } }
        if (all) put("all", true)
        if (here) put("here", true)
        if (files.isNotEmpty()) putJsonArray("files") { files.forEach { add(it) } }
        if (files.isNotEmpty() && ttl > 0) put("ttl", ttl)
    }
    return if (out.isEmpty()) null else out.toString()
}

/** A mention being typed: from the `@` at [start] to the caret. */
data class Query(val start: Int, val end: Int, val text: String)

private val ASKED = Regex("""(?:^|[\s\p{Z}])@([^\s\p{Z}@]{0,32})$""")

fun mentionAt(text: String, caret: Int): Query? {
    // No further back than a mention can reach: the text may be long, and this runs at every key.
    val from = (caret - 40).coerceAtLeast(0)
    val m = ASKED.find(text.substring(from, caret)) ?: return null
    val asked = m.groupValues[1]
    return Query(caret - asked.length - 1, caret, asked)
}

/** Who can be meant by [asked], the likeliest first, with everyone last for whoever may call them. */
fun candidates(server: Server, channel: String, asked: String, locale: Locale): List<Pick> {
    if (!server.has("mention")) return emptyList()
    val q = asked.lowercase()
    val names = Collator.getInstance(locale)
    val people = server.members.values
        .filter { it.id != server.me?.id && q in it.name.lowercase() }
        .sortedWith(
            compareByDescending<Member> { it.name.lowercase().startsWith(q) }
                .thenByDescending { it.online }
                .thenComparator { a, b -> names.compare(a.name, b.name) },
        )
        .take(8).map { Pick(it.name, it.id) }
    val everyone = if (server.has("acl")) server.can("mention_everyone", channel) else server.has("mod") && server.atLeast(Role.MOD)
    return people + if (everyone) listOf(Pick.ALL, Pick.HERE).filter { it.label.startsWith(q) } else emptyList()
}

/** The longest command there is (`MAX_COMMAND_LEN` in proto/), and the most that are listed. */
private const val MAX_COMMAND = 48
private const val MAX_LISTED = 12

/**
 * The commands to list for a draft that starts with `/`: those that go on from what is typed, from
 * the newest message on, each once (client/src/lib/commands.ts). [offered] is oldest first.
 */
fun commandsFor(draft: String, offered: List<List<String>>): List<String> {
    if (!draft.startsWith("/") || draft.length > MAX_COMMAND) return emptyList()
    return offered.asReversed().asSequence().flatten()
        .filter { it != draft && it.startsWith(draft, ignoreCase = true) }.distinct().take(MAX_LISTED).toList()
}

/** How long a message may be here: what the server says, or what servers allowed before they said; within reason. */
val Limits.contentMax: Int get() = if (content > 0) content.coerceAtMost(64_000) else 4000

/** Characters as the server counts them. */
fun lengthOf(text: String): Int = text.codePointCount(0, text.length)

/**
 * The files that wait in a composer, as it needs to know them ([StagedFiles]). Without them it takes
 * no pictures from the keyboard or the clipboard.
 */
interface Waiting {
    /** Something is there that has not failed. */
    val any: Boolean
    /** One is still on its way: the message waits for it. */
    val underway: Boolean
    /** Those that have arrived, as `meta` names them, with `sp` on a spoiler. */
    fun done(): List<JsonObject>
    /** Pasted, or from the keyboard. The right to read them ends with the call: copy, or open, at once. */
    fun add(uris: List<Uri>)
    /** Sent: what waited is let go of. */
    fun clear()
}

/** What is being written in one channel. [de.schatter.android.AppState.compose] has it. */
class Composing internal constructor(private val all: Composers, val server: String, val channel: String, draft: Draft?) {
    val field = TextFieldState(draft?.text ?: "")
    /** The people picked in the text. */
    var picks: List<Pick> by mutableStateOf(draft?.picks ?: emptyList())
        internal set

    /** The message that is answered. */
    var replying: Message? by mutableStateOf(null)
        private set
    /** Whether the reply also pings the person it answers. */
    var ping: Boolean by mutableStateOf(true)
    /** The message of one's own that is corrected. */
    var editing: Message? by mutableStateOf(null)
        private set
    private var beforeEdit = Draft("")

    var files: Waiting? by mutableStateOf(null)
    /** How long the files of the next message are kept, in seconds; 0 for good. */
    var keepFiles: Int by mutableIntStateOf(0)

    /** The field is to take the keyboard, as soon as it is on the screen. */
    internal var wanted: Boolean by mutableStateOf(false)

    fun replyTo(message: Message) {
        cancelEdit()
        replying = message
        ping = true
        wanted = true
    }

    fun edit(message: Message) = edit(message, message.content)

    internal fun edit(message: Message, content: String) {
        if (editing == null) beforeEdit = Draft(field.text.toString(), picks)
        replying = null
        editing = message
        val (text, named) = showMentions(content) { id -> all.core.server(server)?.nameOf(id) ?: id.take(8) }
        set(text, named)
        wanted = true
    }

    /** Puts [text] where the caret is, in place of what is selected. */
    fun insert(text: String, focus: Boolean = true) {
        field.edit {
            val (from, to) = selection.min to selection.max
            replace(from, to, text)
            selection = TextRange(from + text.length)
        }
        if (focus) wanted = true
        keep()
    }

    /** Out of the reply, or of the edit, with what was being written before it. */
    fun cancel() {
        cancelEdit()
        replying = null
    }

    private fun cancelEdit() {
        if (editing == null) return
        editing = null
        set(beforeEdit.text, beforeEdit.picks)
    }

    private fun set(text: String, named: List<Pick>) {
        picks = named
        field.setTextAndPlaceCursorAtEnd(text)
    }

    internal fun choose(query: Query, pick: Pick) {
        val put = "@${pick.label} "
        field.edit {
            if (query.end > length) return@edit
            replace(query.start, query.end, put)
            selection = TextRange(query.start + put.length)
        }
        if (pick !in picks) picks = (picks + pick).takeLast(MAX_PICKS)
    }

    internal fun write(command: String) = field.setTextAndPlaceCursorAtEnd(command)

    internal fun mark(kind: Format) = field.edit {
        val c = format(toString(), selection.start, selection.end, kind)
        replace(c.from, c.to, c.insert)
        selection = TextRange(c.start, c.end)
    }

    /** The text as it would be sent. */
    fun resolved(): Resolved = resolveMentions(field.text.toString().trim(), picks)

    /** Sends what is written, or saves the edit. False if there is nothing that can go. */
    fun send(): Boolean {
        val core = all.core
        val on = core.server(server)?.takeIf { it.ready } ?: return false
        val (content, named, everyone, here) = resolved()
        val limits = on.info?.limits ?: Limits()
        if (lengthOf(content) > limits.contentMax) return fail(t("chat.message.tooLong"))

        editing?.let { m ->
            if (content.isEmpty()) return false
            if (content != m.content) {
                all.edits.put("$server\n${m.id}", content)
                core.chat.edit(server, channel, m.id, content, m.meta)
            }
            cancelEdit()
            keep()
            return true
        }

        if (files?.underway == true) return false
        val attached = files?.done().orEmpty()
        if (content.isEmpty() && attached.isEmpty()) return false
        val answered = replying
        val at = if (answered != null && ping && answered.author != on.me?.id) named + answered.author else named
        val meta = if (on.has("mention")) encodeMeta(answered?.id, at, everyone, here, attached, if (on.has("files_ttl")) keepFiles else 0) else encodeMeta(answered?.id)
        if (limits.filesPerMsg in 1..<attached.size) return fail(tn("core.msg.filesPerMsg", limits.filesPerMsg))
        if (limits.meta > 0 && meta != null && meta.toByteArray().size > limits.meta) return fail(t("core.msg.metaTooBig"))
        // Writing something means being back in the present.
        if (on.logs[channel]?.moreAfter == true) core.chat.newest(server, channel)
        core.chat.say(server, channel, content, meta)
        files?.clear()
        // Asked for with each message: forgotten, it would take the next one's files away as well.
        keepFiles = 0
        replying = null
        set("", emptyList())
        keep()
        return true
    }

    private fun fail(why: String): Boolean {
        all.nav.remark = why
        return false
    }

    /** Another channel is on the screen: what this one was doing besides writing is over. */
    internal fun left() {
        cancel()
        wanted = false
        keep()
    }

    /** Keeps the draft on the phone. An edit under way is none: what was there before it is. */
    fun keep() = all.keep(this, if (editing != null) beforeEdit else Draft(field.text.toString(), picks))

    private companion object {
        const val MAX_PICKS = 50
    }
}

/** A map that forgets what was put in it first. */
private class Few<V>(private val most: Int) : LinkedHashMap<String, V>() {
    override fun removeEldestEntry(eldest: MutableMap.MutableEntry<String, V>?) = size > most
}

/** What is being written, everywhere; the drafts of it are kept on the phone. Used from the main thread. */
class Composers(context: Context, scope: CoroutineScope, internal val core: Core, internal val nav: Nav) {
    private val prefs = context.getSharedPreferences("composer", Context.MODE_PRIVATE)
    private val open = HashMap<String, Composing>()
    private var shown: Composing? = null

    /** Edits on their way: the text by server and message. */
    internal val edits: MutableMap<String, String> = Few(20)

    /** How high the keyboard was, in pixels: what takes its place is as high. */
    internal var keyboard = 0

    init {
        scope.launch {
            core.frames.collect { f ->
                if (f.t != "error") return@collect
                val ref = f.frame.text("ref") ?: return@collect
                val why = (f.frame.text("message") ?: f.frame.text("code") ?: "").take(300)
                edits.remove("${f.server}\n$ref")?.let { refusedEdit(f.server, ref, it, why) }
            }
        }
    }

    /** The server did not take an edit: the text goes back to where it was typed. */
    private fun refusedEdit(server: String, id: String, content: String, why: String) {
        val (channel, message) = core.server(server)?.logs.orEmpty().firstNotNullOfOrNull { (channel, log) ->
            log.messages.firstOrNull { it.id == id }?.let { channel to it }
        } ?: return
        // It was taken, and what was refused is something else about this message.
        if (message.content == content) return
        nav.remark = why
        of(server, channel).edit(message, content)
    }

    fun of(server: String, channel: String): Composing =
        open.getOrPut("$server\n$channel") { Composing(this, server, channel, draft("$server\n$channel")) }

    /** A channel is on the screen. */
    internal fun enter(composing: Composing) {
        if (shown !== composing) shown?.left()
        shown = composing
    }

    // ----------------------------------------------------------------- drafts

    private fun draft(key: String): Draft? = try {
        prefs.getString(DRAFT + key, null)?.let { WireJson.decodeFromString<Draft>(it) }
    } catch (_: Exception) {
        null
    }

    internal fun keep(composing: Composing, draft: Draft) {
        // Here it would lie open: what is written for an encrypted channel waits in memory alone.
        if (isEncrypted(composing.channel)) return
        val key = DRAFT + composing.server + "\n" + composing.channel
        if (draft.text.isBlank()) {
            if (prefs.contains(key)) prefs.edit().remove(key).apply()
            return
        }
        val before = draft(key.removePrefix(DRAFT))
        if (before?.text == draft.text && before.picks == draft.picks) return
        val change = prefs.edit()
        if (before == null) {
            val kept = prefs.all.keys.filter { it.startsWith(DRAFT) }
            if (kept.size >= MAX_DRAFTS) kept.minBy { draft(it.removePrefix(DRAFT))?.at ?: 0 }.let(change::remove)
        }
        change.putString(key, WireJson.encodeToString(draft.copy(at = System.currentTimeMillis()))).apply()
    }

    /** The server is left: what was being written there goes too. */
    fun forget(server: String) {
        if (shown?.server == server) shown = null
        open.keys.removeAll { it.startsWith("$server\n") }
        val change = prefs.edit()
        for (key in prefs.all.keys) if (key.startsWith("$DRAFT$server\n")) change.remove(key)
        change.apply()
    }

    // ------------------------------------------------------------------ emoji

    /** The emoji used last, the newest first. */
    var recent: List<String> by mutableStateOf(prefs.getString("emoji", null)?.split('\n').orEmpty().filter { it.isNotEmpty() })
        private set

    fun used(emoji: String) {
        recent = (listOf(emoji) + recent.filter { it != emoji }).take(TOP)
        prefs.edit().putString("emoji", recent.joinToString("\n")).apply()
    }

    private companion object {
        const val DRAFT = "draft\n"
        const val MAX_DRAFTS = 200
    }
}
