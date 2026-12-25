package de.schatter.android.ui.chat

import androidx.compose.foundation.background
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.BoxScope
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.ColumnScope
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.RowScope
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.text.selection.SelectionContainer
import androidx.compose.runtime.Composable
import androidx.compose.runtime.DisposableEffect
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.semantics.LiveRegionMode
import androidx.compose.ui.semantics.liveRegion
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.unit.dp
import de.schatter.android.core.Channel
import de.schatter.android.core.ChannelKind
import de.schatter.android.core.Dm
import de.schatter.android.core.Log
import de.schatter.android.core.Server
import de.schatter.android.core.Status
import de.schatter.android.ui.Nav
import de.schatter.android.ui.Place
import de.schatter.android.ui.app
import de.schatter.android.ui.parts.Avatar
import de.schatter.android.ui.parts.Bar
import de.schatter.android.ui.parts.Button
import de.schatter.android.ui.parts.Icon
import de.schatter.android.ui.parts.IconButton
import de.schatter.android.ui.parts.Kind
import de.schatter.android.ui.parts.Say
import de.schatter.android.ui.parts.Sheet
import de.schatter.android.ui.parts.SheetBody
import de.schatter.android.ui.parts.press
import de.schatter.android.ui.t
import de.schatter.android.ui.theme.*
import kotlinx.coroutines.delay

/** A text channel or a conversation (client/src/components/Chat.svelte). */
@Composable
fun ColumnScope.ChatScreen(server: Server, channel: String) {
    val app = app
    DisposableEffect(server.address, channel) {
        app.core.chat.open(server.address, channel)
        onDispose { app.core.chat.close(server.address, channel) }
    }
    val room = server.channel(channel)
    val dm = server.dm(channel)
    Bar {
        IconButton("menu", t("chat.nav.open"), { app.nav.drawer = Nav.Drawer.NAV })
        if (dm != null) Peer(server, dm) else if (room != null) Room(server, room)
        IconButton("bell", t("chat.inbox.open"), { app.nav.to(Place.Inbox) })
        if (dm == null) {
            if (server.has("files")) IconButton("file", t("files.title"), { app.nav.to(Place.Files(server.address, channel)) })
            IconButton("users", t("chat.members"), { app.nav.drawer = Nav.Drawer.MEMBERS })
        }
    }
    ConnLine(server)
    MessageList(server, channel, server.logs[channel] ?: Log(), Modifier.weight(1f))
    if (server.isGuest && dm == null) Say(t("chat.guest.note"), Modifier.fillMaxWidth().padding(horizontal = S5, vertical = S2), Small, look.text3)
    Composer(server, channel)
}

/** The channel's name with what kind it is, and as much of its topic as fits; a tap shows all of it. */
@Composable
private fun RowScope.Room(server: Server, room: Channel) {
    val app = app
    Row(
        Modifier.weight(1f).then(if (room.topic.isEmpty()) Modifier else Modifier.press({ app.nav.up(Place.Topic(server.address, room.id)) }))
            .heightIn(min = Touch).padding(horizontal = S1),
        Arrangement.spacedBy(S2), Alignment.CenterVertically,
    ) {
        Icon(if (room.restricted) "lock" else if (room.kind == ChannelKind.VOICE) "speaker" else "hash", size = 18.dp, color = look.text3)
        Column {
            Say(room.name, style = BodyStrong, lines = 1)
            if (room.topic.isNotEmpty()) Say(room.topic.replace('\n', ' '), style = Small, color = look.text3, lines = 1)
        }
    }
}

/** Whoever a conversation is with; a tap shows their card. */
@Composable
private fun RowScope.Peer(server: Server, dm: Dm) {
    val app = app
    val online = server.members[dm.peer]?.online == true
    Row(
        Modifier.weight(1f).press({ app.nav.up(Place.Person(server.address, dm.peer)) }).heightIn(min = Touch).padding(horizontal = S1),
        Arrangement.spacedBy(S3), Alignment.CenterVertically,
    ) {
        Avatar(server, dm.peer, 32.dp, dim = !online)
        Column {
            Say(server.nameOf(dm.peer), style = BodyStrong, lines = 1)
            Say(t(if (online) "people.group.online" else "people.group.offline"), style = Small, color = look.text3, lines = 1)
        }
    }
}

@Composable
fun BoxScope.TopicSheet(server: String, channel: String) {
    val app = app
    val room = app.core.server(server)?.channel(channel)
    Sheet(app.nav::down, room?.name ?: "") {
        SheetBody { SelectionContainer { Say(room?.topic ?: "", color = look.text2) } }
    }
}

/** How often a lost server is tried before it is left to the person (`LIMIT` in native/src/retry.rs). */
private const val RETRY_LIMIT = 8
/** A connection that is back at once is not worth a word. */
private const val LOST_MS = 800L

/** While the server cannot be reached: that, and what one can do. What was read stays below it. */
@Composable
private fun ConnLine(server: Server) {
    var lost by remember(server.address) { mutableStateOf(false) }
    LaunchedEffect(server.address, server.ready) {
        if (!server.ready) delay(LOST_MS)
        lost = !server.ready
    }
    if (!lost || server.ready) return
    val app = app
    val text = when (server.status) {
        Status.CONNECTING -> t("sidebar.conn.connecting", "name" to server.name)
        Status.OFFLINE -> t("sidebar.conn.offline", "name" to server.name, "tries" to server.tries, "limit" to RETRY_LIMIT)
        else -> t(server.why ?: "core.conn.notConnected", "name" to server.name, "server" to server.detail)
    }
    Row(
        Modifier.fillMaxWidth().background(look.surfaceSide).heightIn(min = Touch).padding(horizontal = S4).semantics { liveRegion = LiveRegionMode.Polite },
        Arrangement.spacedBy(S2), Alignment.CenterVertically,
    ) {
        Say(text, Modifier.weight(1f).padding(vertical = S2), Small, look.text2)
        if (server.changed) Button(t("sidebar.conn.trustIdentity"), { app.trust(server.address) }, kind = Kind.DANGER)
        else if (server.status != Status.CONNECTING) Button(t("sidebar.conn.tryNow"), { app.core.retry(server.address) }, kind = Kind.QUIET)
    }
}
