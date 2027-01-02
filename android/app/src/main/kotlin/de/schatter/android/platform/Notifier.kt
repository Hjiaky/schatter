package de.schatter.android.platform

import android.annotation.SuppressLint
import android.app.NotificationManager
import android.app.PendingIntent
import android.content.BroadcastReceiver
import android.content.Context
import android.content.Intent
import android.os.Bundle
import android.os.SystemClock
import android.util.Log
import androidx.compose.runtime.snapshotFlow
import androidx.compose.ui.graphics.toArgb
import androidx.core.app.NotificationChannelCompat
import androidx.core.app.NotificationCompat
import androidx.core.app.NotificationManagerCompat
import androidx.core.app.Person
import androidx.core.app.RemoteInput
import androidx.core.graphics.drawable.IconCompat
import de.schatter.android.AppState
import de.schatter.android.MainActivity
import de.schatter.android.R
import de.schatter.android.SchatterApp
import de.schatter.android.core.Came
import de.schatter.android.core.ChannelKind
import de.schatter.android.core.Message
import de.schatter.android.core.Server
import de.schatter.android.core.ServerFrame
import de.schatter.android.core.flag
import de.schatter.android.core.isEncrypted
import de.schatter.android.core.long
import de.schatter.android.core.putAway
import de.schatter.android.core.text
import de.schatter.android.ui.Nav
import de.schatter.android.ui.Words
import de.schatter.android.ui.t
import de.schatter.android.ui.theme.Look
import de.schatter.android.ui.theme.Themes
import de.schatter.android.ui.tn
import kotlinx.coroutines.Job
import kotlinx.coroutines.delay
import kotlinx.coroutines.flow.combine
import kotlinx.coroutines.flow.distinctUntilChanged
import kotlinx.coroutines.flow.first
import kotlinx.coroutines.flow.map
import kotlinx.coroutines.flow.merge
import kotlinx.coroutines.flow.onSubscription
import kotlinx.coroutines.launch
import kotlinx.coroutines.withTimeoutOrNull
import kotlinx.serialization.json.JsonObject
import kotlinx.serialization.json.jsonObject

/** Messages shown of a conversation, the newest. */
private const val LINES = 8
/** Characters of a message, as in the web client, and of a name. */
private const val WORDS = 200
private const val NAME = 48
/** Notifications of one server, and of all; Android itself holds fifty of an app and then drops them. */
private const val PER_SERVER = 8
private const val IN_ALL = 24
/** Pokes of one server shown at once, as in the web client. */
private const val POKES = 4
/** Notifications brought up to date in a turn, and how long until the next one: Android drops what comes faster. */
private const val PER_TURN = 4
private const val TURN = 1000L
/** Messages of channels not known yet that are waited with: the channel is told a moment after its first message. */
private const val WAITING = 32
/** Ids remembered, so that a server cannot ring with the same message, or poke, again. */
private const val SEEN = 1000
/** Channels read up on after a gap. */
private const val MISSED = 6

/** What Android's own settings offer to switch, one by one. */
object Channels {
    const val MENTIONS = "mentions"
    const val MESSAGES = "messages"
    const val POKES = "pokes"
    const val STAYING = "staying"

    /** Makes them, or gives them their names in the language there is now. */
    fun make(context: Context) = NotificationManagerCompat.from(context).createNotificationChannelsCompat(
        listOf(
            Triple(MENTIONS, NotificationManager.IMPORTANCE_HIGH, "android.notify.mentions"),
            Triple(MESSAGES, NotificationManager.IMPORTANCE_DEFAULT, "android.notify.messages"),
            Triple(POKES, NotificationManager.IMPORTANCE_HIGH, "android.notify.pokes"),
            Triple(STAYING, NotificationManager.IMPORTANCE_LOW, "android.notify.staying"),
        ).map { (id, importance, name) ->
            NotificationChannelCompat.Builder(id, importance).setName(Words.find(name) ?: name).setShowBadge(id != STAYING).build()
        },
    )
}

/**
 * How often a server may ring, whatever it or its members send: a few times in a row, then once a
 * minute, until the person has looked. What does not ring is still shown.
 */
class Bell(private val few: Int = 10, private val refill: Long = 60_000, private val gap: Long = 5_000) {
    private class Left(var rings: Int, var since: Long)
    private val left = HashMap<String, Left>()

    /** Whether to ring now for a conversation of [server] that rang [last] (null: not yet). */
    fun rings(server: String, last: Long?, now: Long): Boolean {
        if (last != null && now - last < gap) return false
        val of = left.getOrPut(server) { Left(few, now) }
        val back = (now - of.since) / refill
        if (back > 0) {
            of.rings = minOf(few.toLong(), of.rings + back).toInt()
            of.since += back * refill
        }
        if (of.rings == 0) return false
        of.rings--
        return true
    }

    /** The person looked. */
    fun rest() = left.clear()
}

/**
 * Notifications and the bell's list: takes what the servers send, has [newsOf] decide, and shows
 * it. A conversation is one notification, a server's are a group; read here or on another device
 * they go. All of it is a server's text: cut, cleaned, and with an end in number.
 */
