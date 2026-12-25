package de.schatter.android.ui.shell

import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.BoxScope
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.ColumnScope
import androidx.compose.foundation.layout.PaddingValues
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.RowScope
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.LazyListScope
import androidx.compose.foundation.lazy.items
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableIntStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.alpha
import androidx.compose.ui.draw.rotate
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.platform.LocalWindowInfo
import androidx.compose.ui.semantics.clearAndSetSemantics
import androidx.compose.ui.semantics.collapse
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.expand
import androidx.compose.ui.semantics.heading
import androidx.compose.ui.semantics.selected
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.style.TextAlign
import androidx.compose.ui.unit.dp
import androidx.lifecycle.compose.collectAsStateWithLifecycle
import de.schatter.android.core.Dm
import de.schatter.android.core.Server
import de.schatter.android.core.block
import de.schatter.android.core.conversations
import de.schatter.android.core.mentions
import de.schatter.android.core.putAway
import de.schatter.android.core.takeDms
import de.schatter.android.core.unread
import de.schatter.android.ui.Nav
import de.schatter.android.ui.Place
import de.schatter.android.ui.app
import de.schatter.android.ui.parts.Avatar
import de.schatter.android.ui.parts.Bar
import de.schatter.android.ui.parts.Button
import de.schatter.android.ui.parts.Count
import de.schatter.android.ui.parts.Dot
import de.schatter.android.ui.parts.Icon
import de.schatter.android.ui.parts.IconButton
import de.schatter.android.ui.parts.Kind
import de.schatter.android.ui.parts.Label
import de.schatter.android.ui.parts.MenuItem
import de.schatter.android.ui.parts.Say
import de.schatter.android.ui.parts.Sheet
import de.schatter.android.ui.parts.Toggle
import de.schatter.android.ui.parts.press
import de.schatter.android.ui.t
import de.schatter.android.ui.theme.*
import de.schatter.android.ui.tn
import java.text.Normalizer
import java.util.Locale

/**
 * The conversations of every server, in place of a server's channels (`dmSection` in
 * client/src/components/Sidebar.svelte): the most recently active first, those put away folded
 * below them. Which server is said once there is more than one with any. Scrolls by itself.
 */
@Composable
fun Conversations(servers: List<Server>) {
    val app = app
    val settings by app.store.settings.collectAsStateWithLifecycle()
    val with = servers.filter { it.dms.isNotEmpty() }
    val names = with.associate { it.address to namesakes(it) }
    // Inside something that scrolls there is no height to fill: then no more than the window's.
    val most = LocalWindowInfo.current.containerDpSize.height
    LazyColumn(Modifier.fillMaxWidth().heightIn(max = most), contentPadding = PaddingValues(start = S2, end = S2, bottom = S4)) {
        if (with.isEmpty()) item { Say(t("sidebar.dm.none"), Modifier.padding(S3), color = look.text2) }
        for (s in with) {
            val several = with.size > 1
            if (several) item("server ${s.address}") {
                Say(s.name, Modifier.padding(start = S3, end = S3, top = S4).alpha(if (s.ready) 1f else 0.45f).semantics { heading() }, SmallStrong, look.text2, lines = 1)
            }
            // Under the title of the drawer the one list there is needs no head, and cannot be folded.
            section(s, false, several, settings.dmsFolded && several, names.getValue(s.address)) {
                app.store.set { it.copy(dmsFolded = !it.dmsFolded) }
            }
            section(s, true, true, settings.archiveFolded, names.getValue(s.address)) {
                app.store.set { it.copy(archiveFolded = !it.archiveFolded) }
            }
        }
    }
}

private fun LazyListScope.section(s: Server, putAway: Boolean, head: Boolean, folded: Boolean, namesakes: Set<String>, onFold: () -> Unit) {
    val list = s.conversations(putAway)
    if (list.isEmpty()) return
    if (head) item("$putAway ${s.address}") { Head(s, putAway, list, folded, onFold) }
    if (!folded) items(list, key = { "${it.channel} ${s.address}" }) { Conversation(s, it, it.peer in namesakes) }
}

