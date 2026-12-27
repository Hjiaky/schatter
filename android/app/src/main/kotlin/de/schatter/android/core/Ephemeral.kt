package de.schatter.android.core

import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.flow.MutableSharedFlow
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.SharedFlow
import kotlinx.coroutines.flow.StateFlow
import kotlinx.coroutines.flow.asSharedFlow
import kotlinx.coroutines.flow.asStateFlow
import kotlinx.coroutines.flow.first
import kotlinx.coroutines.flow.onSubscription
import kotlinx.coroutines.flow.update
import kotlinx.coroutines.withContext
import kotlinx.coroutines.withTimeoutOrNull
import kotlinx.serialization.Serializable
import kotlinx.serialization.json.JsonObject
import kotlinx.serialization.json.JsonPrimitive
import kotlinx.serialization.json.add
import kotlinx.serialization.json.addJsonObject
import kotlinx.serialization.json.buildJsonObject
import kotlinx.serialization.json.decodeFromJsonElement
import kotlinx.serialization.json.jsonArray
import kotlinx.serialization.json.long
import kotlinx.serialization.json.jsonPrimitive
import kotlinx.serialization.json.put
import kotlinx.serialization.json.putJsonArray

/** A file of an ephemeral message; its bytes are had from [Ephemerals.read] while the message is here. */
@Serializable
data class EphFile(
    val name: String,
    val size: Long,
    val spoiler: Boolean = false,
    /** Bytes that arrived; of ours, that went out. */
    val got: Long = 0,
    val whole: Boolean = false,
    /** What it is by its bytes, once it is whole. */
    val kind: String = "",
    val picture: Boolean = false,
    /** Why it will not arrive: a key of the words. */
    val why: String? = null,
)

/** An ephemeral message, held in memory and nowhere else until [until] (android/rust/src/ephemeral.rs, `Shown`). */
@Serializable
data class EphItem(
    val id: String,
    val channel: String,
    val author: String,
    val content: String,
    val blocks: List<Node> = emptyList(),
    val at: Long = 0,
    val until: Long,
    val files: List<EphFile> = emptyList(),
    /** Sent from here. */
    val mine: Boolean = false,
    /** Ours: how many other people the server handed it to. */
    val to: Int? = null,
    val sending: Boolean = false,
    /** Ours: why it was not (wholly) sent. A key of the words, or the server's. */
    val failed: String? = null,
    val seal: Seal = Seal.PLAIN,
) {
    /** Never what it says, wherever this ends up being printed. */
    override fun toString() = "EphItem($id)"
}

/** One came from someone else: enough for a mark or a notification, and nothing it says. */
class EphCame(val server: String, val channel: String, val author: String, val id: String)

/** A file to go with an ephemeral message, read into memory. */
class EphPick(val name: String, val bytes: ByteArray, val spoiler: Boolean = false)

/** Why one went nowhere: a key of the words, and the limit it names. */
class EphRefused(val why: String, val limit: Long = 0)

/** Ephemeral messages (android/rust/src/ephemeral.rs). */
class Ephemerals internal constructor(private val core: Core, private val door: Door) {
    private val _all = MutableStateFlow<Map<String, List<EphItem>>>(emptyMap())
    /** By server, in the order they came. One whose time is up may still be here for a moment: look at [EphItem.until]. */
    val all: StateFlow<Map<String, List<EphItem>>> = _all.asStateFlow()

    private val _unseen = MutableStateFlow<Set<Pair<String, String>>>(emptySet())
    /** Server and channel of those that came while nobody looked: such a channel counts as unread. */
    val unseen: StateFlow<Set<Pair<String, String>>> = _unseen.asStateFlow()

    private val _came = MutableSharedFlow<EphCame>(extraBufferCapacity = 64)
    /** For notifications: what one says must not be in them, for they outlive it (`core.notify.ephemeral`). */
    val came: SharedFlow<EphCame> = _came.asSharedFlow()

    private val answers = MutableSharedFlow<JsonObject>(extraBufferCapacity = 16)

    fun item(server: String, id: String): EphItem? = _all.value[server]?.firstOrNull { it.id == id }

    /** Sends one, shown for [ttl] seconds. Null once it is on its way and in the list, or why it is not. */
    suspend fun say(server: String, channel: String, content: String, ttl: Int, files: List<EphPick>, strip: Boolean = true): EphRefused? {
        val id = core.newId()
        val cmd = buildJsonObject {
            put("area", "ephemeral"); put("t", "say"); put("server", server); put("channel", channel); put("id", id)
            put("content", content); put("ttl", ttl); put("strip", strip)
            putJsonArray("files") { files.forEach { f -> addJsonObject { put("name", f.name); put("spoiler", f.spoiler) } } }
        }.toString()
        val answer = withTimeoutOrNull(10_000) {
            answers.onSubscription {
                // Hashing the files takes a moment: not on the thread that draws.
                val wrong = withContext(Dispatchers.IO) { door.ephemeral(cmd, files.map(EphPick::bytes).toTypedArray()) }
                if (wrong != null) emit(buildJsonObject { put("id", id); put("why", "core.msg.sendingFailed") })
            }.first { it.text("id") == id }
        } ?: return EphRefused("core.msg.sendingFailed")
        return answer.text("why")?.let { EphRefused(it, answer.long("limit") ?: 0) }
    }

    /** Stops sending the files of one of ours. */
    fun stop(server: String, id: String) = core.send("ephemeral", "stop") { put("server", server); put("id", id) }

    /** Forgets one here and now. */
    fun dismiss(server: String, id: String) {
        // At once here, and there as soon as it hears of it.
        _all.update { all -> all + (server to all[server].orEmpty().filter { it.id != id }) }
        core.send("ephemeral", "dismiss") { put("server", server); put("id", id) }
    }

    /** Those of a channel are on the screen, and someone is looking. */
    fun looked(server: String, channel: String) = _unseen.update { it - (server to channel) }

    /** Up to [length] bytes of a file from [at]; null once its message is gone. */
    fun read(server: String, id: String, file: Int, at: Long, length: Int): ByteArray? {
        val item = item(server, id) ?: return null
        return if (item.until <= System.currentTimeMillis()) null else door.ephemeralRead(server, id, file, at, length)
    }

    internal fun take(u: JsonObject) {
        val server = u.text("server") ?: return
        when (u.text("t")) {
            "list" -> {
                val items = u["items"]?.let { WireJson.decodeFromJsonElement<List<EphItem>>(it) }.orEmpty()
                _all.update { it + (server to items) }
                _unseen.update { all -> all.filter { (s, c) -> s != server || items.any { it.channel == c && !it.mine } }.toSet() }
            }
            "progress" -> {
                val got = u["got"]?.jsonArray?.map { it.jsonPrimitive.long }.orEmpty()
                _all.update { all ->
                    all + (server to all[server].orEmpty().map { item ->
                        if (item.id != u.text("id")) item
                        else item.copy(files = item.files.mapIndexed { at, f -> f.copy(got = got.getOrElse(at) { f.got }) })
                    })
                }
            }
            "came" -> {
                val came = EphCame(server, u.text("channel") ?: return, u.text("author") ?: return, u.text("id") ?: return)
                _unseen.update { it + (server to came.channel) }
                _came.tryEmit(came)
            }
            "said" -> answers.tryEmit(u)
        }
    }

    internal fun forget(server: String) {
        _all.update { it - server }
        _unseen.update { all -> all.filter { it.first != server }.toSet() }
    }
}
