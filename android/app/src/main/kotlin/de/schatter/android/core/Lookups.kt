package de.schatter.android.core

import androidx.compose.runtime.mutableStateMapOf
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.Job
import kotlinx.coroutines.delay
import kotlinx.coroutines.flow.distinctUntilChanged
import kotlinx.coroutines.flow.map
import kotlinx.coroutines.launch
import kotlinx.coroutines.withContext
import kotlinx.serialization.json.JsonArray
import kotlinx.serialization.json.JsonObject
import kotlinx.serialization.json.JsonPrimitive
import kotlinx.serialization.json.add
import kotlinx.serialization.json.contentOrNull
import kotlinx.serialization.json.decodeFromJsonElement
import kotlinx.serialization.json.put
import kotlinx.serialization.json.putJsonArray

/** What is known of the message another one answers. */
sealed interface Original {
    data class Said(val author: String, val blocks: List<Node>, val meta: String?, val shut: Boolean = false, val why: Shut? = null) : Original
    /** The server sent something its author did not sign. */
    data object Unsigned : Original
    data object Gone : Original
}

/**
 * What a message on the screen needs and does not bring: the original of a reply that is not
 * loaded, who gave its reactions, the name of an author who has left (`preview`,
 * `watchReactions` and `wantName` of client/src/lib/server.svelte.ts).
 *
 * Rows say what they need while they are shown. Everything has an end, whatever a server answers:
 * nothing is asked twice, answers nobody asked for are not taken, reactions are asked for one
 * message at a time, and what is kept is counted. Used from the main thread.
 */
class Lookups(private val core: Core, private val scope: CoroutineScope) {
    private data class Key(val server: String, val id: String)

    init {
        scope.launch { core.frames.collect(::take) }
        scope.launch {
            var before = emptySet<String>()
            core.servers.map { all -> all.filter(Server::ready).map(Server::address).toSet() }.distinctUntilChanged().collect { ready ->
                for (server in before - ready) lost(server)
                for (server in ready - before) back(server)
                before = ready
            }
        }
    }

    /** A connection is gone: what was asked on it is not answered any more. */
    private fun lost(server: String) {
        asked.keys.removeAll { it.server == server }
        names.removeAll { it.server == server }
        tries.keys.removeAll { it.server == server }
        silent -= server
    }

    /** Connected again: what was edited, deleted or given meanwhile was not told. */
    private fun back(server: String) {
        originals.keys.filter { it.server == server }.forEach(originals::remove)
        given.keys.filter { it.server == server }.forEach(::forget)
    }

    private fun take(f: ServerFrame) {
        val id = f.frame.text("id")
        when (f.t) {
            "messages" -> scope.launch { answered(f.server, f.frame) }
            // The frame says no author, so its signature cannot be checked here: the message is asked for again.
            "edited" -> if (id != null) Key(f.server, id).let { if (originals.remove(it) != null) asked.remove(it) }
            "deleted" -> if (id != null) {
                val key = Key(f.server, id)
                if (key in originals) originals[key] = Original.Gone
                forget(key)
            }
            "purged" -> {
                val user = f.frame.text("user")
                originals.filter { (key, o) -> key.server == f.server && (o as? Original.Said)?.author == user }.keys
                    .forEach { originals[it] = Original.Gone }
            }
            "reaction" -> if (id != null) reacted(Key(f.server, id), f.frame)
        }
    }

    // --------------------------------------------------------------- originals

    private val originals = mutableStateMapOf<Key, Original>()
    /** What was asked for, and in which channel: an answer for another is not taken. */
    private val asked = LinkedHashMap<Key, String>()
    private val waiting = LinkedHashMap<Pair<String, String>, LinkedHashSet<String>>()

    /** The message [id], or null while it is not known; [wantOriginal] asks for it. */
    fun original(server: String, id: String): Original? = originals[Key(server, id)]

    fun wantOriginal(server: String, channel: String, id: String) {
        if (asked.putIfAbsent(Key(server, id), channel) != null) return
        if (asked.size > KEPT) asked.keys.first().let { asked.remove(it); originals.remove(it) }
        gather(waiting, server to channel, id) { ids ->
            core.ask(server, "messages_get") { put("channel", channel); putJsonArray("ids") { ids.forEach { add(it) } } }
        }
    }

    /** What rows ask for in the same moment goes in one request, at most 50 to each. */
    private fun <K> gather(into: MutableMap<K, LinkedHashSet<String>>, key: K, id: String, ask: (List<String>) -> Unit) {
        val ids = into.getOrPut(key) { LinkedHashSet() }
        ids += id
        if (ids.size == 1) scope.launch {
            delay(GATHER)
            into.remove(key)?.chunked(50)?.forEach(ask)
        }
    }

