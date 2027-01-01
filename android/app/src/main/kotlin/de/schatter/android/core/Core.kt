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
import java.nio.ByteBuffer
import java.nio.ByteOrder
import java.util.Base64
import kotlin.concurrent.thread

/** Something a server said that is no part of its state: an answer, or news. `t` names it. */
class ServerFrame(
    val server: String,
    val frame: JsonObject,
    /** Someone waits for a refusal that names nothing, and says it where it belongs ([Core.awaiting]). */
    val awaited: Boolean = false,
) {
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
 * ([chat], [voice], [media], [uploads]) or [ask] and [act].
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

    /** The newest still of everyone in the call whose camera is on: a JPEG in base64, whose size and form the core checked. */
    private val _stills = MutableStateFlow<Map<String, String>>(emptyMap())
    val stills: StateFlow<Map<String, String>> = _stills.asStateFlow()

    /** In which size what is watched comes, by what it is watched by. */
    private val _sizes = MutableStateFlow<Map<String, SizeState>>(emptyMap())
    val sizes: StateFlow<Map<String, SizeState>> = _sizes.asStateFlow()

    private val _link = MutableStateFlow(LinkState())
    val link: StateFlow<LinkState> = _link.asStateFlow()

    private val _frames = MutableSharedFlow<ServerFrame>(extraBufferCapacity = 256)
    val frames: SharedFlow<ServerFrame> = _frames.asSharedFlow()
    private val _onlines = MutableSharedFlow<String>(extraBufferCapacity = 16)
    /** Servers that came online anew: what was asked on the connection before is answered by nobody. */
    val onlines: SharedFlow<String> = _onlines.asSharedFlow()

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
    val sounds = Sounds(this)
    val uploads = Uploads(this)
    val ephemeral = Ephemerals(this, door)
    val cases = Cases(this)
    val encrypted = Encrypteds(this)

    fun server(address: String): Server? = _servers.value.firstOrNull { it.address == address }

    // --------------------------------------------------------------- running

    /**
     * [servers]: address, key and whose identity goes there, as they were kept. [keep]: a folder for
     * what the core keeps itself; [device]: one for what this phone is in encrypted channels, and the
     * key it is sealed with.
     */
    fun start(identities: List<Own>, servers: List<Kept>, cache: String, keep: String? = null, device: DeviceKey? = null): String? {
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
                put("keep", keep)
            }.toString(),
            device,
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
            // What went wrong would quote what someone wrote.
            Logcat.e("schatter", "an update cannot be read: ${e.javaClass.simpleName}")
        }
    }

    private inline fun change(address: String?, crossinline to: (Server) -> Server) {
        if (address == null) return
        _servers.update { all ->
            if (all.none { it.address == address }) all + to(Server(address)) else all.map { if (it.address == address) to(it).clocked() else it }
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
                val cases = readCases(u["cases"])
                change(server) {
                    it.copy(
                        prefs = u.read("prefs") ?: emptyMap(),
                        blocked = u.read<List<String>>("blocked").orEmpty().toSet(),
                        dmOpen = u.flag("dm_open"),
                        soundboard = u.read("soundboard") ?: Soundboard(),
                        storage = u.read("storage"),
                        cases = cases,
                        caseClock = CaseClock(cases?.ms ?: 0),
                        casesGroup = u.text("cases_group"),
                        undelivered = emptySet(),
                    )
                }
                if (server != null) _onlines.tryEmit(server)
                val id = u.text("id")
                if (server != null && id != null) onPin(server, id)
            }
            "server.state" -> change(server) {
                it.copy(
                    me = u.read("me") ?: it.me,
                    info = u.read("info") ?: it.info,
                    channels = u.read("channels") ?: it.channels,
                    dms = u.read("dms") ?: it.dms,
                    sealed = u.read<Set<String>>("sealed") ?: it.sealed,
                    dmMentions = u.read("dm_mentions") ?: it.dmMentions,
                    groups = u.read("groups") ?: it.groups,
                    members = u.read<List<Member>>("members")?.associateBy(Member::id) ?: it.members,
                    former = u.read("former") ?: it.former,
                    voice = u.read<List<VoiceState>>("voice")?.associateBy(VoiceState::user) ?: it.voice,
                ).with(u.read<EncState>("encrypted"))
            }.also { if (u["voice"] != null && server == _call.value.server) dropStills() }
            "server.removed" -> {
                _servers.update { all -> all.filter { it.address != server } }
                ephemeral.forget(server ?: return)
            }
            "server.frame" -> {
                val frame = u["frame"]?.jsonObject ?: return
                if (server == null) return
                frameState(server, frame)
                _frames.tryEmit(ServerFrame(server, frame, (awaited[server] ?: 0) > 0))
            }
            "chat.log" -> {
                val channel = u.text("channel") ?: return
                val log = Log(
                    messages = u.read("messages") ?: emptyList(),
                    moreBefore = u.flag("more_before"),
                    moreAfter = u.flag("more_after"),
                    loaded = u.flag("loaded"),
                    lines = u.read("lines") ?: emptyList(),
                )
                change(server) { it.with(channel, log, log.messages) }
            }
            "chat.changes" -> {
                val channel = u.text("channel") ?: return
                val fresh: List<Message> = u.read("messages") ?: emptyList()
                val next = server(server ?: return)?.logs?.get(channel)
                    ?.changed(u.read<Set<String>>("gone").orEmpty(), u.read("at") ?: emptyList(), fresh, u["total"]?.jsonPrimitive?.intOrNull ?: -1)
                    ?: return chat.anew(server, channel)
                change(server) { it.with(channel, Log(next, u.flag("more_before"), u.flag("more_after"), u.flag("loaded"), u.read("lines") ?: emptyList()), fresh) }
            }
            "chat.unsent" -> change(server) { it.copy(unsent = u.read("messages") ?: emptyList()) }
            "chat.came" -> {
                val message = u.read<Message>("message") ?: return
                // Something came through: whoever is there takes messages again.
                change(server) { if (message.channel in it.undelivered) it.copy(undelivered = it.undelivered - message.channel) else it }
                _came.tryEmit(Came(server ?: return, message))
            }
            "encrypted.made" -> _frames.tryEmit(ServerFrame(server ?: return, JsonObject(u + ("t" to JsonPrimitive(Encrypteds.MADE)))))
            "upload.progress", "upload.done", "upload.failed" -> uploads.take(u)
            "voice.call" -> {
                val before = _call.value
                val call: CallState = WireJson.decodeFromJsonElement(u)
                _call.value = call
                if (!call.on || call.server != before.server || call.channel != before.channel) _stills.value = emptyMap()
                _sizes.update { it.filterKeys(call.watching::contains) }
            }
            "voice.still" -> {
                val user = u.text("user") ?: return
                val data = u.text("data") ?: return
                _stills.update { if (it.size < STILLS || user in it) it + (user to data) else it }
            }
            "voice.size" -> {
                val user = u.text("user") ?: return
                val size: SizeState = WireJson.decodeFromJsonElement(u)
                _sizes.update { if (it.size < STILLS || user in it) it + (user to size) else it }
            }
            "voice.speaking" -> _speaking.value = u.read<List<String>>("users").orEmpty().toSet()
            "voice.link" -> _link.value = WireJson.decodeFromJsonElement(u)
            else -> when (u.text("area")) {
                "media" -> _mediaNews.tryEmit(u)
                "ephemeral" -> ephemeral.take(u)
                "sounds" -> sounds.take(u)
            }
        }
    }

    /** A still goes with the camera it is of. */
    private fun dropStills() {
        val call = _call.value
        val voice = server(call.server)?.voice.orEmpty()
        _stills.update { all -> all.filterKeys { voice[it]?.let { v -> v.camera && v.channel == call.channel } == true } }
    }

    private fun Server.with(enc: EncState?): Server {
        if (enc == null) return this
        val there = enc.devices.associateBy(Gadget::key)
        val fresh = freshDevices.map(Gadget::key) + enc.new
        return copy(enc = enc, freshDevices = fresh.distinct().mapNotNull { there[it] }.filter { !it.here })
    }

    /** The word that there is a new device of one's own was read. */
    fun sawDevice(server: String, key: String) = change(server) { it.copy(freshDevices = it.freshDevices.filter { d -> d.key != key }) }

    /** With [log] for [channel]. Of the logs of channels that were on the screen the last few are held. */
    private fun Server.with(channel: String, log: Log, fresh: List<Message>): Server {
        val rest = logs - channel
        return copy(
            logs = (if (rest.size >= HELD_LOGS) rest - rest.keys.first() else rest) + (channel to log),
            // Confirmed: not for a moment there twice, until the core says that it no longer waits.
            unsent = if (unsent.isEmpty()) unsent else unsent.filterNot { u -> fresh.any { it.id == u.id && it.author == me?.id } },
        )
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
            "cases" -> change(server) { it.withCases(f) }
            "error" -> if (f.text("code") == "blocked") chat.wentTo(f.text("ref"))?.let { channel ->
                change(server) { if (it.dm(channel) == null) it else it.copy(undelivered = it.undelivered + channel) }
            }
        }
    }

    private val awaited = java.util.concurrent.ConcurrentHashMap<String, Int>()

    /** While [block] runs, what the server refuses without saying what is its to show, and no remark. */
    suspend fun <T> awaiting(server: String, block: suspend () -> T): T {
        awaited.merge(server, 1, Int::plus)
        try {
            return block()
        } finally {
            awaited.merge(server, -1, Int::plus)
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
        return confirmed(server, id, "acted") {
            send("server", "act") {
                put("server", server); put("id", id); put("action", buildJsonObject { put("k", k); fields() })
            }
        }
    }

    /** [ask]s under [id], and waits for the frame [yes] with it (null) or for what was said instead. */
    private suspend fun confirmed(server: String, id: String, yes: String, ask: () -> Unit): String? {
        val answer = withTimeoutOrNull(10_000) {
            frames.onSubscription { ask() }.first {
                it.server == server && ((it.t == yes && it.frame.text("id") == id) || (it.t == "error" && it.frame.text("ref") == id))
            }
        } ?: return "core.conn.noResponse"
        return if (answer.t == yes) null else answer.frame.text("message") ?: answer.frame.text("code") ?: ""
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

    /** New cases were looked at, or the word of them put away. */
    fun sawCases(server: String) = change(server) { it.copy(caseGain = null) }

    /** Asks [user] for their attention. Returns null when it reached them, or what was said instead. */
    suspend fun poke(server: String, user: String, text: String): String? {
        val id = newId()
        return confirmed(server, id, "poked") {
            send("server", "poke") { put("server", server); put("id", id); put("user", user); put("text", text) }
        }
    }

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
    /** What a file holds: an identity, or one that a password opens ([unlockIdentity]). */
    fun importIdentity(file: String): Result<InFile> {
        val o = question("identity_import", file) as? JsonObject
        return if (o?.flag("locked") == true) Result.success(InFile.Locked(file, o.text("name") ?: "")) else identity(o).map(InFile::Open)
    }
    fun exportIdentity(own: Own): String? = (question("identity_export", own.secret, own.name) as? JsonObject)?.text("file")

    /** These two work a key out of the password, which takes a while: never on the main thread. */
    fun unlockIdentity(file: InFile.Locked, password: String): Result<Own> = identity(question("identity_unlock", file.text, password))
    fun lockIdentity(own: Own, password: String): Result<String> {
        val o = question("identity_lock", own(own).toString(), password) as? JsonObject
        return o?.text("file")?.let { Result.success(it) } ?: Result.failure(Said(o?.text("error") ?: "core.identity.damaged"))
    }

    /** An address or an invite link taken apart; fails with a [Said]. */
    fun link(text: String): Result<Link> {
        val o = question("link", text) as? JsonObject ?: return Result.failure(Said("core.add.notAddress"))
        o.text("error")?.let { return Result.failure(Said(it)) }
        return Result.success(Link(o.text("address") ?: "", o.text("invite"), o.text("claim")))
    }

    fun markup(text: String): List<Node> = question("markup", text)?.let { WireJson.decodeFromJsonElement(it) } ?: emptyList()

    /** A tone for when no call plays it: 48 kHz, one channel. */
    fun tone(tone: Tone, volume: Float): ShortArray? {
        val pcm = (question("tone", tone.wire, volume.toString()) as? JsonObject)?.text("pcm") ?: return null
        val bytes = ByteBuffer.wrap(Base64.getUrlDecoder().decode(pcm)).order(ByteOrder.LITTLE_ENDIAN).asShortBuffer()
        return ShortArray(bytes.remaining()).also(bytes::get)
    }

    fun newId(): String = (question("id") as? JsonObject)?.text("id") ?: ""

    private fun own(o: Own) = buildJsonObject { put("secret", o.secret); put("name", o.name) }
}

/** Logs held of a server: more than can be open at once (`MAX_OPEN` in android/rust/src/chat.rs). */
private const val HELD_LOGS = 7
/** Stills held at once: as many as the core hands over before it leaves one out. */
private const val STILLS = 64

/** What the file of an identity holds. */
sealed interface InFile {
    class Open(val own: Own) : InFile
    /** [text] is the file, [name] whose it says it is. */
    class Locked(val text: String, val name: String) : InFile
}

/** What went wrong, as a key of the words (`t(key)`). */
class Said(val key: String) : Exception(key)

data class Link(val address: String, val invite: String?, val claim: String?)

/** A server as it is kept on the phone. */
@kotlinx.serialization.Serializable
data class Kept(val address: String, val name: String = "", val pin: String? = null, val who: String? = null)

/** A message in a channel: one to go to, or one just said. */
class Spot(val server: String, val channel: String, val id: String)

/** Messages (android/rust/src/chat.rs). */
class Chat internal constructor(private val core: Core) {
    private fun to(t: String, server: String, channel: String, fields: JsonObjectBuilder.() -> Unit = {}) =
        core.send("chat", t) { put("server", server); put("channel", channel); fields() }

    /** What is on the screen. */
    private val opened = java.util.concurrent.ConcurrentHashMap.newKeySet<Pair<String, String>>()

    private val _jump = MutableStateFlow<Spot?>(null)
    /** The message the list of its channel is to go to, until it is there ([jumped]). */
    val jump: StateFlow<Spot?> = _jump.asStateFlow()

    private val _said = MutableStateFlow<Spot?>(null)
    /** What was said last: whoever says something is back at the newest. */
    val said: StateFlow<Spot?> = _said.asStateFlow()

    fun open(server: String, channel: String) { opened += server to channel; to("open", server, channel) }
    fun close(server: String, channel: String) { opened -= server to channel; to("close", server, channel) }

    /** Has an open log told whole again: an update did not fit what is held. */
    internal fun anew(server: String, channel: String) { if (server to channel in opened) to("open", server, channel) }

    fun more(server: String, channel: String, newer: Boolean = false) = to("more", server, channel) { put("newer", newer) }

    /** Goes to a message of a channel that is open or being opened: it is loaded, scrolled to and lights up. */
    fun around(server: String, channel: String, id: String) {
        _jump.value = Spot(server, channel, id)
        to("around", server, channel) { put("id", id) }
    }

    fun jumped(to: Spot) { _jump.compareAndSet(to, null) }

    /** Where one is in an open channel: the place of the oldest message in view, null at the newest. */
    fun place(server: String, channel: String, seq: Long?) = to("place", server, channel) { put("seq", seq) }

    fun newest(server: String, channel: String) = to("newest", server, channel)

    /** Where what was said last went, by the message's id: an `error` names no channel. */
    private val went = object : LinkedHashMap<String, String>() {
        override fun removeEldestEntry(eldest: Map.Entry<String, String>) = size > 64
    }
    internal fun wentTo(id: String?): String? = synchronized(went) { went[id] }

    /**
     * Returns the message's id. Until the server has it, it is in [Server.unsent], and stays there
     * with the reason if it is refused or lost ([again], [discard]).
     */
    fun say(server: String, channel: String, content: String, meta: String? = null): String {
        val id = core.newId()
        synchronized(went) { went[id] = channel }
        to("say", server, channel) { put("id", id); put("content", content); put("meta", meta) }
        _said.value = Spot(server, channel, id)
        return id
    }

    /** Sends one that did not get through again. */
    fun again(server: String, m: Unsent) {
        core.send("chat", "again") { put("server", server); put("id", m.id) }
        _said.value = Spot(server, m.channel, m.id)
    }

    fun discard(server: String, m: Unsent) = core.send("chat", "discard") { put("server", server); put("id", m.id) }

    fun edit(server: String, channel: String, id: String, content: String, meta: String? = null) =
        to("edit", server, channel) { put("id", id); put("content", content); put("meta", meta) }

    fun delete(server: String, channel: String, id: String) {
        done(id)
        to("delete", server, channel) { put("id", id) }
    }

    fun react(server: String, channel: String, id: String, emoji: String, on: Boolean) {
        done(id)
        to("react", server, channel) { put("id", id); put("emoji", emoji); put("on", on) }
    }

    /** The messages something was done to last: what the server says against it names the message. */
    private val doneTo = LinkedHashSet<String>()

    private fun done(id: String) = synchronized(doneTo) {
        doneTo -= id
        doneTo += id
        if (doneTo.size > 32) doneTo -= doneTo.first()
    }

    /** Whether a refusal that names [ref] is one of a deletion or a reaction, which nobody else says. */
    internal fun wasDoneTo(ref: String?): Boolean = ref != null && synchronized(doneTo) { doneTo.remove(ref) }

    /** Read up to [seq]; further back than before, it is unread again from there, on this phone. */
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

    /**
     * [mode]: `open`, `voice` or `push`; [threshold] in dBFS and [hold] in milliseconds as in the
     * settings; [level]: a quiet voice is raised.
     */
    fun gate(mode: String, suppress: Boolean, threshold: Float, hold: Int = 300, level: Boolean = true) =
        core.send("voice", "gate") {
            put("mode", mode); put("suppress", suppress); put("threshold", threshold); put("hold", hold); put("level", level)
        }

    fun talk(on: Boolean) = core.send("voice", "talk") { put("on", on) }
    fun keyframe(user: String) = core.send("voice", "keyframe") { put("user", user) }

    /** In which size what is watched is to come: `auto`, `large` or `small`. */
    fun size(user: String, choice: String) = core.send("voice", "size") { put("user", user); put("choice", choice) }

    /** How many of the phone's pixels high it is drawn. */
    fun placed(user: String, height: Float) = core.send("voice", "placed") { put("user", user); put("height", height) }
}

/** Pictures and files (android/rust/src/media.rs); what comes of it is told in [Core.mediaNews]. */
class Media internal constructor(private val core: Core) {
    fun picture(server: String, kind: String, hash: String) =
        core.send("media", "picture") { put("server", server); put("kind", kind); put("hash", hash) }

    /** [thumb]: `ref.h` is a thumbnail's hash; [size]: what its sender signed, more is not taken. */
    fun file(server: String, ref: FileRef, thumb: Boolean = false, size: Long? = null) =
        core.send("media", "file") { put("server", server); put("id", ref.id); put("hash", ref.h); put("thumb", thumb); put("size", size) }

    fun cancel(id: String) = core.send("media", "cancel") { put("id", id) }
}
