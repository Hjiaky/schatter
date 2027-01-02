package de.schatter.android

import android.content.Context
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.setValue
import de.schatter.android.core.Core
import de.schatter.android.core.Door
import de.schatter.android.core.Kept
import de.schatter.android.core.Lookups
import de.schatter.android.core.NativeDoor
import de.schatter.android.core.Own
import de.schatter.android.core.Server
import de.schatter.android.core.conversationWith
import de.schatter.android.core.isEncrypted
import de.schatter.android.core.text
import de.schatter.android.platform.Connected
import de.schatter.android.platform.Inbox
import de.schatter.android.platform.KeystoreSeal
import de.schatter.android.platform.OwnSounds
import de.schatter.android.platform.OwnPictures
import de.schatter.android.platform.PhoneVoice
import de.schatter.android.platform.Notifier
import de.schatter.android.platform.Seal
import de.schatter.android.platform.Store
import de.schatter.android.platform.Tones
import de.schatter.android.ui.Nav
import de.schatter.android.ui.Words
import de.schatter.android.ui.nameOfChannel
import de.schatter.android.ui.chat.Staged
import de.schatter.android.ui.chat.Composers
import de.schatter.android.ui.chat.Composing
import de.schatter.android.ui.parts.Pictures
import de.schatter.android.ui.people.Pokes
import de.schatter.android.ui.people.canReach
import de.schatter.android.ui.t
import de.schatter.android.ui.voice.keepVolumes
import de.schatter.android.ui.voice.stopUnheard
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.Job
import kotlinx.coroutines.SupervisorJob
import kotlinx.coroutines.cancel
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.StateFlow
import kotlinx.coroutines.flow.asStateFlow
import kotlinx.coroutines.flow.distinctUntilChanged
import kotlinx.coroutines.flow.filter
import kotlinx.coroutines.flow.first
import kotlinx.coroutines.flow.map
import kotlinx.coroutines.flow.mapNotNull
import kotlinx.coroutines.flow.merge
import kotlinx.coroutines.flow.onSubscription
import kotlinx.coroutines.launch
import kotlinx.coroutines.withTimeoutOrNull
import kotlinx.serialization.json.JsonArray
import kotlinx.serialization.json.JsonPrimitive
import kotlinx.serialization.json.contentOrNull
import kotlinx.serialization.json.put

/** Everything the app holds, made once in [SchatterApp]. Used from the main thread. */
class AppState(val context: Context, door: Door = NativeDoor, seal: Seal = KeystoreSeal()) {
    val scope = CoroutineScope(SupervisorJob() + Dispatchers.Main.immediate)
    val store = Store(context, seal)
    val core = Core(door)
    val nav = Nav()
    val sounds = OwnSounds(context.filesDir.resolve("sounds"))
    val tones = Tones(core, store.settings, scope, { notifier.telling })
    /** Files attached and not sent yet. */
    val staged by lazy { Staged(this) }
    /** What is being written, by channel, and the drafts of it. */
    val composers = Composers(context, scope, core, nav)
    /** The bell's list; [Inbox.unread] is how many of it. */
    val inbox = Inbox(context, scope)
    val connected = Connected(this)
    val lookups = Lookups(core, scope)
    val pictures = Pictures(core, scope, Pictures.room(context))
    val pokes = Pokes(this)

    private fun kept() = store.identities { secret, name -> core.identityOf(secret, name).getOrNull() }
    private val _identities = MutableStateFlow(kept())
    /** The person's identities; the first is the one used where none is named. Empty: nobody yet. */
    val identities: StateFlow<List<Own>> = _identities.asStateFlow()

    val notifier = Notifier(this)

    private var kept: List<Kept> by mutableStateOf(store.servers { core.link(it).getOrNull()?.address })

    /** What each identity looks like, as chosen on this phone. */
    val ownPictures = OwnPictures(context.filesDir.resolve("own"), core, scope)

    /** The core could not be started: what it said. */
    var broken: String? by mutableStateOf(null)
        private set