class Notifier(private val app: AppState) {
    private val context = app.context
    private val core = app.core
    private val inbox = app.inbox
    private val front get() = app.connected.front.value
    private val settings get() = app.store.settings.value
    private val manager = NotificationManagerCompat.from(context)
    private val bell = Bell()
    private val faces = Faces(core, app.scope) { server -> redo { it.server == server } }

    /** [from] is empty for what the person answered here. [until]: it is an ephemeral message's. */
    private class Line(val id: String, val seq: Long, val from: String, val name: String, val text: String, val at: Long, val until: Long? = null)

    private sealed class Shown(val tag: String, val server: String) {
        /** It is to ring when it is next posted. */
        var ring = false
        var rang: Long? = null
    }

    /** What was written in a channel, or by one person. */
    private class Talk(server: String, val channel: String) : Shown(tagOf(server, channel), server) {
        val lines = ArrayDeque<Line>()
        var ping = false
        /** The channel and its server; null for a conversation, which goes by the other's name. */
        var title: String? = null
    }

    /** A poke or a reaction; [entry] is its place in the bell's list. */
    private class Single(tag: String, server: String, val poke: Boolean, val entry: String, val channel: String, val message: String, val from: String, val title: String, val text: String, val at: Long) :
        Shown(tag, server)

    /** What is in the shade, the newest last. */
    private val shown = LinkedHashMap<String, Shown>()
    private val dirty = LinkedHashSet<String>()
    private var posting: Job? = null
    /** Notifications of each server when its group was last told. */
    private val groups = HashMap<String, Int>()

    /** The newest message that came, by server and channel; what the core says of a conversation is older. */
    private val newest = HashMap<String, HashMap<String, Long>>()
    private val seen = LinkedHashSet<String>()
    private var waiting = 0
    private var before: Map<String, Server> = emptyMap()
    private val missed = HashMap<String, Job>()
    /** Encrypted channels read up on since their server came back: each can be only once it has caught up. */
    private val caughtUp = HashMap<String, MutableSet<String>>()

    // --------------------------------------------------------------- running

    /** Once the core has the servers that were kept: whatever belongs to none of them is let go. */
    fun start() {
        adopt()
        app.scope.launch { snapshotFlow { Words.language }.collect { Channels.make(context) } }
        app.scope.launch { core.came.collect(::came) }
        app.scope.launch { core.frames.collect(::frame) }
        app.scope.launch { core.servers.collect(::servers) }
        app.scope.launch {
            combine(app.connected.front, core.servers, snapshotFlow(::place)) { _, _, _ -> viewing() }.distinctUntilChanged().collect { at ->
                if (at == null) return@collect
                inbox.channelRead(at.first, at.second)
                drop(tagOf(at.first, at.second))
            }
        }
        app.scope.launch {
            app.connected.front.collect { now ->
                if (!now) return@collect
                bell.rest()
                // Pokes are shown in the app, and stand behind the bell.
                drop { it is Single && it.poke }
            }
        }
        app.scope.launch {
            app.store.settings.map { listOf(it.notifications, it.notifyPreview, it.faces) }.distinctUntilChanged().collect { (on) ->
                if (on) redo { true } else drop { true }
            }
        }
    }

    private fun place(): List<Any?> = app.nav.run { listOf(server, channels, drawer, pages.isEmpty() && sheets.isEmpty()) }

    /** Server and channel whose chat is what the person looks at now. */
    private fun viewing(): Pair<String, String>? {
        val nav = app.nav
        if (!front || nav.pages.isNotEmpty() || nav.sheets.isNotEmpty() || nav.drawer != Nav.Drawer.NONE) return null
        val server = nav.server?.let(core::server)?.takeIf { it.info != null } ?: return null
        val channel = app.channelOf(server) ?: return null
        // A voice channel shows who is in it; that its chat is read, the chat says when it is open.
        return if (server.channel(channel)?.kind == ChannelKind.VOICE) null else server.address to channel
    }

    private fun views(server: Server, channel: String) =
        viewing() == server.address to channel && server.logs[channel]?.moreAfter != true

    /** Notifications are wanted, nothing is to disturb now, the app is not in front, and Android lets us. */
    internal val telling get() = settings.notifications && !settings.dnd && !front && manager.areNotificationsEnabled()

    private fun once(id: String): Boolean {
        if (!seen.add(id)) return false
        if (seen.size > SEEN) seen.remove(seen.first())
        return true
    }

    private fun newest(server: Server, channel: String): Long =
        maxOf(newest[server.address]?.get(channel) ?: 0, server.channel(channel)?.lastSeq ?: server.dm(channel)?.lastSeq ?: 0)

    // ------------------------------------------------------------- what comes

    private fun came(c: Came) = came(c.server, c.message, patient = true)