    private suspend fun answered(server: String, frame: JsonObject) {
        val channel = frame.text("channel") ?: return
        val open = { id: String -> asked[Key(server, id)] == channel && Key(server, id) !in originals }
        val wanted = (frame["messages"] as? JsonArray).orEmpty().filter { it is JsonObject && it.text("id")?.let(open) == true }.take(50)
        val read = withContext(Dispatchers.Default) {
            // One whose key is on the way is not known yet.
            wanted.mapNotNull { m ->
                runCatching { WireJson.decodeFromJsonElement<Message>(m) }.getOrNull()?.takeIf { it.shut != Shut.WAIT }?.let {
                    it.id to if (it.verified) Original.Said(it.author, core.markup(it.content), it.meta, it.seal == Seal.SHUT, it.shut) else Original.Unsigned
                }
            }
        }
        for (m in wanted) (m as JsonObject).text("id")?.let { id -> if (read.none { it.first == id }) asked.remove(Key(server, id)) }
        for ((id, original) in read) if (open(id)) originals[Key(server, id)] = original
        for (gone in (frame["gone"] as? JsonArray).orEmpty()) {
            val id = (gone as? JsonPrimitive)?.contentOrNull ?: continue
            if (open(id)) originals[Key(server, id)] = Original.Gone
        }
    }

    // ------------------------------------------------------------------- names

    private val names = LinkedHashSet<Key>()
    private val unnamed = LinkedHashMap<String, LinkedHashSet<String>>()

    /** Asks once what [user], who is no member, was called; the answer is in [Server.former]. */
    fun wantName(server: Server, user: String) {
        if (user in server.members || user in server.former || names.size >= NAMES || !names.add(Key(server.address, user))) return
        gather(unnamed, server.address, user) { ids ->
            core.ask(server.address, "members_get") { putJsonArray("ids") { ids.forEach { add(it) } } }
        }
    }

    // --------------------------------------------------------------- reactions

    /** Who gave each emoji, of the messages asked about, the first asked first. */
    private val given = mutableStateMapOf<Key, Map<String, List<String>>>()
    private val order = ArrayDeque<Key>()
    /** The messages on the screen whose counts are the server's word, with their place in the channel. */
    private val wanted = HashMap<Key, Long>()
    private val tries = LinkedHashMap<Key, Int>()
    /** Answers in a row that did not come: a server that gives none is not asked for ever. */
    private val silent = HashMap<String, Int>()
    private var asking: Job? = null
    private var stale: Key? = null

    /**
     * Who gave which reaction to the message [id], by emoji: each signed by them, as the core
     * checked. Null while it is not known, and the counts of the message are the server's word.
     */
    fun reactions(server: String, id: String): Map<String, List<String>>? = given[Key(server, id)]

    /** The message is on the screen and its counts are not checked; [unwantReactions] when it no longer is. */
    fun wantReactions(server: String, message: Message) {
        val key = Key(server, message.id)
        if (key in given) return
        wanted[key] = message.seq
        if (asking?.isActive != true) asking = scope.launch { ask() }
    }

    fun unwantReactions(server: String, message: Message) {
        wanted -= Key(server, message.id)
    }

    private suspend fun ask() {
        while (true) {
            delay(GATHER)
            // The newest first: that is where a reader of a chat looks.
            val key = wanted.filterKeys { it !in given && (tries[it] ?: 0) < 2 && (silent[it.server] ?: 0) < 3 && core.server(it.server)?.ready == true }
                .maxByOrNull { it.value }?.key ?: return
            stale = null
            val answer = core.askFor(key.server, "reactions_get", "reactions", { it.text("id") == key.id }) { put("id", key.id) }
            if (answer != null) silent -= key.server else silent[key.server] = (silent[key.server] ?: 0) + 1
            // One given or taken back meanwhile may be in the answer or not: asked again.
            if (answer != null && stale != key) keep(key, answer)
            else {
                tries[key] = (tries[key] ?: 0) + 1
                if (tries.size > NAMES) tries.remove(tries.keys.first())
            }
            delay(if (answer == null) PAUSE else EVERY)
        }
    }

    private fun keep(key: Key, answer: JsonObject) {
        val by = LinkedHashMap<String, LinkedHashSet<String>>()
        for (r in (answer["items"] as? JsonArray).orEmpty()) {
            val emoji = (r as? JsonObject)?.text("emoji") ?: continue
            val user = r.text("user") ?: continue
            if (emoji in by || by.size < EMOJI) by.getOrPut(emoji) { LinkedHashSet() } += user
        }
        given[key] = by.mapValues { it.value.toList() }
        order += key
        while (order.size > KEPT || (order.size > 1 && given.values.sumOf { who -> who.values.sumOf { it.size } } > PEOPLE)) given.remove(order.removeFirst())
    }

    private fun forget(key: Key) {
        given.remove(key)
        order.remove(key)
    }

    /** One given or taken back; the core passes on only what its author signed. */
    private fun reacted(key: Key, f: JsonObject) {
        stale = key
        val by = given[key] ?: return
        val emoji = f.text("emoji") ?: return
        val user = f.text("user") ?: return
        val who = by[emoji].orEmpty()
        given[key] = when {
            f.flag("on") -> if (user in who || (who.isEmpty() && by.size >= EMOJI)) by else by + (emoji to who + user)
            user !in who -> by
            who.size > 1 -> by + (emoji to who - user)
            else -> by - emoji
        }
    }

    private companion object {
        const val GATHER = 30L
        const val EVERY = 500L
        const val PAUSE = 5_000L
        /** Messages whose original or whose reactions are kept, and people in all of those together. */
        const val KEPT = 500
        const val PEOPLE = 20_000
        const val NAMES = 10_000
        /** Different emoji under one message (`MAX_REACTIONS`). */
        const val EMOJI = 64
    }
}
