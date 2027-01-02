package de.schatter.android.ui.shell

import androidx.compose.foundation.background
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.BoxWithConstraints
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.ColumnScope
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.WindowInsets
import androidx.compose.foundation.layout.WindowInsetsSides
import androidx.compose.foundation.layout.asPaddingValues
import androidx.compose.foundation.layout.calculateEndPadding
import androidx.compose.foundation.layout.calculateStartPadding
import androidx.compose.foundation.layout.displayCutout
import androidx.compose.foundation.layout.fillMaxHeight
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.only
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.safeDrawing
import androidx.compose.foundation.layout.systemBars
import androidx.compose.foundation.layout.union
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.layout.widthIn
import androidx.compose.foundation.layout.windowInsetsPadding
import androidx.compose.runtime.Composable
import androidx.compose.runtime.CompositionLocalProvider
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.compositionLocalOf
import androidx.compose.runtime.getValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.platform.testTag
import androidx.compose.ui.semantics.LiveRegionMode
import androidx.compose.ui.semantics.clearAndSetSemantics
import androidx.compose.ui.semantics.liveRegion
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.style.TextAlign
import androidx.compose.ui.unit.LayoutDirection
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.min
import androidx.lifecycle.compose.collectAsStateWithLifecycle
import de.schatter.android.AppState
import de.schatter.android.core.ChannelKind
import de.schatter.android.core.EncChannel
import de.schatter.android.core.Server
import de.schatter.android.core.isEncrypted
import de.schatter.android.ui.Nav.Drawer
import de.schatter.android.ui.Place
import de.schatter.android.ui.app
import de.schatter.android.ui.chat.ChatScreen
import de.schatter.android.ui.mayCome
import de.schatter.android.ui.nameOfChannel
import de.schatter.android.ui.parts.Bar
import de.schatter.android.ui.parts.Button
import de.schatter.android.ui.parts.IconButton
import de.schatter.android.ui.parts.Kind
import de.schatter.android.ui.parts.Say
import de.schatter.android.ui.people.MemberList
import de.schatter.android.ui.t
import de.schatter.android.ui.theme.*
import de.schatter.android.ui.troubleText
import de.schatter.android.ui.voice.CallBar
import de.schatter.android.ui.voice.VoiceScreen

/** Which columns stand beside the chat, as on a desk, rather than in a drawer. */
data class Columns(val nav: Boolean = false, val members: Boolean = false)

val LocalColumns = compositionLocalOf { Columns() }

// The web client's columns and the widths at which they stand (client/src/App.svelte).
private val NAV_BESIDE = 760.dp
private val MEMBERS_BESIDE = 1040.dp
internal val RAIL = 64.dp
private val LIST = 264.dp
private val MEMBERS = 280.dp
private val MEMBERS_COLUMN = 224.dp
/** What a drawer leaves of the chat, to go back to by a tap. */
private val LEFT_OVER = 48.dp

/** The way to the servers and channels, first in the bar of a screen; where they are in view there is none. */
@Composable
fun MenuButton() {
    val nav = app.nav
    if (LocalColumns.current.nav) Spacer(Modifier.width(S3))
    else IconButton("menu", t("sidebar.nav.open"), { nav.drawer = Drawer.NAV })
}

/**
 * The app once there is someone to be: what is open in the middle, the servers and channels in a
 * drawer on the left, the members in one on the right; beside it where the window has the room
 * (client/src/App.svelte).
 */
@Composable
fun Shell() {
    val app = app
    val nav = app.nav
    val servers by app.core.servers.collectAsStateWithLifecycle()
    val settings by app.store.settings.collectAsStateWithLifecycle()
    val server = app.server(servers)
    LaunchedEffect(nav.shared) { if (nav.shared != null) nav.up(Place.AddServer) }

    val edges = WindowInsets.systemBars.union(WindowInsets.displayCutout).asPaddingValues()
    val cutLeft = edges.calculateStartPadding(LayoutDirection.Ltr)
    val cutRight = edges.calculateEndPadding(LayoutDirection.Ltr)

    BoxWithConstraints(Modifier.fillMaxSize()) {
        val people = server != null && server.info != null && !nav.dms
        val room = maxWidth - LEFT_OVER
        val columns = Columns(maxWidth > NAV_BESIDE, maxWidth > MEMBERS_BESIDE)
        LaunchedEffect(nav.drawer, columns, people) {
            // What asks for a drawer need not know whether there is one: beside the chat the members
            // fold away and come back, and stay so.
            when (nav.drawer) {
                Drawer.NAV -> if (columns.nav) nav.drawer = Drawer.NONE
                Drawer.MEMBERS -> if (!people || columns.members) {
                    if (people) app.store.set { it.copy(membersFolded = !it.membersFolded) }
                    nav.drawer = Drawer.NONE
                }
                Drawer.NONE -> {}
            }
        }
        val drawers = rememberDrawers()
        val inDrawer = people && !columns.members
        val list: @Composable () -> Unit = {
            Row(Modifier.fillMaxHeight()) {
                Rail(servers, cutLeft)
                Sidebar(servers, server)
            }
        }
        CompositionLocalProvider(LocalColumns provides columns) {
            Box(Modifier.fillMaxSize().pullsDrawers(drawers, !columns.nav || inDrawer)) {
                Row(Modifier.fillMaxSize().then(if (nav.drawer != Drawer.NONE) Modifier.clearAndSetSemantics { } else Modifier)) {
                    if (columns.nav) Box(Modifier.width(RAIL + LIST + cutLeft).fillMaxHeight().background(look.surfaceSide)) { list() }
                    val beside = people && columns.members && !settings.membersFolded
                    // A column beside it keeps the edge of the window for itself.
                    var sides = WindowInsetsSides.Vertical
                    if (!columns.nav) sides += WindowInsetsSides.Left
                    if (!beside) sides += WindowInsetsSides.Right
                    Column(Modifier.weight(1f).fillMaxHeight().windowInsetsPadding(WindowInsets.safeDrawing.only(sides))) { Middle(servers, server) }
                    if (beside) Box(Modifier.background(look.surfaceSide).padding(end = cutRight).width(MEMBERS_COLUMN).fillMaxHeight()) { MemberList(server) }
                }
                DrawerLayer(
                    drawers,
                    leftWidth = min(RAIL + LIST + cutLeft, room),
                    rightWidth = min(MEMBERS + cutRight, room),
                    left = if (columns.nav) null else list,
                    right = if (inDrawer) ({ Box(Modifier.padding(end = cutRight)) { MemberList(server) } }) else null,
                )
            }
        }
    }
}