    private fun came(address: String, m: Message, patient: Boolean) {
        val server = core.server(address) ?: return
        if (!server.hasChat(m.channel)) {
            // The first message of a conversation overtakes the word that there is one.
            if (!patient || waiting >= WAITING) return
            waiting++
            app.scope.launch {
                withTimeoutOrNull(1000) { core.servers.first { all -> all.any { it.address == address && it.hasChat(m.channel) } } }
                waiting--
                came(address, m, patient = false)
            }
            return
        }
        newest.getOrPut(address, ::HashMap).merge(m.channel, m.seq, ::maxOf)
        if (m.author == server.me?.id) return note(server, m)
        val news = server.newsOf(m, views(server, m.channel)) ?: return
        if (!once("$address ${m.id}")) return
        val now = System.currentTimeMillis()
        if (news.list) {
            val kind = if (server.dm(m.channel) != null) InboxKind.DM else InboxKind.MENTION
            inbox.add(InboxEntry(kind, address, m.channel, m.id, m.author, text = server.wordsOf(m, SNIPPET_MAX), at = now))
        }
        if (!news.tell || !telling) return
        say(server, m.channel, Line(m.id, m.seq, m.author, name(server, m.author), server.wordsOf(m, WORDS), m.at.coerceIn(0, now)), news.ping)
    }

    private fun note(server: Server, m: Message) {
        if (m.verified && inbox.mine(server.address, m.id) == null) inbox.noteMine(server.address, Mine(m.id, m.channel, server.wordsOf(m, SNIPPET_MAX)))
    }

    private fun frame(f: ServerFrame) {
        val server = core.server(f.server) ?: return
        when (f.t) {
            "read" -> {
                val channel = f.frame.text("channel") ?: return
                val seq = f.frame.long("seq") ?: return
                if (server.hasChat(channel) && seq >= newest(server, channel)) inbox.channelRead(server.address, channel)
                readUpTo(server.address, channel, seq)
            }
            // Signed by whoever deletes; one that nobody signed takes nothing back.
            "deleted" -> if (f.frame.flag("verified")) gone(server, f.frame.text("id") ?: return)
            "purged" -> {
                val user = f.frame.text("user") ?: return
                val since = f.frame.long("since_seq") ?: return
                without { t, line -> t.server == server.address && server.dm(t.channel) == null && line.from == user && line.seq > since }
            }
            "reaction" -> reaction(server, f.frame)
            "poke" -> poke(server, f.frame)
            "eph" -> ephemeral(server, f.frame["e"] as? JsonObject ?: return)
        }
    }

    private fun gone(server: Server, id: String) {
        inbox.gone(server.address, id)
        without { t, line -> t.server == server.address && line.id == id }
        drop { it is Single && it.server == server.address && it.message == id }
    }

    /** Someone gave a reaction to a message of ours, or took one back; signed, the core saw to that. */
    private fun reaction(server: Server, f: JsonObject) {
        val (channel, id, user, emoji) = listOf("channel", "id", "user", "emoji").map { f.text(it) ?: return }
        val me = server.me?.id ?: return
        if (user == me || user in server.blocked || !server.hasChat(channel)) return
        // Ours, and quoted, only as we signed it: from the log, or from what is remembered of it.
        val log = server.logs[channel]?.messages?.firstOrNull { it.id == id && it.verified }
        val mine = inbox.mine(server.address, id)?.takeIf { it.channel == channel }
        if (if (log != null) log.author != me else mine == null) return
        val text = log?.let { server.wordsOf(it, SNIPPET_MAX) } ?: mine?.text ?: ""
        val key = InboxEntry.reactionKey(server.address, id, user, emoji)
        if (!f.flag("on")) {
            inbox.takeBack(server.address, id, user, emoji)
            return drop { it is Single && it.entry == key }
        }
        if (server.notifyLevel(channel) == "none") return
        val viewed = views(server, channel)
        val now = System.currentTimeMillis()
        inbox.add(InboxEntry(InboxKind.REACTION, server.address, channel, id, user, emoji, text, now, read = viewed))
        if (viewed || !settings.notifyReactions || !telling) return
        val title = t("chat.inbox.reactionNotify", "name" to name(server, user), "emoji" to clean(emoji, 16), "where" to where(server, channel))
        single(Single("reaction ${server.address} $id", server.address, false, key, channel, id, user, title, text, now))
    }

    private fun poke(server: Server, f: JsonObject) {
        val from = f.text("from") ?: return
        val id = f.text("id") ?: return
        if (server.me == null || from in server.blocked || !once("${server.address} poke $id")) return
        val now = System.currentTimeMillis()
        val entry = InboxEntry(InboxKind.POKE, server.address, "", id, from, text = f.text("text") ?: "", at = now)
        inbox.add(entry)
        if (!telling) return
        val title = t("people.poke.title", "name" to name(server, from), "server" to clean(server.name, NAME))
        // One for each person: poked again, it is the same one again.
        single(Single("poke ${server.address} $from", server.address, true, entry.key, "", "", from, title, clean(entry.text, 100).ifEmpty { t("people.poke.noText") }, now))
    }

