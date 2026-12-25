package de.schatter.android.ui.setup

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
import androidx.compose.ui.draw.alpha
import androidx.compose.ui.draw.clip
import androidx.compose.ui.semantics.LiveRegionMode
import androidx.compose.ui.semantics.liveRegion
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.input.ImeAction
import androidx.compose.ui.text.style.TextAlign
import androidx.compose.ui.unit.dp
import de.schatter.android.AppState
import de.schatter.android.core.Server
import de.schatter.android.core.Status
import de.schatter.android.ui.Place
import de.schatter.android.ui.app
import de.schatter.android.ui.parts.Button
import de.schatter.android.ui.parts.Field
import de.schatter.android.ui.parts.Icon
import de.schatter.android.ui.parts.Kind
import de.schatter.android.ui.parts.Say
import de.schatter.android.ui.t
import de.schatter.android.ui.theme.*
import kotlinx.coroutines.delay

/** Tries in a row before a server is given up on until the person asks (native/src/retry.rs, `LIMIT`). */
private const val TRIES = 8
/** The version of the protocol this app speaks (proto, `PROTOCOL_VERSION`). */
private const val PROTOCOL = 1

/** Whether the person has to do something before this server is there again: what is open of it gives way. */
val Server.stuck: Boolean get() = status == Status.FAILED || status == Status.NEEDS_INVITE || status == Status.UNREACHABLE

/** How the connection to [server] does, in words. */
fun connectionText(server: Server): String {
    val why = server.why
    return when (server.status) {
        Status.CONNECTING -> t("sidebar.conn.connecting", "name" to server.name)
        Status.OFFLINE -> t("sidebar.conn.offline", "name" to server.name, "tries" to server.tries, "limit" to TRIES)
        Status.NEEDS_INVITE -> t(why ?: "sidebar.conn.inviteOnly")
        Status.UNREACHABLE -> t(why ?: "core.conn.unreachable", "name" to server.name)
        // Why a login was refused the server says itself, where it does.
        Status.FAILED -> server.detail?.takeIf { it.isNotBlank() && why == "core.conn.rejectedLogin" }
            ?: t(why ?: "core.conn.rejectedLogin", "name" to server.name, "server" to server.detail, "client" to PROTOCOL)
        Status.READY -> t(if (server.isGuest) "sidebar.conn.guestWait" else "sidebar.conn.noChannels")
    }
}

/**
 * What is said where a chat would be while there is none, whatever the reason, and what can be done
 * about it (client/src/components/ConnState.svelte). Fills what it is given.
 */
@Composable
fun ConnectionState(server: Server?, modifier: Modifier = Modifier) {
    val app = app
    Box(modifier.fillMaxSize(), Alignment.Center) {
        Column(
            Modifier.verticalScroll(rememberScrollState()).padding(horizontal = S5, vertical = S6).widthIn(max = 360.dp).fillMaxWidth(),
            Arrangement.spacedBy(S4), Alignment.CenterHorizontally,
        ) {
            if (server == null) {
                Words(t("sidebar.conn.addToBegin"))
                Button(t("sidebar.addServer"), { app.nav.up(Place.AddServer) }, kind = Kind.PRIMARY)
                return@Column
            }
            when (server.status) {
                Status.CONNECTING -> {
                    Breath()
                    Words(connectionText(server))
                }
                Status.NEEDS_INVITE -> Invite(server)
                Status.FAILED -> if (server.changed) Changed(server) else {
                    Words(connectionText(server))
                    Button(t("sidebar.conn.tryAgain"), { app.core.retry(server.address) })
                }
                Status.UNREACHABLE -> {
                    Words(connectionText(server))
                    Button(t("sidebar.conn.tryAgain"), { app.core.retry(server.address) })
                }
                Status.OFFLINE -> {
                    Words(connectionText(server))
                    Button(t("sidebar.conn.tryNow"), { app.core.retry(server.address) })
                }
                Status.READY -> Words(connectionText(server))
            }
            // Whatever came of the address, the way to take it off the list is right here.
            if (!server.ready) Button(t("sidebar.menu.removeFromList"), { app.askRemove(server) }, kind = Kind.QUIET)
        }
    }
}