/** What is open: a channel, a conversation, or why there is none. */
@Composable
private fun ColumnScope.Middle(servers: List<Server>, server: Server?) {
    val app = app
    val channel = server?.let(app::channelOf)
    val dm = channel != null && server.dm(channel) != null
    CallBar(server, channel)
    when {
        app.nav.dms && !dm -> NoConversation(servers)
        server == null || channel == null || !readable(server) -> ConnState(server)
        isEncrypted(channel) && server.channel(channel) == null -> Vanished(server, channel)
        else -> {
            Away(server)
            if (server.channel(channel)?.kind == ChannelKind.VOICE) VoiceScreen(server, channel) else ChatScreen(server, channel)
        }
    }
}

/**
 * The encrypted channel that is open is not there: gone, or not back yet. Nothing takes its place, and
 * there is no field to write in, until the person picks a channel ([de.schatter.android.AppState.channelOf]).
 */
@Composable
private fun ColumnScope.Vanished(server: Server, channel: String) {
    val app = app
    val known = server.encrypted(channel)
    val name = server.nameOfChannel(channel) ?: app.store.lastName(server.address) ?: channel.take(8)
    val coming = server.mayCome(channel)
    Bar {
        MenuButton()
        Say(name, Modifier.weight(1f), BodyStrong, lines = 1)
    }
    Away(server)
    Column(
        Modifier.weight(1f).fillMaxWidth().padding(S5).testTag("encrypted-left"),
        Arrangement.spacedBy(S4, Alignment.CenterVertically), Alignment.CenterHorizontally,
    ) {
        if (coming) Breath()
        Say(
            server.enc.trouble?.let(::troubleText) ?: t(
                if (server.enc.out == "removed") "encrypted.ownGone" else if (coming) "encrypted.waiting" else if (known?.missing == true) "encrypted.missing" else "encrypted.left", "name" to name,
            ),
            Modifier.widthIn(max = 420.dp).semantics { liveRegion = LiveRegionMode.Polite }, color = look.text2, align = TextAlign.Center,
        )
        if (server.enc.out == "removed") Button(t("encrypted.own"), { app.nav.to(Place.Settings("profile")) }, kind = Kind.PRIMARY)
        if (!coming && !LocalColumns.current.nav) Button(t("sidebar.nav.open"), { app.nav.drawer = Drawer.NAV })
        if (known?.missing == true) Button(t("encrypted.missingForget"), { askForget(app, server, known) }, kind = Kind.QUIET)
    }
}

/** What could be read there goes for good: asked first. */
internal fun askForget(app: AppState, server: Server, known: EncChannel) = app.nav.up(
    Place.Confirm(t("encrypted.missingForget"), t("encrypted.missingForgetWhy", "name" to known.name.ifEmpty { known.channel.take(8) }), t("encrypted.missingForget")) {
        app.core.encrypted.forget(server.address, known.channel)
    },
)

/** The direct messages are in the list and none is open. */
@Composable
private fun NoConversation(servers: List<Server>) {
    val nav = app.nav
    val any = servers.any { it.dms.isNotEmpty() }
    Bar {
        MenuButton()
        Say(t("sidebar.section.directMessages"), style = BodyStrong, lines = 1)
    }
    Column(Modifier.fillMaxSize().padding(S5), Arrangement.spacedBy(S4, Alignment.CenterVertically), Alignment.CenterHorizontally) {
        Say(t(if (any) "sidebar.dm.pick" else "sidebar.dm.none"), color = look.text2, align = TextAlign.Center)
        if (!any && servers.any(::canWrite)) Button(t("sidebar.dm.new"), { nav.up(Place.NewDm) }, kind = Kind.PRIMARY)
    }
}

/** Whether one may start a conversation on it. */
internal fun canWrite(s: Server) = s.ready && s.has("dm") && !s.isGuest
