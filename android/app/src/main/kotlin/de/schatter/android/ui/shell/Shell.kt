package de.schatter.android.ui.shell

import androidx.activity.compose.BackHandler
import androidx.compose.animation.core.animateFloatAsState
import androidx.compose.animation.core.tween
import androidx.compose.foundation.background
import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxHeight
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.offset
import androidx.compose.foundation.layout.safeDrawingPadding
import androidx.compose.foundation.layout.width
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.alpha
import androidx.compose.ui.unit.dp
import androidx.lifecycle.compose.collectAsStateWithLifecycle
import de.schatter.android.core.ChannelKind
import de.schatter.android.ui.Nav
import de.schatter.android.ui.Place
import de.schatter.android.ui.app
import de.schatter.android.ui.chat.ChatScreen
import de.schatter.android.ui.parts.Bar
import de.schatter.android.ui.parts.IconButton
import de.schatter.android.ui.people.MemberList
import de.schatter.android.ui.setup.ConnectionLine
import de.schatter.android.ui.setup.ConnectionState
import de.schatter.android.ui.setup.stuck
import de.schatter.android.ui.t
import de.schatter.android.ui.theme.*
import de.schatter.android.ui.voice.VoiceScreen

/**
 * The app once there is someone to be: what is open in the middle, the servers and channels in a
 * drawer on the left, the members in one on the right (client/src/App.svelte on a narrow screen).
 */
@Composable
fun Shell() {
    val app = app
    val nav = app.nav
    val servers by app.core.servers.collectAsStateWithLifecycle()
    val server = app.server(servers)
    val channel = server?.let(app::channelOf)
    LaunchedEffect(nav.shared) { if (nav.shared != null) nav.up(Place.AddServer) }

    Box(Modifier.fillMaxSize()) {
        Column(Modifier.fillMaxSize().safeDrawingPadding()) {
            if (server != null && channel != null && server.info != null) ConnectionLine(server)
            when {
                // Also over a chat that is known: a server with another key is not looked past.
                server == null || channel == null || server.info == null || server.stuck -> {
                    Bar { IconButton("menu", t("sidebar.nav.open"), { nav.drawer = Nav.Drawer.NAV }) }
                    ConnectionState(server, Modifier.weight(1f))
                }
                server.channel(channel)?.kind == ChannelKind.VOICE -> VoiceScreen(server, channel)
                else -> ChatScreen(server, channel)
            }
        }
        Drawer(nav.drawer == Nav.Drawer.NAV, left = true, { nav.drawer = Nav.Drawer.NONE }) {
            Row(Modifier.fillMaxHeight()) {
                Rail(servers)
                Sidebar(servers, server)
            }
        }
        Drawer(nav.drawer == Nav.Drawer.MEMBERS && server != null, left = false, { nav.drawer = Nav.Drawer.NONE }) {
            if (server != null) MemberList(server)
        }
    }
}

/** NOT FINISHED (package "navigation"): follows no finger yet. */
@Composable
private fun Drawer(open: Boolean, left: Boolean, onClose: () -> Unit, content: @Composable () -> Unit) {
    val shown by animateFloatAsState(if (open) 1f else 0f, tween(if (LocalCalm.current) 0 else 200), label = "drawer")
    if (!open && shown == 0f) return
    if (open) BackHandler(onBack = onClose)
    Box(Modifier.fillMaxSize()) {
        Box(Modifier.fillMaxSize().alpha(shown).background(look.veil).clickable(null, null, onClickLabel = t("sidebar.app.closePanel"), onClick = onClose))
        val width = if (left) 328.dp else 280.dp
        Box(
            Modifier.align(if (left) Alignment.CenterStart else Alignment.CenterEnd)
                .offset(x = width * (1 - shown) * if (left) -1f else 1f).width(width).fillMaxHeight()
                .background(look.surfaceSide),
        ) { content() }
    }
}