    init {
        Words.load(context.assets)
        Words.use(store.settings.value.language)
        nav.server = store.current?.takeIf { c -> kept.any { it.address == c } } ?: kept.firstOrNull()?.address
        core.onPin = { address, id -> scope.launch { keep(address) { it.copy(pin = id) } } }
        tones.watch()
        broken = core.start(_identities.value, kept, context.cacheDir.resolve("core").path, context.filesDir.path, store.deviceKey())
        // What of the microphone is sent: once now, for the next call, and whenever it is changed.
        scope.launch { store.settings.map { it.gate }.distinctUntilChanged().collect { core.voice.gate(it.mode, it.suppress, it.threshold, it.hold, it.level) } }
        connected.start()
        notifier.start()
        scope.launch {
            // What a server refuses without saying what is said to the person, as on the web.
            core.frames.collect { f ->
                if (f.t == "encrypted" && f.frame.text("e") == "no_device") (f.frame["users"] as? JsonArray).orEmpty().take(5).joinToString(" ") {
                    t("encrypted.noDevice", "name" to (core.server(f.server)?.nameOf((it as? JsonPrimitive)?.contentOrNull ?: "") ?: ""))
                }.let { nav.remark = it }
                if (f.t == "error" && (f.frame.text("ref") == null || core.chat.wasDoneTo(f.frame.text("ref"))) && !f.awaited) {
                    nav.remark = if (f.frame.text("code") == "guest") "core.guest.refused" else f.frame.text("message") ?: f.frame.text("code")
                }
            }
        }
        scope.launch {
            // The name a server goes by is kept for when it cannot be reached.
            core.servers.map { all -> all.mapNotNull { s -> s.info?.let { s.address to it.name } } }.distinctUntilChanged()
                .collect { named -> for ((address, name) in named) if (kept.none { it.address == address && it.name == name }) keep(address) { it.copy(name = name) } }
        }
        scope.launch { keepVolumes() }
    }

    /** What the phone does for a call. */
    val phone = PhoneVoice(context, core, store.settings, scope, remark = { nav.remark = it })

    init {
        scope.launch { core.sounds.failed.collect { nav.remark = "voice.soundboard.failed" } }
        scope.launch { stopUnheard() }
    }

    /** Joins a voice channel, asking for the microphone first; without it one listens. */
    fun joinVoice(server: String, channel: String) {
        // Said before the microphone is asked for; the core would hold it back.
        if (isEncrypted(channel)) nav.remark = "android.encrypted.noCalls" else phone.join(server, channel)
    }

    /** Mutes or unmutes; whoever only listened is asked for the microphone again. */
    fun muteVoice(on: Boolean) = phone.mute(on)

    /** Ends all of it: the call, its sound, the core. A phone ends the whole process; a test has the next app in the same one. */
    fun close() {
        phone.stop()
        connected.stop()
        scope.cancel()
        core.stop()
    }

    private fun keep(address: String, change: (Kept) -> Kept) {
        if (kept.none { it.address == address }) return
        val next = kept.map { if (it.address == address) change(it) else it }
        if (next != kept) {
            kept = next
            store.saveServers(kept)
        }
    }

    /** The server on the screen. */
    fun server(all: List<Server>): Server? = all.firstOrNull { it.address == nav.server }

    // ------------------------------------------------------------- identities

    /** Takes [all] as the identities: made, imported, renamed or removed ones. */
    fun setIdentities(all: List<Own>) {
        // Used all the same where the phone cannot keep it, and said: it is gone with the app.
        if (!store.saveIdentities(all)) nav.remark = "android.identity.notKept"
        _identities.value = all
        core.identities(all)
    }

    /** Tries again to open what is kept (see [Store.unreadable]). */
    fun readIdentities() {
        val all = kept()
        if (all.isEmpty()) return
        _identities.value = all
        core.identities(all)
    }

    /** The identity that goes to a server; none where the one chosen for it did not open. */
    fun goesTo(address: String): Own? = _identities.value.let { all ->
        val who = kept.firstOrNull { it.address == address }?.who
        if (who.isNullOrEmpty()) all.firstOrNull() else all.firstOrNull { it.id == who }
    }

    /** From now on a server is joined as [who], or as the first identity. A call there ends: it was someone else's. */
    fun use(address: String, who: String?) {
        if (kept.none { it.address == address }) return
        keep(address) { it.copy(who = who) }
        if (core.call.value.let { it.on && it.server == address }) core.voice.leave()
        core.add(address, who = who ?: "")
    }

    // ---------------------------------------------------------------- servers

    /** Goes to a server, taking it into the list if it is new. */
    fun join(address: String, invite: String? = null, claim: String? = null, who: String? = null) {
        if (kept.none { it.address == address }) kept = kept + Kept(address)
        if (who != null) kept = kept.map { if (it.address == address) it.copy(who = who) else it }
        store.saveServers(kept)
        core.add(address, invite, claim, who)
        show(address)
    }