    /** Never with what it says: a notification outlives the message, which is what this one must not do. */
    private fun ephemeral(server: Server, e: JsonObject) {
        val (channel, id, author) = listOf("channel", "id", "author").map { e.text(it) ?: return }
        val me = server.me?.id ?: return
        // From someone we have no conversation with yet: it is ours if its id says so.
        val dm = server.dm(channel) != null || server.info?.let { dmChannelId(it.id, me, author) } == channel
        if (author == me || author in server.blocked || !(dm || server.hasChat(channel)) || views(server, channel)) return
        val level = if (dm) server.prefs[channel] else server.notifyLevel(channel)
        if (level == "none" || (level == "mentions" && !dm) || !telling || !once("${server.address} $id")) return
        val now = System.currentTimeMillis()
        val until = now + (e.long("ttl") ?: 0).coerceIn(10, 86_400) * 1000
        say(server, channel, Line(id, 0, author, name(server, author), t("core.notify.ephemeral"), now, until), ping = dm)
        app.scope.launch {
            delay(until - now)
            without { t, line -> t.server == server.address && line.id == id }
        }
    }

    /** What the state of the servers says: who one is there, what is one's own, what was read elsewhere, what is no longer there. */
    private fun servers(all: List<Server>) {
        val old = before
        before = all.associateBy(Server::address)
        if (before.keys != old.keys) {
            inbox.keepOnly(before.keys)
            drop { it.server !in before }
            newest.keys.retainAll(before.keys)
            caughtUp.keys.retainAll(before.keys)
            missed.keys.filter { it !in before }.forEach { missed.remove(it)?.cancel() }
        }
        for (server in all) {
            val was = old[server.address]
            if (was === server) continue
            val me = server.me?.id
            if (me != null && was?.me?.id != me) {
                if (was?.me != null) drop { it.server == server.address }
                inbox.meantFor(server.address, me)
            }
            for ((channel, log) in server.logs) if (was?.logs?.get(channel) !== log) for (m in log.messages) if (m.author == me) note(server, m)
            if (!server.ready || (was?.ready == true && was.channels === server.channels && was.dms === server.dms)) continue
            for (talk in shown.values.filterIsInstance<Talk>().filter { it.server == server.address }) {
                if (!server.hasChat(talk.channel) && talk.lines.any { it.until == null }) drop(talk.tag)
                else server.readSeq(talk.channel)?.let { readUpTo(server.address, talk.channel, it) }
            }
            for (channel in inbox.entries.filter { !it.read && it.base == server.address && it.channel.isNotEmpty() }.map { it.channel }.distinct()) {
                val read = server.readSeq(channel) ?: continue
                if (read >= newest(server, channel)) inbox.channelRead(server.address, channel)
            }
            if (was?.ready != true) caughtUp.remove(server.address)
            if (was?.ready != true && !front) missed(server)
            if (!front) missedSealed(server)
        }
    }

    private fun Server.readSeq(channel: String) = channel(channel)?.readSeq ?: dm(channel)?.readSeq

    /**
     * Connected after a gap, with nobody looking: what was said meanwhile was never sent to this
     * phone, and unlike a page that is open on a desk, a phone has such gaps all the time. So the
     * newest messages of what is unread are read, and go the way of those that come: checked, and
     * decided on by the same rules.
     */
    private fun missed(server: Server) {
        val address = server.address
        missed.remove(address)?.cancel()
        if (!telling) return
        val unread = (server.dms.filter { !it.putAway }.map { Triple(it.channel, it.readSeq ?: 0, it.lastSeq) } +
            server.channels.filter { !isEncrypted(it.id) }.filter { it.mentions > 0 || server.notifyLevel(it.id) == "all" }.mapNotNull { c -> c.readSeq?.let { Triple(c.id, it, c.lastSeq) } })
            .filter { (channel, read, last) -> server.hasChat(channel) && server.notifyLevel(channel) != "none" && last > maxOf(read, newest[address]?.get(channel) ?: 0) }
            .take(MISSED)
        if (unread.isEmpty()) return
        missed[address] = app.scope.launch { readUp(address, unread.map { it.first to it.second }) }
    }

    /**
     * The same for encrypted channels, one by one as they have caught up. Whom a message there calls the
     * core finds out for itself, which takes a moment longer.
     */
    private fun missedSealed(server: Server) {
        if (!server.ready || !telling) return
        val address = server.address
        val done = caughtUp.getOrPut(address, ::HashSet)
        val now = server.channels.filter { c ->
            val level = server.notifyLevel(c.id)
            val read = c.readSeq
            isEncrypted(c.id) && c.id !in done && server.encrypted(c.id)?.access?.open == true && read != null &&
                (level == "all" || (level == "mentions" && c.mentions > 0)) && c.lastSeq > maxOf(read, newest[address]?.get(c.id) ?: 0)
        }.take(MISSED - done.size)
        if (now.isEmpty()) return
        done += now.map { it.id }
        app.scope.launch { readUp(address, now.map { it.id to (it.readSeq ?: 0) }) }
    }

