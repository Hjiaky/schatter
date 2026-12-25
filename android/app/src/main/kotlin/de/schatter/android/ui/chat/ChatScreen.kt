package de.schatter.android.ui.chat

import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.ColumnScope
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.itemsIndexed
import androidx.compose.foundation.lazy.rememberLazyListState
import androidx.compose.runtime.Composable
import androidx.compose.runtime.DisposableEffect
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import de.schatter.android.core.Log
import de.schatter.android.core.Server
import de.schatter.android.ui.Nav
import de.schatter.android.ui.app
import de.schatter.android.ui.parts.Bar
import de.schatter.android.ui.parts.IconButton
import de.schatter.android.ui.parts.Say
import de.schatter.android.ui.t
import de.schatter.android.ui.theme.*

/** A text channel or a conversation (client/src/components/Chat.svelte). NOT FINISHED (package "message list"). */
@Composable
fun ColumnScope.ChatScreen(server: Server, channel: String) {
    val app = app
    DisposableEffect(server.address, channel) {
        app.core.chat.open(server.address, channel)
        onDispose { app.core.chat.close(server.address, channel) }
    }
    val title = server.channel(channel)?.let { "#${it.name}" } ?: server.dm(channel)?.let { server.nameOf(it.peer) } ?: ""
    Bar {
        IconButton("menu", t("sidebar.nav.open"), { app.nav.drawer = Nav.Drawer.NAV })
        Column(Modifier.weight(1f)) { Say(title, style = BodyStrong, lines = 1) }
        IconButton("users", t("chat.members"), { app.nav.drawer = Nav.Drawer.MEMBERS })
    }
    MessageList(server, channel, server.logs[channel] ?: Log(), Modifier.weight(1f))
    EphemeralStrip(server, channel)
    Composer(server, channel)
}

@Composable
fun MessageList(server: Server, channel: String, log: Log, modifier: Modifier = Modifier) {
    val messages = log.messages.asReversed()
    Box(modifier.fillMaxWidth(), Alignment.BottomCenter) {
        LazyColumn(Modifier.fillMaxWidth(), rememberLazyListState(), reverseLayout = true, verticalArrangement = Arrangement.Bottom) {
            itemsIndexed(messages, key = { _, m -> m.id }) { at, m ->
                val before = messages.getOrNull(at + 1)
                MessageRow(server, m, first = before == null || before.author != m.author || m.at - before.at > 5 * 60_000)
            }
        }
    }
}