/** One line over a chat whose server is away for a moment and tried again by itself. */
@Composable
fun ConnectionLine(server: Server, modifier: Modifier = Modifier) {
    if (server.ready || server.stuck) return
    // Most are back at once (the app was away, the network changed): nothing moves for those.
    var late by remember(server.address) { mutableStateOf(false) }
    LaunchedEffect(server.address) {
        delay(1500)
        late = true
    }
    if (!late) return
    Row(
        modifier.fillMaxWidth().background(look.fill).padding(horizontal = S4, vertical = S2),
        Arrangement.spacedBy(S3), Alignment.CenterVertically,
    ) {
        Breath()
        Say(connectionText(server), Modifier.weight(1f).semantics { liveRegion = LiveRegionMode.Polite }, Small, look.text2)
    }
}

@Composable
private fun Words(text: String) =
    Say(text, Modifier.semantics { liveRegion = LiveRegionMode.Polite }, color = look.text2, align = TextAlign.Center)

/** Waiting is the one thing that loops, slowly. */
@Composable
private fun Breath() {
    val calm = LocalCalm.current
    val alpha = if (calm) 1f else rememberInfiniteTransition(label = "breath")
        .animateFloat(1f, 0.25f, infiniteRepeatable(tween(900), RepeatMode.Reverse), label = "breath").value
    Box(Modifier.size(8.dp).alpha(alpha).clip(CircleShape).background(look.text3))
}

@Composable
private fun Invite(server: Server) {
    val app = app
    var typed by rememberSaveable(server.address) { mutableStateOf("") }
    val go = {
        val code = inviteCode(typed)
        if (code.isNotEmpty()) {
            typed = ""
            app.join(server.address, invite = code)
        }
    }
    Words(connectionText(server))
    Field(
        typed, { typed = it.take(2000) }, Modifier.fillMaxWidth(), label = t("sidebar.conn.inviteField"),
        keyboard = KeyboardOptions(autoCorrectEnabled = false, imeAction = ImeAction.Go), actions = KeyboardActions(onGo = { go() }),
    )
    Button(t("sidebar.conn.join"), go, Modifier.fillMaxWidth(), Kind.PRIMARY, enabled = inviteCode(typed).isNotEmpty())
}

/** Another key than before at this address: a warning that stands out, and nothing that is pressed in passing. */
@Composable
private fun Changed(server: Server) {
    val app = app
    Column(
        Modifier.fillMaxWidth().clip(RoundedCornerShape(Radius)).background(look.dangerSoft).padding(S4)
            .semantics(mergeDescendants = true) { liveRegion = LiveRegionMode.Assertive },
        Arrangement.spacedBy(S3),
    ) {
        Row(horizontalArrangement = Arrangement.spacedBy(S3), verticalAlignment = Alignment.CenterVertically) {
            Icon("warning", color = look.danger)
            Say(server.name, Modifier.weight(1f), BodyStrong, lines = 2)
        }
        Say(connectionText(server))
    }
    Button(t("sidebar.conn.trustIdentity"), { app.trust(server.address) }, Modifier.fillMaxWidth(), Kind.DANGER)
}

/** The code in an invite link, or a code by itself. */
internal fun inviteCode(typed: String): String {
    val raw = typed.trim()
    val at = raw.indexOf("invite=")
    return if (at < 0) raw else raw.substring(at + 7).split('&', '#', ' ', '\n', '\t').first()
}

/** Asks before a server is taken off the list, whatever state its connection is in. */
fun AppState.askRemove(server: Server) = nav.up(
    Place.Confirm(t("sidebar.confirm.removeTitle", "name" to server.name), t("sidebar.confirm.removeBody"), t("common.remove")) { leave(server.address) },
)
