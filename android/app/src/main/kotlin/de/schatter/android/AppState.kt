package de.schatter.android

import android.content.Context
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.setValue
import de.schatter.android.core.Core
import de.schatter.android.core.Door
import de.schatter.android.core.Kept
import de.schatter.android.core.NativeDoor
import de.schatter.android.core.Own
import de.schatter.android.core.Server
import de.schatter.android.core.conversationWith
import de.schatter.android.core.mayWriteTo
import de.schatter.android.core.text
import de.schatter.android.platform.KeystoreSeal
import de.schatter.android.platform.Seal
import de.schatter.android.platform.Store
import de.schatter.android.ui.Nav
import de.schatter.android.ui.Words
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.Job
import kotlinx.coroutines.SupervisorJob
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
import kotlinx.serialization.json.put

/** Everything the app holds, made once in [SchatterApp]. Used from the main thread. */
class AppState(val context: Context, door: Door = NativeDoor, seal: Seal = KeystoreSeal()) {
    val scope = CoroutineScope(SupervisorJob() + Dispatchers.Main.immediate)
    val store = Store(context, seal)
    val core = Core(door)
    val nav = Nav()

    private val _identities = MutableStateFlow(store.identities { secret, name -> core.identityOf(secret, name).getOrNull() })
    /** The person's identities; the first is the one used where none is named. Empty: nobody yet. */
    val identities: StateFlow<List<Own>> = _identities.asStateFlow()

    private var kept: List<Kept> = store.servers()

    /** The core could not be started: what it said. */
    var broken: String? by mutableStateOf(null)
        private set

    init {
        Words.load(context.assets)
        Words.use(store.settings.value.language)
        nav.server = store.current?.takeIf { c -> kept.any { it.address == c } } ?: kept.firstOrNull()?.address
        core.onPin = { address, id -> scope.launch { keep(address) { it.copy(pin = id) } } }
        broken = core.start(_identities.value, kept, context.cacheDir.resolve("core").path)
        scope.launch {
            // What a server refuses without saying what is said to the person, as on the web.
            core.frames.collect { f ->
                if (f.t == "error" && f.frame.text("ref") == null) {
                    nav.remark = if (f.frame.text("code") == "guest") "core.guest.refused" else f.frame.text("message") ?: f.frame.text("code")
                }
            }
        }
        scope.launch {
            // The name a server goes by is kept for when it cannot be reached.
            core.servers.map { all -> all.mapNotNull { s -> s.info?.let { s.address to it.name } } }.distinctUntilChanged()
                .collect { named -> for ((address, name) in named) if (kept.none { it.address == address && it.name == name }) keep(address) { it.copy(name = name) } }
        }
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
        store.saveIdentities(all)
        _identities.value = all
        core.identities(all)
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

    /** A server from the rail: a channel of its own rather than the conversation that was open on it. */
    fun showOwn(address: String) {
        val open = nav.channels[address]
        if (open != null && core.server(address)?.dm(open) != null) nav.channels = nav.channels - address
        show(address)
    }

    /** The conversation last open, to come back to. */
    private var lastDm: Pair<String, String>? = null

    /**
     * The conversations of every server, with the one last open unless something new is in it:
     * that would be read before the person chose to look (`openDms` in the web client).
     */
    fun showDms() {
        val (address, channel) = lastDm ?: (null to null)
        val server = address?.let(core::server)
        val dm = channel?.let { server?.dm(it) }
        if (server != null && dm != null && !server.unread(dm)) {
            show(address)
            nav.channels = nav.channels + (address to dm.channel)
        }
        nav.dms = true
    }

    /** Opens a channel, or a conversation. */
    fun open(address: String, channel: String) {
        val dm = core.server(address)?.dm(channel) != null
        show(address)
        nav.dms = dm
        nav.channels = nav.channels + (address to channel)
        nav.drawer = Nav.Drawer.NONE
        // A server is come back to at a channel of its own.
        if (dm) lastDm = address to channel else store.setLastChannel(address, channel)
    }

    private var asking: Job? = null

    /**
     * Shows the conversation with [user], beginning it if there is none: then it opens once the
     * server says that it is there, and what the server says instead is a remark.
     */
    fun openDm(server: String, user: String) {
        asking?.cancel()
        val on = core.server(server) ?: return
        on.conversationWith(user)?.let { return open(server, it.channel) }
        if (!on.mayWriteTo(user)) return
        asking = scope.launch {
            val there = core.servers.mapNotNull { all -> all.firstOrNull { it.address == server }?.conversationWith(user)?.channel }
            val refused = core.frames.onSubscription { core.ask(server, "dm_open") { put("user", user) } }
                .filter { it.server == server && it.t == "error" && it.frame.text("ref") == null }.map { null }
            val channel = withTimeoutOrNull(10_000) { merge(there, refused).first() ?: "" }
            if (channel == null) nav.remark = "core.conn.noResponse" else if (channel != "") open(server, channel)
        }
    }

    /** The channel on the screen of a server: the one opened last, or its first. */
    fun channelOf(server: Server): String? {
        val known = { id: String -> server.channel(id) != null || server.dm(id) != null }
        return nav.channels[server.address]?.takeIf(known)
            ?: store.lastChannel(server.address)?.takeIf(known)
            ?: server.channels.firstOrNull { it.kind == de.schatter.android.core.ChannelKind.TEXT }?.id
    }
}