/** What is unread in the rows a folded list hides is counted here instead. */
@Composable
private fun Head(s: Server, putAway: Boolean, list: List<Dm>, folded: Boolean, onFold: () -> Unit) = Row(
    Modifier.fillMaxWidth().press(onFold)
        .semantics { if (folded) expand { onFold(); true } else collapse { onFold(); true } }
        .heightIn(min = Touch).padding(horizontal = S3),
    Arrangement.spacedBy(S1), Alignment.CenterVertically,
) {
    Label(if (putAway) t("sidebar.section.archived") else t("sidebar.section.directMessages"))
    Icon("chevron", Modifier.rotate(if (folded) -90f else 0f), 14.dp, look.text3)
    Box(Modifier.weight(1f))
    if (folded) Marks(list.sumOf(s::mentions), list.any(s::unread))
}

@Composable
private fun Marks(mentions: Int, unread: Boolean) {
    val said = if (mentions > 0) tn("sidebar.mentions", mentions) else t("sidebar.unread")
    if (mentions > 0 || unread) Box(Modifier.clearAndSetSemantics { contentDescription = said }) { if (mentions > 0) Count(mentions) else Dot() }
}

@Composable
private fun Conversation(s: Server, dm: Dm, namesake: Boolean) {
    val app = app
    val open = app.nav.dms && app.nav.dm == s.address to dm.channel
    val unread = s.unread(dm)
    Row(
        Modifier.fillMaxWidth().press(
            { app.open(s.address, dm.channel) }, ground = if (open) look.fill else Color.Transparent,
            onLong = { app.nav.up(Place.DmMenu(s.address, dm.channel)) },
        ).semantics { if (open) selected = true }.heightIn(min = 48.dp).padding(horizontal = S3).alpha(if (s.ready) 1f else 0.45f),
        Arrangement.spacedBy(S3), Alignment.CenterVertically,
    ) {
        Avatar(s, dm.peer, 32.dp, faces = faces())
        Name(s, dm.peer, namesake, if (unread) BodyStrong else Body, if (open || unread) look.text else look.text2)
        Marks(s.mentions(dm), unread)
    }
}

@Composable
internal fun faces(): Boolean = app.store.settings.collectAsStateWithLifecycle().value.faces

/** Someone's name, with the start of their key where someone else here is called the same. */
@Composable
internal fun RowScope.Name(s: Server, user: String, namesake: Boolean, style: androidx.compose.ui.text.TextStyle = Body, color: Color = look.text) =
    Row(Modifier.weight(1f), Arrangement.spacedBy(S2), Alignment.CenterVertically) {
        Say(s.nameOf(user), Modifier.weight(1f, fill = false), style, color, lines = 1)
        if (namesake) Say("${user.take(4)}·${user.drop(4).take(4)}", style = Mono, color = look.text3, lines = 1)
    }

/** Names that look the same but for case and spaces are one (`nameKey` in client/src/lib/protocol.ts). */
private fun nameKey(name: String): String {
    val folded = Normalizer.normalize(name, Normalizer.Form.NFKC).uppercase(Locale.ROOT).lowercase(Locale.ROOT)
    val spaced = Normalizer.normalize(folded, Normalizer.Form.NFKC).map { if (it.isWhitespace()) ' ' else it }.joinToString("")
    return spaced.split(' ').filter(String::isNotEmpty).joinToString(" ")
}

/** Whose name someone else bears too, among those who are or were here: anyone may take a name, only the key is theirs. */
@Composable
internal fun namesakes(s: Server): Set<String> = remember(s.members, s.former) {
    (s.former + s.members.mapValues { it.value.name }).entries.groupBy({ nameKey(it.value) }, { it.key })
        .values.filter { it.size > 1 }.flatten().toSet()
}

/** What stands in place of a chat until a conversation is chosen. */
@Composable
fun ColumnScope.NoConversation(servers: List<Server>) {
    val nav = app.nav
    Bar { IconButton("menu", t("sidebar.nav.open"), { nav.drawer = Nav.Drawer.NAV }) }
    Column(Modifier.weight(1f).fillMaxWidth().padding(S6), Arrangement.spacedBy(S4, Alignment.CenterVertically), Alignment.CenterHorizontally) {
        if (servers.any { it.conversations().isNotEmpty() }) Say(t("sidebar.dm.pick"), color = look.text2, align = TextAlign.Center)
        if (servers.any(::canBegin)) Button(t("sidebar.dm.new"), { nav.up(Place.NewDm) }, icon = "plus")
    }
}

