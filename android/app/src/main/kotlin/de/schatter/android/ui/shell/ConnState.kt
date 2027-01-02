package de.schatter.android.ui.shell

import androidx.compose.animation.core.RepeatMode
import androidx.compose.animation.core.animateFloat
import androidx.compose.animation.core.infiniteRepeatable
import androidx.compose.animation.core.rememberInfiniteTransition
import androidx.compose.animation.core.tween
import androidx.compose.foundation.background
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.widthIn
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.foundation.text.KeyboardActions
import androidx.compose.foundation.text.KeyboardOptions
import androidx.compose.foundation.verticalScroll
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.graphics.graphicsLayer
import androidx.compose.ui.semantics.LiveRegionMode
import androidx.compose.ui.semantics.liveRegion
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.input.ImeAction
import androidx.compose.ui.text.input.KeyboardCapitalization
import androidx.compose.ui.text.style.TextAlign
import androidx.compose.ui.unit.dp
import de.schatter.android.AppState
import de.schatter.android.core.ChannelKind
import de.schatter.android.core.Role
import de.schatter.android.core.Server
import de.schatter.android.core.Status
import de.schatter.android.ui.Place
import de.schatter.android.ui.app
import de.schatter.android.ui.parts.Bar
import de.schatter.android.ui.parts.Button
import de.schatter.android.ui.parts.Field
import de.schatter.android.ui.parts.Icon
import de.schatter.android.ui.parts.Kind
import de.schatter.android.ui.parts.Say
import de.schatter.android.ui.parts.press
import de.schatter.android.ui.t
import de.schatter.android.ui.theme.*
import kotlinx.coroutines.delay

/** After so many attempts a server is given up on (`LIMIT` in native/src/retry.rs). */
private const val ATTEMPTS = 8
/** The protocol the core speaks (`PROTOCOL_VERSION` in proto/src/lib.rs). */
private const val PROTOCOL = 1

/**
 * Whether what came from a server before is still shown: a phone loses its network all the time,
 * and what one was reading need not go with it. Where the server has turned one away it does.
 */
internal fun readable(s: Server) = s.info != null && s.status != Status.FAILED && s.status != Status.NEEDS_INVITE

/** What is said where a chat would be, while there is none (client/src/components/ConnState.svelte). */
@Composable
internal fun ConnState(server: Server?) {
    val app = app
    Bar {
        MenuButton()
        if (server != null) Say(server.name, Modifier.weight(1f).padding(end = S4), BodyStrong, lines = 1)
    }
    Column(
        Modifier.fillMaxSize().verticalScroll(rememberScrollState()).padding(S5).semantics { liveRegion = LiveRegionMode.Polite },
        Arrangement.spacedBy(S4, Alignment.CenterVertically), Alignment.CenterHorizontally,
    ) {
        if (server == null) {
            Said(t("sidebar.conn.addToBegin"))
            Button(t("sidebar.addServer"), { app.nav.up(Place.AddServer) }, kind = Kind.PRIMARY)
            return@Column
        }
        val again = { app.core.retry(server.address) }
        when (server.status) {
            Status.CONNECTING -> {
                Breath()
                Said(t("sidebar.conn.connecting", "name" to server.name))
            }
            Status.NEEDS_INVITE -> Invited(server)
            Status.OFFLINE -> {
                Said(offline(server))
                Button(t("sidebar.conn.tryNow"), again)
            }
            Status.UNREACHABLE, Status.FAILED -> if (server.changed) Changed(server) else {
                Said(why(server))
                val id = server.detail.takeIf { server.why == "core.conn.newServer" }
                if (id != null) {
                    Say(t("core.conn.newServerId", "id" to id), Modifier.widthIn(max = 420.dp), align = TextAlign.Center)
                    Button(t("sidebar.conn.takeKey"), { app.core.retry(server.address, id = id) }, kind = Kind.PRIMARY)
                }
                // Its own words, of which only this much is taken.
                if (server.why == "core.conn.rejectedLogin") server.detail?.let { Say(it.take(300), Modifier.widthIn(max = 420.dp), Small, look.text3, TextAlign.Center, lines = 5) }
                if (id == null) Button(t("sidebar.conn.tryAgain"), again)
            }
            Status.READY -> if (server.isGuest) Said(t("sidebar.conn.guestWait")) else {
                Said(t("sidebar.conn.noChannels"))
                if (server.atLeast(Role.ADMIN)) Button(t("sidebar.channel.newText"), { app.nav.to(Place.ChannelSettings(server.address, null, ChannelKind.TEXT)) })
            }
        }
        // Whatever came of the address, the way to take it off the list is right here.
        if (!server.ready) Button(t("sidebar.menu.removeFromList"), { askRemove(app, server) }, kind = Kind.QUIET)
    }
}

private fun why(s: Server) = t(s.why ?: "core.conn.unreachable", "name" to s.name, "server" to s.detail?.take(20), "client" to PROTOCOL)

private fun offline(s: Server) = t("sidebar.conn.offline", "name" to s.name, "tries" to s.tries, "limit" to ATTEMPTS)