    /** Has the newest messages of channels after where each was read go the way of those that come. */
    private suspend fun readUp(address: String, unread: List<Pair<String, Long>>) {
        for ((channel, read) in unread) {
            val from = maxOf(read, newest[address]?.get(channel) ?: 0)
            core.chat.open(address, channel)
            val log = withTimeoutOrNull(10_000) {
                core.servers.map { all -> all.firstOrNull { it.address == address }?.logs?.get(channel) }
                    .first { it != null && it.loaded && (it.messages.lastOrNull()?.seq ?: 0) > from }
            }
            // Not the one on the screen by now, which goes on wanting it.
            if (app.nav.server != address || core.server(address)?.let(app::channelOf) != channel) core.chat.close(address, channel)
            log?.messages?.filter { it.seq > from }?.takeLast(LINES)?.forEach { came(address, it, patient = false) }
        }
    }

    // ---------------------------------------------------------------- showing

    private fun name(server: Server?, user: String) = clean(server?.nameOf(user) ?: user.take(8), NAME).ifEmpty { user.take(8) }

    private fun where(server: Server, channel: String): String {
        val name = clean(server.name, NAME)
        return server.channel(channel)?.let { t("core.notify.inChannel", "channel" to clean(it.name, NAME), "server" to name) } ?: t("core.notify.inDm", "server" to name)
    }

    private fun say(server: Server, channel: String, line: Line, ping: Boolean) {
        val talk = shown.remove(tagOf(server.address, channel)) as? Talk ?: Talk(server.address, channel)
        talk.lines += line
        while (talk.lines.size > LINES) talk.lines.removeFirst()
        talk.ping = talk.ping || ping
        talk.title = server.channel(channel)?.let { where(server, channel) }
        put(talk)
    }

    private fun single(it: Single) {
        it.rang = shown.remove(it.tag)?.rang
        if (it.poke) shown.values.filter { s -> s is Single && s.poke && s.server == it.server }.dropLast(POKES - 1).forEach { s -> drop(s.tag) }
        put(it)
    }

    /** On top of what is shown, ringing if it may; what is too much then goes, from the server that has the most. */
    private fun put(it: Shown) {
        shown[it.tag] = it
        val now = SystemClock.elapsedRealtime()
        if (bell.rings(it.server, it.rang, now)) {
            it.ring = true
            it.rang = now
        }
        val counts = shown.values.groupingBy(Shown::server).eachCount()
        val most = if ((counts[it.server] ?: 0) > PER_SERVER) it.server else counts.maxBy { c -> c.value }.key
        if (shown.size > IN_ALL || (counts[it.server] ?: 0) > PER_SERVER) shown.values.firstOrNull { s -> s.server == most }?.let { s -> drop(s.tag) }
        dirty += it.tag
        post()
    }

    /** Brings notifications up to date without a sound. */
    private fun redo(which: (Shown) -> Boolean) {
        // Not while its server is not back yet: it would only lose the names in it.
        dirty += shown.values.filter { which(it) && core.server(it.server)?.info != null }.map(Shown::tag)
        post()
    }

    private fun post() {
        if (posting?.isActive == true || dirty.isEmpty()) return
        posting = app.scope.launch {
            while (dirty.isNotEmpty()) {
                val turn = dirty.take(PER_TURN).mapNotNull(shown::get)
                dirty -= dirty.take(PER_TURN).toSet()
                for (it in turn) {
                    notify(it.tag, if (it is Talk) build(it) else build(it as Single))
                    it.ring = false
                }
                turn.map(Shown::server).distinct().forEach(::group)
                delay(TURN)
            }
        }
    }

    @SuppressLint("MissingPermission")
    private fun notify(tag: String, it: NotificationCompat.Builder) {
        if (!manager.areNotificationsEnabled()) return
        try {
            manager.notify(tag, ID, it.build())
        } catch (e: RuntimeException) {
            // Taken away in this very moment, or more than Android takes at once.
            Log.w("schatter", "a notification was not taken", e)
        }
    }

    /** What the notifications of a server hang under; it goes with the last of them. */
    private fun group(server: String) {
        // Those not posted yet count too: taking the group away would take what hangs under it along.
        val n = shown.values.count { it.server == server }
        if (n == (groups[server] ?: 0)) return
        if (n == 0) {
            groups -= server
            return manager.cancel("$GROUP $server", ID)
        }
        groups[server] = n
        notify(
            "$GROUP $server",
            base(Channels.MESSAGES, server, false).setGroupSummary(true).setSubText(clean(core.server(server)?.name ?: "", NAME))
                .setContentTitle(tn("android.notify.group", n)).setAutoCancel(false),
        )
    }

    private fun drop(tag: String) {
        val it = shown.remove(tag) ?: return
        dirty -= tag
        manager.cancel(tag, ID)
        group(it.server)
    }

    private fun drop(which: (Shown) -> Boolean) = shown.values.filter(which).forEach { drop(it.tag) }

    /** Takes lines out of conversations; one without any goes. */
    private fun without(which: (Talk, Line) -> Boolean) {
        for (talk in shown.values.filterIsInstance<Talk>()) {
            if (!talk.lines.removeAll { which(talk, it) }) continue
            if (talk.lines.isEmpty()) drop(talk.tag) else redo { it === talk }
        }
    }

    private fun readUpTo(server: String, channel: String, seq: Long) = without { t, line -> t.server == server && t.channel == channel && line.seq in 1..seq }

