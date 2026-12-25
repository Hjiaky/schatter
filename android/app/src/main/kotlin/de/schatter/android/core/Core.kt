package de.schatter.android.core

import android.util.Log as Logcat
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.flow.MutableSharedFlow
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.SharedFlow
import kotlinx.coroutines.flow.StateFlow
import kotlinx.coroutines.flow.asSharedFlow
import kotlinx.coroutines.flow.asStateFlow
import kotlinx.coroutines.flow.first
import kotlinx.coroutines.flow.onSubscription
import kotlinx.coroutines.flow.update
import kotlinx.coroutines.withTimeoutOrNull
import kotlinx.serialization.json.JsonElement
import kotlinx.serialization.json.JsonObject
import kotlinx.serialization.json.JsonObjectBuilder
import kotlinx.serialization.json.JsonPrimitive
import kotlinx.serialization.json.booleanOrNull
import kotlinx.serialization.json.buildJsonObject
import kotlinx.serialization.json.contentOrNull
import kotlinx.serialization.json.decodeFromJsonElement
import kotlinx.serialization.json.intOrNull
import kotlinx.serialization.json.jsonObject
import kotlinx.serialization.json.jsonPrimitive
import kotlinx.serialization.json.longOrNull
import kotlinx.serialization.json.put
import kotlinx.serialization.json.putJsonArray
import kotlin.concurrent.thread

/** Something a server said that is no part of its state: an answer, or news. `t` names it. */
class ServerFrame(val server: String, val frame: JsonObject) {
    val t: String get() = frame.text("t") ?: ""
}

/** A message came, in any channel. */
class Came(val server: String, val message: Message)

fun JsonObject.text(key: String): String? = (this[key] as? JsonPrimitive)?.contentOrNull
fun JsonObject.long(key: String): Long? = (this[key] as? JsonPrimitive)?.longOrNull
fun JsonObject.flag(key: String): Boolean = (this[key] as? JsonPrimitive)?.booleanOrNull == true

/**
 * What the app knows, kept up from the Rust core's updates, and what it can ask of it. The state
 * is held here and nowhere else; screens read [servers] and call the functions of an area
 * ([chat], [voice], [media]) or [ask] and [act].
 *
 * A new kind of update is one more branch in [take]; a new command is a function in its area.
 */
class Core(private val door: Door = NativeDoor) {
    private val _servers = MutableStateFlow<List<Server>>(emptyList())
    /** In the order of the list. */
    val servers: StateFlow<List<Server>> = _servers.asStateFlow()

    private val _call = MutableStateFlow(CallState())
    val call: StateFlow<CallState> = _call.asStateFlow()

    private val _speaking = MutableStateFlow<Set<String>>(emptySet())
    val speaking: StateFlow<Set<String>> = _speaking.asStateFlow()

    private val _link = MutableStateFlow(LinkState())
    val link: StateFlow<LinkState> = _link.asStateFlow()

    private val _frames = MutableSharedFlow<ServerFrame>(extraBufferCapacity = 256)
    val frames: SharedFlow<ServerFrame> = _frames.asSharedFlow()

    private val _came = MutableSharedFlow<Came>(extraBufferCapacity = 256)
    val came: SharedFlow<Came> = _came.asSharedFlow()

    /** Updates of the area `media`, as they are (android/rust/src/media.rs). */
    private val _mediaNews = MutableSharedFlow<JsonObject>(extraBufferCapacity = 256)
    val mediaNews: SharedFlow<JsonObject> = _mediaNews.asSharedFlow()

    /** Told when a server is let in: its address, its key and its name, to be kept. */
    var onPin: (address: String, id: String) -> Unit = { _, _ -> }

    val chat = Chat(this)
    val voice = Voice(this)
    val media = Media(this)

    fun server(address: String): Server? = _servers.value.firstOrNull { it.address == address }

    // --------------------------------------------------------------- running

    /** [servers]: address, key and whose identity goes there, as they were kept. */
    fun start(identities: List<Own>, servers: List<Kept>, cache: String): String? {
        _servers.value = servers.map { Server(it.address, savedName = it.name) }
        val wrong = door.start(
            buildJsonObject {
                putJsonArray("identities") { identities.forEach { add(own(it)) } }
                putJsonArray("servers") {
                    servers.forEach { s ->
                        add(buildJsonObject { put("address", s.address); put("pin", s.pin); put("who", s.who) })
                    }
                }
                put("cache", cache)
            }.toString(),
        )
        if (wrong != null) return wrong
        running = true
        thread(name = "schatter-core", isDaemon = true) {
            while (running) door.next(500)?.let(::takeText)
        }
        return null
    }

