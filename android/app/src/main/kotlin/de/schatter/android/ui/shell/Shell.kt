package de.schatter.android.ui.shell

import androidx.activity.compose.BackHandler
import androidx.compose.animation.core.animateFloatAsState
import androidx.compose.animation.core.tween
import androidx.compose.foundation.background
import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxHeight
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.offset
import androidx.compose.foundation.layout.padding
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
import de.schatter.android.core.Server
import de.schatter.android.core.Status
import de.schatter.android.ui.Nav
import de.schatter.android.ui.Place
import de.schatter.android.ui.app
import de.schatter.android.ui.chat.ChatScreen
import de.schatter.android.ui.parts.Bar
import de.schatter.android.ui.parts.Button
import de.schatter.android.ui.parts.IconButton
import de.schatter.android.ui.parts.Kind
import de.schatter.android.ui.parts.Say
import de.schatter.android.ui.people.MemberList
import de.schatter.android.ui.t
import de.schatter.android.ui.theme.*
import de.schatter.android.ui.voice.CallBar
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
            CallBar(server, channel)
            when {
                server == null || channel == null || server.info == null -> ConnState(server)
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

/** What is said where a chat would be, while there is none (client/src/components/ConnState.svelte). NOT FINISHED. */
@Composable
private fun ConnState(server: Server?) {
    val app = app
    Bar { IconButton("menu", t("sidebar.nav.open"), { app.nav.drawer = Nav.Drawer.NAV }) }
    Column(Modifier.fillMaxSize().padding(S6), Arrangement.spacedBy(S4, Alignment.CenterVertically), Alignment.CenterHorizontally) {
        if (server == null) {
            Say(t("sidebar.conn.addToBegin"), color = look.text2)
            Button(t("sidebar.addServer"), { app.nav.up(Place.AddServer) }, kind = Kind.PRIMARY)
        } else {
            Say(server.why?.let { t(it, "name" to server.name, "server" to server.detail) } ?: server.name, color = look.text2)
            when {
                server.changed -> Button(t("sidebar.conn.trustIdentity"), { app.trust(server.address) }, kind = Kind.DANGER)
                server.status in listOf(Status.OFFLINE, Status.UNREACHABLE, Status.FAILED) ->
                    Button(t("sidebar.conn.tryNow"), { app.core.retry(server.address) })
                else -> {}
            }
        }
    }
}