    private fun base(channel: String, server: String, ring: Boolean) = NotificationCompat.Builder(context, channel)
        .setSmallIcon(R.drawable.ic_notify)
        .setColor(Look(Themes.firstOrNull { it.id == settings.theme } ?: Themes.first(), settings.accent).accent.toArgb())
        .setCategory(NotificationCompat.CATEGORY_MESSAGE)
        .setGroup(server).setGroupAlertBehavior(NotificationCompat.GROUP_ALERT_CHILDREN)
        .setAutoCancel(true)
        .setSilent(!ring)
        .setAllowSystemGeneratedContextualActions(false)
        // A lock screen that is told to hide what is private shows that there is something, and nothing else.
        .setVisibility(NotificationCompat.VISIBILITY_PRIVATE)
        .setPublicVersion(
            NotificationCompat.Builder(context, channel).setSmallIcon(R.drawable.ic_notify)
                .setContentTitle(context.getString(R.string.app_name)).setContentText(t("core.notify.newMessage")).build(),
        )

    private fun person(server: Server?, user: String, name: String) = Person.Builder()
        .setKey("${server?.address} $user").setName(name).setBot(server?.isBot(user) == true)
        .setIcon(IconCompat.createWithBitmap(faces.of(server, user, settings.faces))).build()

    private fun build(it: Talk): NotificationCompat.Builder {
        val server = core.server(it.server)
        val me = server?.me?.id ?: ""
        val style = NotificationCompat.MessagingStyle(person(server, me, name(server, me).ifEmpty { "…" }))
        style.setConversationTitle(it.title).isGroupConversation = it.title != null
        for (line in it.lines) {
            val mine = line.from.isEmpty()
            // Of an ephemeral message the line says nothing to begin with.
            val text = if (settings.notifyPreview || line.until != null || mine) line.text.ifEmpty { t("core.notify.newMessage") } else t("core.notify.newMessage")
            val name = if (server?.members?.containsKey(line.from) == true) name(server, line.from) else line.name.ifEmpty { "…" }
            style.addMessage(text, line.at, if (mine) null else person(server, line.from, name))
        }
        val last = it.lines.last()
        val out = base(if (it.ping) Channels.MENTIONS else Channels.MESSAGES, it.server, it.ring)
            .setStyle(style).setWhen(last.at).setShowWhen(true).setNumber(it.lines.size)
            .setContentIntent(opening(it.server, it.channel))
            .setDeleteIntent(act(NotifyActions.GONE, it))
            .addExtras(Bundle().apply {
                putString(SERVER, it.server)
                putString(CHANNEL, it.channel)
                putBoolean(PING, it.ping)
                putStringArray(IDS, it.lines.map(Line::id).toTypedArray())
                putLongArray(SEQS, it.lines.map(Line::seq).toLongArray())
                putStringArray(FROM, it.lines.map(Line::from).toTypedArray())
            })
        if (server != null && it.title == null) out.setSubText(clean(server.name, NAME))
        it.lines.maxOf { line -> line.until ?: Long.MAX_VALUE }.takeIf { until -> until != Long.MAX_VALUE }
            ?.let { until -> out.setTimeoutAfter((until - System.currentTimeMillis()).coerceAtLeast(1)) }
        // Written into the channel for good: no answer to a message that is not kept.
        if (last.until == null) {
            if (server?.can("send", it.channel) != false) out.addAction(
                NotificationCompat.Action.Builder(R.drawable.ic_notify, t("chat.reply"), act(NotifyActions.REPLY, it))
                    .addRemoteInput(RemoteInput.Builder(NotifyActions.TEXT).setLabel(t("chat.reply")).build())
                    .setSemanticAction(NotificationCompat.Action.SEMANTIC_ACTION_REPLY)
                    .setShowsUserInterface(false).setAllowGeneratedReplies(false)
                    // It is signed with the person's name: not by whoever finds the phone.
                    .setAuthenticationRequired(true).build(),
            )
            out.addAction(
                NotificationCompat.Action.Builder(R.drawable.ic_notify, t("sidebar.channel.markRead"), act(NotifyActions.READ, it))
                    .setSemanticAction(NotificationCompat.Action.SEMANTIC_ACTION_MARK_AS_READ)
                    .setShowsUserInterface(false).setAuthenticationRequired(true).build(),
            )
        }
        return out
    }

    private fun build(it: Single) = base(if (it.poke) Channels.POKES else Channels.MESSAGES, it.server, it.ring)
        .setContentTitle(it.title)
        .setContentText(if (settings.notifyPreview) it.text else "")
        .setLargeIcon(faces.of(core.server(it.server), it.from, settings.faces))
        .setWhen(it.at).setShowWhen(true)
        .setContentIntent(opening(it.server, it.channel.ifEmpty { null }, it.message.ifEmpty { null }))
        .setDeleteIntent(act(NotifyActions.GONE, it))
        .addExtras(Bundle().apply {
            putString(SERVER, it.server)
            putString(CHANNEL, it.channel)
            putString(ENTRY, it.entry)
            putBoolean(POKE, it.poke)
            putStringArray(FROM, arrayOf(it.from))
        })