@Composable
private fun Said(text: String) = Say(text, Modifier.widthIn(max = 420.dp), color = look.text2, align = TextAlign.Center)

/** Another key than before at this address: a warning that stands out from what else is said here. */
@Composable
private fun Changed(server: Server) {
    val app = app
    Column(
        Modifier.widthIn(max = 420.dp).fillMaxWidth().background(look.dangerSoft, RoundedCornerShape(Radius)).padding(S4).semantics(mergeDescendants = true) { },
        Arrangement.spacedBy(S3),
    ) {
        Row(horizontalArrangement = Arrangement.spacedBy(S3), verticalAlignment = Alignment.CenterVertically) {
            Icon("warning", color = look.danger)
            Say(server.name, Modifier.weight(1f), BodyStrong, lines = 2)
        }
        Say(why(server))
    }
    if (server.why == "core.conn.notVouched") {
        Button(t("sidebar.conn.dropKey"), { app.dropKey(server.address) }, kind = Kind.DANGER)
        Button(t("sidebar.conn.tryAgain"), { app.core.retry(server.address) })
    } else Button(t("sidebar.conn.trustIdentity"), { app.trust(server.address) }, kind = Kind.DANGER)
}

/** It lets nobody in without an invite: the place to put one. */
@Composable
private fun Invited(server: Server) {
    val app = app
    var invite by rememberSaveable(server.address) { mutableStateOf("") }
    val join = {
        val link = app.core.link(invite).getOrNull()
        val code = link?.invite ?: codeOf(invite)
        if (code.isNotEmpty() || link?.claim != null) {
            invite = ""
            app.join(server.address, code.takeIf { link?.claim == null }, link?.claim)
        }
    }
    Said(t(server.why ?: "sidebar.conn.inviteOnly", "name" to server.name))
    Field(
        invite, { invite = it.take(2000) }, Modifier.widthIn(max = 320.dp).fillMaxWidth(), placeholder = t("sidebar.conn.inviteField"),
        keyboard = KeyboardOptions(KeyboardCapitalization.None, autoCorrectEnabled = false, imeAction = ImeAction.Go), actions = KeyboardActions { join() },
    )
    Button(t("sidebar.conn.join"), join, Modifier.widthIn(max = 320.dp).fillMaxWidth(), Kind.PRIMARY, enabled = invite.isNotBlank())
}

/** The code in what someone pasted: a link with one, or the code itself (`extractInviteCode` in the web client). */
internal fun codeOf(text: String): String {
    val raw = text.trim()
    val at = raw.indexOf("invite=")
    return if (at < 0) raw else raw.substring(at + 7).takeWhile { it != '&' && it != '#' && !it.isWhitespace() }
}

/** The one thing that loops: something is waited for. */
@Composable
internal fun Breath() {
    if (LocalCalm.current) return Box(Modifier.size(S2).background(look.text3, CircleShape))
    val breath by rememberInfiniteTransition(label = "breath").animateFloat(1f, 0.25f, infiniteRepeatable(tween(900), RepeatMode.Reverse), "breath")
    Box(Modifier.size(S2).graphicsLayer { alpha = breath }.background(look.text3, CircleShape))
}

/**
 * Over a chat that is shown although its server is away: that it is, and what to do about it. Not
 * for the moment a phone takes to come back from sleep.
 */
@Composable
internal fun Away(server: Server) {
    val app = app
    if (server.ready) return
    var late by remember(server.address) { mutableStateOf(false) }
    LaunchedEffect(server.address) { delay(1500); late = true }
    if (!late) return
    val waiting = server.status == Status.CONNECTING
    Row(
        Modifier.fillMaxWidth().background(look.surfaceSide).heightIn(min = Touch).padding(start = S4, end = S2).semantics { liveRegion = LiveRegionMode.Polite },
        Arrangement.spacedBy(S3), Alignment.CenterVertically,
    ) {
        if (waiting) Breath()
        val text = when (server.status) {
            Status.CONNECTING -> t("sidebar.conn.connecting", "name" to server.name)
            Status.OFFLINE -> offline(server)
            else -> why(server)
        }
        Say(text, Modifier.weight(1f).padding(vertical = S2), Small, look.text2, lines = 3)
        if (!waiting) Box(Modifier.press({ app.core.retry(server.address) }).heightIn(min = Touch).padding(horizontal = S3), Alignment.Center) {
            Say(t(if (server.status == Status.OFFLINE) "sidebar.conn.tryNow" else "sidebar.conn.tryAgain"), style = SmallStrong, lines = 1)
        }
    }
}

/** Asks whether a server goes off the list; membership on it stays. */
internal fun askRemove(app: AppState, server: Server) {
    val ask = Place.Confirm(
        t("sidebar.confirm.removeTitle", "name" to server.name), t("sidebar.confirm.removeBody"), t("common.remove"),
    ) { app.leave(server.address) }
    if (app.nav.sheets.isEmpty()) app.nav.up(ask) else app.nav.instead(ask)
}