    @Volatile private var running = false

    fun stop() {
        running = false
        door.stop()
    }

    internal fun takeText(text: String) {
        try {
            take(WireJson.parseToJsonElement(text).jsonObject)
        } catch (e: Exception) {
            // One update that cannot be read is one update less, not the end of the app.
            Logcat.e("schatter", "an update cannot be read", e)
        }
    }

    private inline fun change(address: String?, crossinline to: (Server) -> Server) {
        if (address == null) return
        _servers.update { all ->
            if (all.none { it.address == address }) all + to(Server(address)) else all.map { if (it.address == address) to(it) else it }
        }
    }

    private inline fun <reified T> JsonObject.read(key: String): T? = this[key]?.let { WireJson.decodeFromJsonElement<T>(it) }

    private fun take(u: JsonObject) {
        val server = u.text("server")
        when (u.text("area") + "." + u.text("t")) {
            "server.status" -> change(server) {
                it.copy(
                    status = u.read<Status>("status") ?: it.status,
                    why = u.text("why"),
                    detail = u.text("detail"),
                    tries = u["tries"]?.jsonPrimitive?.intOrNull ?: 1,
                    changed = u.flag("changed"),
                )
            }
            "server.online" -> {
                change(server) {
                    it.copy(
                        prefs = u.read("prefs") ?: emptyMap(),
                        blocked = u.read<List<String>>("blocked").orEmpty().toSet(),
                        dmOpen = u.flag("dm_open"),
                        soundboard = u.read("soundboard") ?: Soundboard(),
                        storage = u.read("storage"),
                        cases = u.read("cases"),
                        casesGroup = u.text("cases_group"),
                        undelivered = emptySet(),
                    )
                }
                val id = u.text("id")
                if (server != null && id != null) onPin(server, id)
            }
            "server.state" -> change(server) {
                it.copy(
                    me = u.read("me") ?: it.me,
                    info = u.read("info") ?: it.info,
                    channels = u.read("channels") ?: it.channels,
                    dms = u.read("dms") ?: it.dms,
                    dmMentions = u.read("dm_mentions") ?: it.dmMentions,
                    groups = u.read("groups") ?: it.groups,
                    members = u.read<List<Member>>("members")?.associateBy(Member::id) ?: it.members,
                    former = u.read("former") ?: it.former,
                    voice = u.read<List<VoiceState>>("voice")?.associateBy(VoiceState::user) ?: it.voice,
                )
            }
            "server.removed" -> _servers.update { all -> all.filter { it.address != server } }
            "server.frame" -> {
                val frame = u["frame"]?.jsonObject ?: return
                if (server == null) return
                frameState(server, frame)
                _frames.tryEmit(ServerFrame(server, frame))
            }
            "chat.log" -> {
                val channel = u.text("channel") ?: return
                val log = Log(
                    messages = u.read("messages") ?: emptyList(),
                    moreBefore = u.flag("more_before"),
                    moreAfter = u.flag("more_after"),
                    loaded = u.flag("loaded"),
                )
                change(server) { it.copy(logs = it.logs + (channel to log)) }
            }
            "chat.came" -> {
                val message = u.read<Message>("message") ?: return
                // Something came through: whoever is there takes messages again.
                change(server) { if (message.channel in it.undelivered) it.copy(undelivered = it.undelivered - message.channel) else it }
                _came.tryEmit(Came(server ?: return, message))
            }
            "voice.call" -> _call.value = WireJson.decodeFromJsonElement(u)
            "voice.speaking" -> _speaking.value = u.read<List<String>>("users").orEmpty().toSet()
            "voice.link" -> _link.value = WireJson.decodeFromJsonElement(u)
            else -> if (u.text("area") == "media") _mediaNews.tryEmit(u)
        }
    }

    /** What a frame changes that the core's own state does not hold. */
    private fun frameState(server: String, f: JsonObject) {
        when (f.text("t")) {
            "notify" -> change(server) {
                val scope = f.text("scope") ?: return@change it
                val level = f.text("level")
                it.copy(prefs = if (level == null) it.prefs - scope else it.prefs + (scope to level))
            }
            "dm_settings" -> change(server) {
                it.copy(blocked = f.read<List<String>>("blocked").orEmpty().toSet(), dmOpen = f.flag("dm_open"))
            }
            "error" -> if (f.text("code") == "blocked") chat.saidIn(f.text("ref"))?.let { channel ->
                change(server) { if (it.dm(channel) == null) it else it.copy(undelivered = it.undelivered + channel) }
            }
        }
    }