    /** What this app left in the shade when it was last ended is its own again, so that it can still be answered and taken away. */
    private fun adopt() {
        val active = try {
            manager.activeNotifications
        } catch (_: RuntimeException) {
            emptyList()
        }
        for (n in active) {
            val tag = n.tag ?: continue
            if (n.id != ID) continue
            val x = n.notification.extras
            val server = x.getString(SERVER)
            val style = NotificationCompat.MessagingStyle.extractMessagingStyleFromNotification(n.notification)
            val lines = style?.messages.orEmpty()
            val ids = x.getStringArray(IDS).orEmpty()
            val seqs = x.getLongArray(SEQS) ?: LongArray(0)
            val from = x.getStringArray(FROM).orEmpty()
            val whole = lines.isNotEmpty() && ids.size == lines.size && seqs.size == lines.size && from.size == lines.size
            when {
                tag.startsWith("$GROUP ") -> groups[tag.removePrefix("$GROUP ")] = -1
                server == null -> manager.cancel(tag, ID)
                whole -> shown[tag] = Talk(server, x.getString(CHANNEL) ?: "").apply {
                    ping = x.getBoolean(PING)
                    title = style?.conversationTitle?.toString()
                    // An ephemeral message's line has no number, and went from the core with the process.
                    lines.forEachIndexed { i, m -> if (seqs[i] > 0) this.lines += Line(ids[i], seqs[i], from[i], m.person?.name?.toString() ?: "", m.text?.toString() ?: "", m.timestamp) }
                }.takeIf { it.lines.isNotEmpty() } ?: continue
                style == null -> shown[tag] = Single(
                    tag, server, x.getBoolean(POKE), x.getString(ENTRY) ?: "", x.getString(CHANNEL) ?: "", tag.substringAfterLast(' ').takeIf { !x.getBoolean(POKE) } ?: "",
                    from.firstOrNull() ?: "", x.getCharSequence(NotificationCompat.EXTRA_TITLE)?.toString() ?: "", x.getCharSequence(NotificationCompat.EXTRA_TEXT)?.toString() ?: "", n.notification.`when`,
                )
                else -> manager.cancel(tag, ID)
            }
        }
        groups.keys.toList().forEach(::group)
    }

    // ----------------------------------------------------------- what is pressed

    private fun opening(server: String, channel: String?, message: String? = null): PendingIntent = PendingIntent.getActivity(
        // The action tells one from another: what is extra does not.
        context, 0,
        Intent(context, MainActivity::class.java).setAction("open $server $channel $message").addFlags(Intent.FLAG_ACTIVITY_NEW_TASK)
            .putExtra(MainActivity.EXTRA_SERVER, server).putExtra(MainActivity.EXTRA_CHANNEL, channel).putExtra(MainActivity.EXTRA_MESSAGE, message),
        PendingIntent.FLAG_UPDATE_CURRENT or PendingIntent.FLAG_IMMUTABLE,
    )

    private fun act(what: String, it: Shown): PendingIntent = PendingIntent.getBroadcast(
        context, 0,
        Intent(context, NotifyActions::class.java).setAction("$what ${it.tag}").putExtra(WHAT, what).putExtra(TAG, it.tag)
            .putExtra(SERVER, it.server).putExtra(CHANNEL, (it as? Talk)?.channel),
        // What someone types is put into the one for a reply; it goes to this app and nowhere else.
        PendingIntent.FLAG_UPDATE_CURRENT or if (what == NotifyActions.REPLY) PendingIntent.FLAG_MUTABLE else PendingIntent.FLAG_IMMUTABLE,
    )

    /** Swiped away: seen, which is not read; what comes next starts anew. */
    fun swiped(tag: String) = drop(tag)

    /** To a server, a channel and a message in it, as far as they are there. */
    fun open(server: String, channel: String?, message: String? = null) {
        if (core.server(server) == null) return
        app.nav.apply {
            while (sheets.isNotEmpty()) down()
            while (pages.isNotEmpty()) back()
        }
        if (channel == null) return app.show(server)
        val known = core.server(server)?.hasChat(channel) == true
        app.open(server, channel)
        fun there() = app.nav.server == server && if (app.nav.dms) app.nav.dm == server to channel else app.nav.channels[server] == channel
        if (!known || message != null) app.scope.launch {
            // The app may have been started by this very tap, and know no channels yet.
            val states = core.servers.map { all -> all.firstOrNull { it.address == server } }
            if (withTimeoutOrNull(20_000) { states.first { it?.ready == true } }?.hasChat(channel) != true || !there()) return@launch
            if (!known) app.open(server, channel)
            // It scrolls there and lights up, whether the list has the message already or not.
            if (message != null) core.chat.around(server, channel, message)
        }
    }

    /** An entry of the bell's list was opened: to its place, and it is read. */
    fun open(e: InboxEntry) {
        inbox.markRead(e.key)
        drop { it is Single && it.entry == e.key }
        open(e.base, e.channel.ifEmpty { null }, e.msg.takeIf { e.kind != InboxKind.POKE })
    }