    fun leave(address: String) {
        kept = kept.filter { it.address != address }
        store.saveServers(kept)
        core.remove(address)
        composers.forget(address)
        if (nav.server == address) kept.firstOrNull()?.let { show(it.address) } ?: run { nav.server = null }
    }

    /** The person takes the key a server has now for the one it had. */
    fun trust(address: String) {
        keep(address) { it.copy(pin = null) }
        core.retry(address, trust = true)
    }

    fun show(address: String) {
        nav.dms = false
        nav.server = address
        store.current = address
    }

    /**
     * Every server's conversations, with the one last open there if nothing new came into it since.
     * None is opened otherwise: that would mark it read before anyone chose to look.
     */
    fun openDms() {
        if (nav.dms) return
        val (address, channel) = nav.dm ?: ("" to "")
        val server = core.server(address)
        val dm = server?.dm(channel)
        if (dm != null && !server.unread(dm)) show(address) else nav.dm = null
        nav.dms = true
    }

    /** Opens a channel, or a conversation. */
    fun open(address: String, channel: String) {
        val dm = core.server(address)?.dm(channel) != null
        show(address)
        nav.dms = dm
        nav.drawer = Nav.Drawer.NONE
        // A server is come back to at a channel of its own, never at a conversation.
        if (dm) {
            nav.dm = address to channel
            return
        }
        nav.channels = nav.channels + (address to channel)
        store.setLastChannel(address, channel)
        if (isEncrypted(channel)) core.server(address)?.nameOfChannel(channel)?.let { store.setLastName(address, it) }
    }

    /** Makes an encrypted channel, and shows it: whoever makes one has chosen it. Null, or what was said instead. */
    suspend fun makeEncrypted(server: String, name: String): String? {
        var channel: String? = null
        val no = core.encrypted.create(server, name) { channel = it }
        if (no == null) channel?.let {
            store.setLastName(server, name)
            open(server, it)
        }
        return no
    }

    private var asking: Job? = null

    /**
     * Shows the conversation with [user], beginning it if there is none: then it opens once the
     * server says that it is there, and what the server says instead is a remark. Whatever lies
     * over the chat goes when it opens.
     */
    fun openDm(server: String, user: String) {
        asking?.cancel()
        val on = core.server(server) ?: return
        fun show(channel: String) {
            while (nav.sheets.isNotEmpty()) nav.down()
            while (nav.pages.isNotEmpty()) nav.back()
            open(server, channel)
        }
        on.conversationWith(user)?.let { return show(it.channel) }
        if (!on.canReach(user)) return
        asking = scope.launch {
            val there = core.servers.mapNotNull { all -> all.firstOrNull { it.address == server }?.conversationWith(user)?.channel }
            val refused = core.frames.onSubscription { core.ask(server, "dm_open") { put("user", user) } }
                .filter { it.server == server && it.t == "error" && it.frame.text("ref") == null }.map { null }
            val channel = withTimeoutOrNull(10_000) { merge(there, refused).first() ?: "" }
            if (channel == null) nav.remark = "core.conn.noResponse" else if (channel != "") show(channel)
        }
    }

    /** What is being written in a channel: `replyTo`, `edit` and `insert` are for whoever has something to put there. */
    fun compose(server: String, channel: String): Composing =
        composers.of(server, channel).also { if (it.files == null) it.files = staged.of(server, channel) }

    /**
     * The channel on the screen: in the direct messages the conversation open there, or none; else
     * the server's channel opened last, or its first.
     *
     * An encrypted one stays the one on the screen whatever becomes of it: gone, not back yet, or
     * never there. Nothing takes its place until the person picks a channel, or a server could choose
     * the moment in which the line that is being written goes into another one, in the clear
     * (docs/ARCHITECTURE.md, "The Rust core").
     */
    fun channelOf(server: Server): String? {
        if (nav.dms) return nav.dm?.takeIf { it.first == server.address && server.dm(it.second) != null }?.second
        val known = { id: String -> isEncrypted(id) || server.channel(id) != null }
        return nav.channels[server.address]?.takeIf(known)
            ?: store.lastChannel(server.address)?.takeIf(known)
            ?: server.channels.firstOrNull { it.kind == de.schatter.android.core.ChannelKind.TEXT }?.id
    }
}