    // ---------------------------------------------------------------- asking

    /** Sends a command (android/rust/src/engine.rs, `Cmd`). */
    fun send(area: String, t: String, fields: JsonObjectBuilder.() -> Unit = {}) {
        val cmd = buildJsonObject { put("area", area); put("t", t); fields() }
        val wrong = door.send(cmd.toString())
        // A command the core cannot read is a mistake in this app; the text may hold what someone wrote.
        if (wrong != null) Logcat.e("schatter", "$area.$t was not taken: $wrong")
    }

    /** Sends a request that is not signed, as the protocol writes it (core/src/wire.rs, `Request`). */
    fun ask(server: String, t: String, fields: JsonObjectBuilder.() -> Unit = {}) =
        send("server", "ask") { put("server", server); put("request", buildJsonObject { put("t", t); fields() }) }

    /**
     * [ask], and waits for the answer: the first frame [answer] for which [which] holds; null if
     * none came in ten seconds.
     */
    suspend fun askFor(
        server: String,
        t: String,
        answer: String,
        which: (JsonObject) -> Boolean = { true },
        fields: JsonObjectBuilder.() -> Unit = {},
    ): JsonObject? = withTimeoutOrNull(10_000) {
        frames.onSubscription { ask(server, t, fields) }
            .first { it.server == server && it.t == answer && which(it.frame) }.frame
    }

    /**
     * Does what a moderator or an admin does (core/src/wire.rs, `Action`), signed. Returns null
     * when the server did it, or what it said instead.
     */
    suspend fun act(server: String, k: String, fields: JsonObjectBuilder.() -> Unit = {}): String? {
        val id = newId()
        val answer = withTimeoutOrNull(10_000) {
            frames.onSubscription {
                send("server", "act") {
                    put("server", server); put("id", id); put("action", buildJsonObject { put("k", k); fields() })
                }
            }.first {
                it.server == server && ((it.t == "acted" && it.frame.text("id") == id) || (it.t == "error" && it.frame.text("ref") == id))
            }
        } ?: return "core.conn.noResponse"
        return if (answer.t == "acted") null else answer.frame.text("message") ?: answer.frame.text("code") ?: ""
    }

    // --------------------------------------------------------------- servers

    /** Takes a server into the list and connects; or connects again, with an invite or as [who]. */
    fun add(address: String, invite: String? = null, claim: String? = null, who: String? = null) {
        change(address) { it }
        send("server", "add") { put("server", address); put("address", address); put("invite", invite); put("claim", claim); put("who", who) }
    }

    fun remove(address: String) = send("server", "remove") { put("server", address) }

    /** Tries again now; [trust]: the person takes the key the server has. */
    fun retry(address: String, trust: Boolean = false) = send("server", "retry") { put("server", address); put("trust", trust) }

    /** The network or the app is back: whatever waits tries now. */
    fun wake() = send("server", "wake")

    /** Whether the app is in front of the person: what comes while it is not is not seen, and counts. */
    fun front(on: Boolean) = send("server", "front") { put("on", on) }

    fun identities(all: List<Own>) = send("server", "identities") { putJsonArray("identities") { all.forEach { add(own(it)) } } }

    fun poke(server: String, user: String, text: String) =
        send("server", "poke") { put("server", server); put("user", user); put("text", text) }

    // ------------------------------------------------------- without a server

    private fun question(what: String, a: String? = null, b: String? = null): JsonElement? =
        door.ask(what, a, b)?.let(WireJson::parseToJsonElement)

    private fun identity(e: JsonElement?): Result<Own> {
        val o = e as? JsonObject ?: return Result.failure(Said("core.identity.damaged"))
        o.text("error")?.let { return Result.failure(Said(it)) }
        return Result.success(WireJson.decodeFromJsonElement(o))
    }

    fun newIdentity(name: String): Result<Own> = identity(question("identity_new", name))
    fun identityOf(secret: String, name: String): Result<Own> = identity(question("identity_of", secret, name))
    fun importIdentity(file: String): Result<Own> = identity(question("identity_import", file))
    fun exportIdentity(own: Own): String? = (question("identity_export", own.secret, own.name) as? JsonObject)?.text("file")

    /** An address or an invite link taken apart; fails with a [Said]. */
    fun link(text: String): Result<Link> {
        val o = question("link", text) as? JsonObject ?: return Result.failure(Said("core.add.notAddress"))
        o.text("error")?.let { return Result.failure(Said(it)) }
        return Result.success(Link(o.text("address") ?: "", o.text("invite"), o.text("claim")))
    }