    /** Every entry read, and the channels in which something was said to us too, as if each had been opened. */
    fun readAll() {
        inbox.entries.filter { !it.read && (it.kind == InboxKind.MENTION || it.kind == InboxKind.DM) }
            .map { it.base to it.channel }.distinct().forEach { (server, channel) -> core.server(server)?.let { markRead(it, channel) } }
        inbox.markAllRead()
        drop { it is Single }
    }

    fun clear() {
        inbox.clear()
        drop { it is Single }
    }

    private fun markRead(server: Server, channel: String) {
        if (server.has("read") && server.hasChat(channel)) core.chat.read(server.address, channel, newest(server, channel))
        inbox.channelRead(server.address, channel)
        drop(tagOf(server.address, channel))
    }

    /** The server once it is there, and [channel], if it is an encrypted one, can be written in at once. */
    private suspend fun ready(address: String, channel: String): Server? =
        withTimeoutOrNull(6_000) {
            core.servers.map { all -> all.firstOrNull { it.address == address } }
                .first { it?.ready == true && (!isEncrypted(channel) || (it.can("send", channel) && it.encrypted(channel)?.access?.open == true)) }
        }

    /** "Mark as read" was pressed; the app may only just have been started by it. */
    suspend fun markRead(address: String, channel: String) {
        drop(tagOf(address, channel))
        ready(address, channel)?.let { markRead(it, channel) }
    }

    /**
     * Sends what was written into the notification. It stands there while it is on its way; once
     * the server has it, the conversation counts as read and goes, and if not, it says so.
     */
    suspend fun reply(address: String, channel: String, text: String) {
        val tag = tagOf(address, channel)
        fun line(text: String) = Line("", 0, "", "", text, System.currentTimeMillis())
        val talk = shown[tag] as? Talk
        val mine = line(clean(text, WORDS))
        // Also what ends the field's waiting, which Android would turn on for ever.
        if (talk != null) {
            talk.lines += mine
            while (talk.lines.size > LINES) talk.lines.removeFirst()
            notify(tag, build(talk))
        }
        // An encrypted channel that is gone, or has no key now, takes nothing: it is said, and goes nowhere else.
        val server = ready(address, channel)
        var id = ""
        val sent = server != null && withTimeoutOrNull(10_000) {
            merge(
                // Listened to first, so that no refusal is missed.
                core.frames.map { if (it.server == address && it.t == "error" && it.frame.text("ref") == id) null else false },
                core.came.onSubscription { id = core.chat.say(address, channel, text) }.map { it.server == address && it.message.id == id },
            ).first { it != false }
        } == true
        if (sent) return markRead(core.server(address) ?: return, channel)
        val still = shown[tag] as? Talk ?: Talk(address, channel).also { shown[tag] = it }
        still.lines.remove(mine)
        still.lines += line(t("android.notify.notSent", "text" to mine.text))
        still.ring = true
        dirty += tag
        post()
    }

    companion object {
        /** The number of all of them; the tag tells them apart. */
        const val ID = 1
        private const val GROUP = "server"
        internal fun tagOf(server: String, channel: String) = "talk $server $channel"

        internal const val WHAT = "what"
        internal const val TAG = "tag"
        internal const val SERVER = "schatter.server"
        internal const val CHANNEL = "schatter.channel"
        private const val PING = "schatter.ping"
        private const val POKE = "schatter.poke"
        private const val ENTRY = "schatter.entry"
        private const val IDS = "schatter.ids"
        private const val SEQS = "schatter.seqs"
        private const val FROM = "schatter.from"
    }
}

/** What is pressed on a notification without opening the app. */
class NotifyActions : BroadcastReceiver() {
    override fun onReceive(context: Context, intent: Intent) {
        val app = (context.applicationContext as? SchatterApp)?.state ?: return
        if (intent.action == STOP) return app.store.set { it.copy(stayConnected = false) }
        val server = intent.getStringExtra(Notifier.SERVER) ?: return
        val channel = intent.getStringExtra(Notifier.CHANNEL)
        when (intent.getStringExtra(Notifier.WHAT)) {
            GONE -> app.notifier.swiped(intent.getStringExtra(Notifier.TAG) ?: return)
            READ -> later(app) { app.notifier.markRead(server, channel ?: return@later) }
            REPLY -> {
                val text = RemoteInput.getResultsFromIntent(intent)?.getCharSequence(TEXT)?.toString()?.trim().orEmpty()
                if (text.isNotEmpty() && channel != null) later(app) { app.notifier.reply(server, channel, text) }
            }
        }
    }

    /** Keeps the app awake until it is done, for as long as Android gives a receiver. */
    private fun later(app: AppState, what: suspend () -> Unit) {
        val pending = goAsync()
        app.scope.launch {
            val work = launch { what() }
            withTimeoutOrNull(9_000) { work.join() }
            pending?.finish()
        }
    }

    companion object {
        const val STOP = "schatter.stop"
        const val REPLY = "reply"
        const val READ = "read"
        const val GONE = "gone"
        const val TEXT = "text"
    }
}
