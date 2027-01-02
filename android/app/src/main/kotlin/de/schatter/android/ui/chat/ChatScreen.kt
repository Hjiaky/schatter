package de.schatter.android.ui.chat

import de.schatter.android.core.isEncrypted
import de.schatter.android.ui.Stands
import de.schatter.android.ui.parts.Count
import androidx.compose.foundation.layout.Box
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
import de.schatter.android.ui.shell.MenuButton
import de.schatter.android.ui.shell.managesFiles
import de.schatter.android.ui.standing
import de.schatter.android.ui.t
import de.schatter.android.ui.theme.*
import kotlinx.coroutines.delay

/** A text channel or a conversation (client/src/components/Chat.svelte). */
@Composable
fun ColumnScope.ChatScreen(server: Server, channel: String) {
    val app = app
    // Not in it: there is nothing to ask for.
    val closed = isEncrypted(channel) && server.standing(channel).how == Stands.CLOSED
    DisposableEffect(server.address, channel, closed) {
        if (!closed) app.core.chat.open(server.address, channel)
        onDispose { if (!closed) app.core.chat.close(server.address, channel) }
    }
    val room = server.channel(channel)
    val dm = server.dm(channel)
    Bar {
        MenuButton()
        if (dm != null) Peer(server, dm) else if (room != null) Room(server, room)
        Box {
            IconButton("bell", t("chat.inbox.open"), { app.nav.to(Place.Inbox) })
            Count(app.inbox.unread, Modifier.align(Alignment.TopEnd).padding(top = S1))
        }
        if (dm == null) {
            if (room != null && managesFiles(server, room)) IconButton("file", t("files.title"), { app.nav.to(Place.Files(server.address, channel)) })
            IconButton("users", t("chat.members"), { app.nav.drawer = Nav.Drawer.MEMBERS })
        }
    }
    if (closed) Box(Modifier.weight(1f))
    else {
        MessageList(server, channel, server.logs[channel] ?: Log(), Modifier.weight(1f))
        EphemeralStrip(server, channel)
    }
    Composer(server, channel)
}

/** The channel's name with what kind it is, and as much of its topic as fits; a tap shows all of it. */
@Composable
private fun RowScope.Room(server: Server, room: Channel) {
    val app = app
    // Of an encrypted one the head says so, and leads to who can read it; the topic stands there too.
    val encrypted = isEncrypted(room.id)
    val readers = t("chat.sealed.on") + ". " + t("encrypted.readers")
    Row(
        Modifier.weight(1f).then(
            if (encrypted) Modifier.press({ app.nav.to(Place.Readers(server.address, room.id)) }, label = "${room.name}. $readers")
            else if (room.topic.isEmpty()) Modifier else Modifier.press({ app.nav.up(Place.Topic(server.address, room.id)) }),
        )
            .heightIn(min = Touch).padding(horizontal = S1),
        Arrangement.spacedBy(S2), Alignment.CenterVertically,
    ) {
        if (!encrypted) Icon(if (room.restricted) "eye-off" else if (room.kind == ChannelKind.VOICE) "speaker" else "hash", size = 18.dp, color = look.text3)
        Column {
            Say(room.name, style = BodyStrong, lines = 1)
            if (encrypted) Row(horizontalArrangement = Arrangement.spacedBy(S1), verticalAlignment = Alignment.CenterVertically) {
                Icon("lock", size = 12.dp, color = look.accent)
                Say(t("chat.sealed.on"), style = Small, color = look.accent, lines = 1)
                if (room.topic.isNotEmpty()) Say("· " + room.topic.replace('\n', ' '), Modifier.weight(1f, fill = false), Small, look.text3, lines = 1)
            } else if (room.topic.isNotEmpty()) Say(room.topic.replace('\n', ' '), style = Small, color = look.text3, lines = 1)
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
            // Whether what is written here can be read by the server; the card has the key to compare.
            val sealed = dm.channel in server.sealed
            Row(horizontalArrangement = Arrangement.spacedBy(S1), verticalAlignment = Alignment.CenterVertically) {
                Icon(if (sealed) "lock" else "lock-open", size = 12.dp, color = if (sealed) look.accent else look.text3)
                Say(t(if (sealed) "chat.sealed.on" else "chat.sealed.off"), style = Small, color = if (sealed) look.accent else look.text2, lines = 1)
                Say("· " + t(if (online) "people.group.online" else "people.group.offline"), Modifier.weight(1f, fill = false), Small, look.text3, lines = 1)
            }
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