    fun markup(text: String): List<Node> = question("markup", text)?.let { WireJson.decodeFromJsonElement(it) } ?: emptyList()

    fun newId(): String = (question("id") as? JsonObject)?.text("id") ?: ""

    private fun own(o: Own) = buildJsonObject { put("secret", o.secret); put("name", o.name) }
}

/** What went wrong, as a key of the words (`t(key)`). */
class Said(val key: String) : Exception(key)

data class Link(val address: String, val invite: String?, val claim: String?)

/** A server as it is kept on the phone. */
@kotlinx.serialization.Serializable
data class Kept(val address: String, val name: String = "", val pin: String? = null, val who: String? = null)

/** Messages (android/rust/src/chat.rs). */
class Chat internal constructor(private val core: Core) {
    private fun to(t: String, server: String, channel: String, fields: JsonObjectBuilder.() -> Unit = {}) =
        core.send("chat", t) { put("server", server); put("channel", channel); fields() }

    fun open(server: String, channel: String) = to("open", server, channel)
    fun close(server: String, channel: String) = to("close", server, channel)
    fun more(server: String, channel: String, newer: Boolean = false) = to("more", server, channel) { put("newer", newer) }
    fun around(server: String, channel: String, id: String) = to("around", server, channel) { put("id", id) }
    fun newest(server: String, channel: String) = to("newest", server, channel)

    /** Where what was said last went, by the message's id: an `error` names no channel. */
    private val said = object : LinkedHashMap<String, String>() {
        override fun removeEldestEntry(eldest: Map.Entry<String, String>) = size > 64
    }
    internal fun saidIn(id: String?): String? = synchronized(said) { said[id] }

    /** Returns the message's id: an `error` frame with it as `ref` says that it was refused. */
    fun say(server: String, channel: String, content: String, meta: String? = null): String {
        val id = core.newId()
        synchronized(said) { said[id] = channel }
        to("say", server, channel) { put("id", id); put("content", content); put("meta", meta) }
        return id
    }

    fun edit(server: String, channel: String, id: String, content: String, meta: String? = null) =
        to("edit", server, channel) { put("id", id); put("content", content); put("meta", meta) }

    fun delete(server: String, channel: String, id: String) = to("delete", server, channel) { put("id", id) }

    fun react(server: String, channel: String, id: String, emoji: String, on: Boolean) =
        to("react", server, channel) { put("id", id); put("emoji", emoji); put("on", on) }

    fun read(server: String, channel: String, seq: Long) = to("read", server, channel) { put("seq", seq) }
}

/** The call (android/rust/src/voice.rs). */
class Voice internal constructor(private val core: Core) {
    fun join(server: String, channel: String, muted: Boolean = false) =
        core.send("voice", "join") { put("server", server); put("channel", channel); put("muted", muted) }

    fun leave() = core.send("voice", "leave")
    fun mute(on: Boolean) = core.send("voice", "mute") { put("on", on) }
    fun deafen(on: Boolean) = core.send("voice", "deafen") { put("on", on) }
    fun watch(user: String, on: Boolean) = core.send("voice", "watch") { put("user", user); put("on", on) }

    /** 1 as they are, 2 at most; [screen]: the sound of what they share. */
    fun volume(user: String, gain: Float, screen: Boolean = false) =
        core.send("voice", "volume") { put("user", user); put("screen", screen); put("gain", gain) }

    /** [mode]: `open`, `voice` or `push`; [threshold] in dB above silence. */
    fun gate(mode: String, suppress: Boolean, threshold: Float) =
        core.send("voice", "gate") { put("mode", mode); put("suppress", suppress); put("threshold", threshold) }

    fun talk(on: Boolean) = core.send("voice", "talk") { put("on", on) }
    fun keyframe(user: String) = core.send("voice", "keyframe") { put("user", user) }
}

/** Pictures and files (android/rust/src/media.rs); what comes of it is told in [Core.mediaNews]. */
class Media internal constructor(private val core: Core) {
    fun picture(server: String, kind: String, hash: String) =
        core.send("media", "picture") { put("server", server); put("kind", kind); put("hash", hash) }

    fun file(server: String, ref: FileRef) =
        core.send("media", "file") { put("server", server); put("id", ref.id); put("hash", ref.h); put("name", ref.n) }

    fun upload(server: String, channel: String, id: String, path: String) =
        core.send("media", "upload") { put("server", server); put("channel", channel); put("id", id); put("path", path) }

    fun cancel(id: String) = core.send("media", "cancel") { put("id", id) }
}