/** What one does with a conversation: a long press on its row. */
@Composable
fun BoxScope.DmMenuSheet(server: String, channel: String) {
    val app = app
    val nav = app.nav
    val servers by app.core.servers.collectAsStateWithLifecycle()
    val s = servers.firstOrNull { it.address == server }
    val dm = s?.dm(channel)
    if (dm == null) return LaunchedEffect(Unit) { nav.down() }
    val name = s.nameOf(dm.peer)
    fun does(what: () -> Unit) = { nav.down(); what() }
    Sheet(nav::down, t("people.more", "name" to name), heading = false) {
        Row(Modifier.fillMaxWidth().padding(horizontal = S5).padding(top = S2, bottom = S3), Arrangement.spacedBy(S3), Alignment.CenterVertically) {
            Avatar(s, dm.peer, 40.dp, faces = faces())
            Column(Modifier.weight(1f)) {
                Row { Name(s, dm.peer, dm.peer in namesakes(s), BodyStrong) }
                Say(s.name, style = Small, color = look.text3, lines = 1)
            }
        }
        if (s.has("read") && s.unread(dm)) {
            MenuItem(t("sidebar.channel.markRead"), does { app.core.chat.read(server, channel, dm.lastSeq) }, "check", enabled = s.ready)
        }
        MenuItem(t("people.showCard"), { nav.instead(Place.Person(server, dm.peer)) }, "users")
        if (s.has("notify")) MenuItem(t("sidebar.menu.notifications"), { nav.instead(Place.Notifications(server, channel)) }, "bell")
        if (s.has("archive")) MenuItem(
            if (dm.putAway) t("sidebar.dm.unarchiveShort") else t("sidebar.dm.archiveShort"),
            does { app.core.putAway(server, dm, !dm.putAway) }, if (dm.putAway) "unarchive" else "archive", enabled = s.ready,
        )
        val blocked = dm.peer in s.blocked
        MenuItem(
            if (blocked) t("people.unblock") else t("people.block"),
            does { app.core.block(server, dm.peer, !blocked) }, if (blocked) "check" else "x", danger = !blocked, enabled = s.ready,
        )
        Box(Modifier.heightIn(min = S3))
    }
}

/**
 * Who may write to me on this server, and whom I have blocked there: for a page or a sheet of the
 * settings, which scrolls. What is shown is what the server said, so what it refuses does not look done.
 */
@Composable
fun DmSettings(server: Server) {
    if (!server.has("dm")) return
    val core = app.core
    val names = namesakes(server)
    var shown by remember(server.address) { mutableIntStateOf(20) }
    Column(Modifier.fillMaxWidth(), Arrangement.spacedBy(S2)) {
        Toggle(t("dialogs.notify.dmOpen"), server.dmOpen, { core.takeDms(server.address, it) }, enabled = server.ready)
        Label(t("android.dm.blockedPeople"), Modifier.padding(top = S2).semantics { heading() })
        if (server.blocked.isEmpty()) Say(t("android.dm.nobodyBlocked"), color = look.text2)
        for (user in server.blocked.take(shown)) Row(Modifier.fillMaxWidth(), Arrangement.spacedBy(S3), Alignment.CenterVertically) {
            Avatar(server, user, 32.dp, faces = faces())
            Name(server, user, user in names)
            // In words beside the name it leaves no room for the name in German.
            IconButton("x", t("people.unblock"), { core.block(server.address, user, false) }, enabled = server.ready)
        }
        if (server.blocked.size > shown) Button(t("chat.showMore"), { shown += 100 }, kind = Kind.QUIET)
    }
}

/** That whoever runs the server can read what is written there: shown where a conversation begins. */
@Composable
fun DmNotice(modifier: Modifier = Modifier) = Say(t("chat.dm.notice"), modifier, Small, look.text3)

/**
 * What stands in the way of writing in a conversation, in words, or null (also for a channel).
 * Only someone who is gone cannot be written to at all; the rest is worth saying, and trying again
 * is allowed, as on the web: whom one has blocked still gets what one writes, and why a message was
 * not delivered the server does not tell.
 */
fun dmHindrance(server: Server, channel: String): String? {
    val peer = server.dm(channel)?.peer ?: return null
    val name = server.nameOf(peer)
    val member = server.members[peer]
    return when {
        member == null || member.gone -> t("android.dm.gone", "name" to name)
        peer in server.blocked -> t("android.dm.blocked", "name" to name)
        channel in server.undelivered -> t("android.dm.undelivered", "name" to name)
        else -> null
    }
}
