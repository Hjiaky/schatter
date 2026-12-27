package de.schatter.android.ui.voice

import androidx.compose.foundation.background
import androidx.compose.foundation.gestures.awaitEachGesture
import androidx.compose.foundation.gestures.awaitFirstDown
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.BoxWithConstraints
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.ColumnScope
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.RowScope
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.foundation.verticalScroll
import androidx.compose.runtime.Composable
import androidx.compose.runtime.DisposableEffect
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.MutableState
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberUpdatedState
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.hapticfeedback.HapticFeedbackType
import androidx.compose.ui.input.pointer.pointerInput
import androidx.compose.ui.platform.LocalHapticFeedback
import androidx.compose.ui.semantics.LiveRegionMode
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.liveRegion
import androidx.compose.ui.semantics.onClick
import androidx.compose.ui.semantics.role
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.semantics.stateDescription
import androidx.compose.ui.text.style.TextAlign
import androidx.compose.ui.unit.dp
import androidx.lifecycle.compose.collectAsStateWithLifecycle
import de.schatter.android.AppState
import de.schatter.android.core.CallState
import de.schatter.android.core.CallStatus
import de.schatter.android.core.Log
import de.schatter.android.core.Server
import de.schatter.android.core.VoiceState
import de.schatter.android.ui.Place
import de.schatter.android.ui.app
import de.schatter.android.ui.parts.IconButton
import de.schatter.android.ui.Nav
import de.schatter.android.ui.chat.Composer
import de.schatter.android.ui.chat.EphemeralStrip
import de.schatter.android.ui.chat.MessageList
import de.schatter.android.ui.parts.Bar
import de.schatter.android.ui.parts.Button
import de.schatter.android.ui.parts.Icon
import de.schatter.android.ui.parts.Kind
import de.schatter.android.ui.parts.Say
import de.schatter.android.ui.parts.press
import de.schatter.android.ui.said
import de.schatter.android.ui.shell.MenuButton
import de.schatter.android.ui.t
import de.schatter.android.ui.theme.*
import kotlinx.coroutines.flow.drop

/**
 * A voice channel: who is in it, joining it, and what is written there, where the server has that
 * (`voice_text`). With the keyboard up, or on a phone turned over, the people make room for the
 * writing and stand in a line.
 */
@Composable
fun ColumnScope.VoiceScreen(server: Server, channel: String) {
    val app = app
    val call by app.core.call.collectAsStateWithLifecycle()
    val speaking by app.core.speaking.collectAsStateWithLifecycle()
    val here = call.isIn(server.address, channel)
    val folk = occupants(server, channel)
    val written = server.has("voice_text")
    val name = server.channel(channel)?.name ?: ""
    if (written) DisposableEffect(server.address, channel) {
        app.core.chat.open(server.address, channel)
        onDispose { app.core.chat.close(server.address, channel) }
    }
    Bar {
        MenuButton()
        Icon("speaker", Modifier.padding(end = S2), 18.dp, look.text3)
        Say(name, Modifier.weight(1f), BodyStrong, lines = 1)
        IconButton("users", t("chat.members"), { app.nav.drawer = Nav.Drawer.MEMBERS })
    }
    BoxWithConstraints(Modifier.weight(1f)) {
        val low = maxHeight < 440.dp
        // The cameras stand under what scrolls, so that their row is never cut through.
        val filmed = if (here) filmed(server, folk) else emptyList()
        val alone = filmed.size == 1 && folk.none { it.screen }
        val row = cameraWidth(maxWidth - (S3 + S4) * 2, alone) * (9 / 16f)
        val most = if (filmed.isEmpty()) maxHeight * 0.55f else maxHeight * 0.6f - row - S4
        Column {
            val ground = Modifier.padding(horizontal = S3).clip(RoundedCornerShape(RadiusL)).background(look.surfaceRail)
            when {
                !written -> Column(Modifier.padding(bottom = S3).then(ground).fillMaxWidth().weight(1f).padding(S4), Arrangement.spacedBy(S4)) {
                    Column(Modifier.weight(1f).fillMaxWidth().verticalScroll(rememberScrollState()), Arrangement.spacedBy(S5, Alignment.CenterVertically)) {
                        People(server, name, folk, here, if (here) speaking else emptySet(), large = true)
                    }
                    Cameras(server, filmed, speaking, alone)
                    Foot(server, channel, call, here)
                }
                low -> Row(ground.fillMaxWidth().padding(horizontal = S3, vertical = S1), Arrangement.spacedBy(S3), Alignment.CenterVertically) { Line(server, channel, name, folk, call, here, speaking) }
                else -> Column(ground.fillMaxWidth().padding(S4), Arrangement.spacedBy(S4)) {
                    Column(Modifier.heightIn(max = most).verticalScroll(rememberScrollState()), Arrangement.spacedBy(S4)) {
                        People(server, name, folk, here, if (here) speaking else emptySet())
                    }
                    Cameras(server, filmed, speaking, alone)
                    Foot(server, channel, call, here)
                }
            }
            if (written) {
                MessageList(server, channel, server.logs[channel] ?: Log(), Modifier.weight(1f))
                EphemeralStrip(server, channel)
                Composer(server, channel)
            }
        }
    }
}

@Composable
private fun People(server: Server, name: String, folk: List<VoiceState>, here: Boolean, speaking: Set<String>, large: Boolean = false) {
    val app = app
    val screens = screensOf(folk)
    val away = screens.flatMap { s -> s.watching.map { it.user } }.toSet()
    Around(server, folk.filter { it.user !in away }, speaking, Modifier.semantics { contentDescription = t("voice.people.label", "name" to name) }, large, if (here) ({ app.nav.to(Place.Call) }) else null)
    Screens(server, screens, here, speaking)
    if (folk.isEmpty()) Say(t("voice.people.none", "name" to name), Modifier.fillMaxWidth(), Small, look.text3, TextAlign.Center)
}

/** Below the people: joining, or for someone in the call how it is and its switches. */
@Composable
private fun Foot(server: Server, channel: String, call: CallState, here: Boolean) {
    val app = app
    if (here) return Row(Modifier.fillMaxWidth(), verticalAlignment = Alignment.CenterVertically) {
        CallLine(call, Modifier.weight(1f), place = false)
        Mic(call)
        Deafen(call)
        Leave()
    }
    Column(verticalArrangement = Arrangement.spacedBy(S2), horizontalAlignment = Alignment.CenterHorizontally) {
        hint(server, channel, call)?.let { Say(it, style = Small, color = look.text3, align = TextAlign.Center) }
        Button(t("voice.people.join"), { app.joinVoice(server.address, channel) }, Modifier.fillMaxWidth(), Kind.PRIMARY, server.ready, "speaker")
    }
}

/** What one should know before joining. */
@Composable
private fun hint(server: Server, channel: String, call: CallState): String? {
    val servers by app.core.servers.collectAsStateWithLifecycle()
    if (call.on) {
        val there = servers.firstOrNull { it.address == call.server }?.channel(call.channel)?.name
        if (there != null) return t("android.call.elsewhere", "name" to isolated(there))
    }
    return if (server.can("speak", channel)) null else t("android.call.listen")
}

/** The stage in one line, where there is no room for it. */
@Composable
private fun RowScope.Line(server: Server, channel: String, name: String, folk: List<VoiceState>, call: CallState, here: Boolean, speaking: Set<String>) {
    val app = app
    val most = 5
    val shown = if (folk.size > most) folk.take(most - 1) else folk
    Row(
        Modifier.weight(1f).then(if (here) Modifier.press({ app.nav.to(Place.Call) }) else Modifier).heightIn(min = Touch).semantics(mergeDescendants = true) {
            contentDescription = if (folk.isEmpty()) t("voice.people.none", "name" to name) else "${t("voice.people.label", "name" to name)}: ${folk.joinToString { server.nameOf(it.user) }}"
        },
        Arrangement.spacedBy(S1), Alignment.CenterVertically,
    ) {
        if (folk.isEmpty()) Say(t("voice.people.none", "name" to name), style = Small, color = look.text3, lines = 1)
        for (o in shown) Face(server, o.user, 28.dp, here && o.user in speaking)
        if (shown.size < folk.size) Say("+${folk.size - shown.size}", style = Small, color = look.text2)
    }
    if (here) {
        Mic(call)
        Deafen(call)
        Leave()
    } else Button(t("voice.people.join"), { app.joinVoice(server.address, channel) }, kind = Kind.PRIMARY, enabled = server.ready)
}

// ------------------------------------------------------------------ the call, wherever one is

/**
 * Over whatever is on the screen while in a call: where, how it is, the microphone; a tap opens
 * the page of the call. Not on the page of the channel itself, which says all that. It is also
 * what says why a call ended, since it is always there.
 */
@Composable
fun CallBar(server: Server?, channel: String?) {
    val app = app
    LaunchedEffect(Unit) { app.core.call.drop(1).collect { if (!it.on && it.why != null) app.nav.remark = app.whyEnded(it) } }
    val call by app.core.call.collectAsStateWithLifecycle()
    if (!call.on || (server != null && channel != null && call.isIn(server.address, channel))) return
    Row(
        Modifier.fillMaxWidth().padding(horizontal = S2).padding(top = S1).clip(RoundedCornerShape(Radius)).background(look.surfaceRail),
        verticalAlignment = Alignment.CenterVertically,
    ) {
        CallLine(call, Modifier.weight(1f), Modifier.padding(horizontal = S3))
        Mic(call)
    }
}

/** Why a call ended, with the server's name in it. */
private fun AppState.whyEnded(call: CallState): String =
    call.detail?.ifBlank { null } ?: call.why?.let { t(it, "server" to (core.server(call.server)?.name ?: "")) } ?: ""

/** How the call is and, with [place], where, in two lines; a tap opens its page. */
@Composable
private fun CallLine(call: CallState, modifier: Modifier = Modifier, inside: Modifier = Modifier, place: Boolean = true) {
    val app = app
    val servers by app.core.servers.collectAsStateWithLifecycle()
    val held by app.phone.held.collectAsStateWithLifecycle()
    val server = servers.firstOrNull { it.address == call.server }
    val where = listOfNotNull(
        call.microphone(server, held),
        server?.channel(call.channel)?.name?.takeIf { place }, server?.name?.takeIf { place && call.server != app.nav.server },
    ).joinToString(" · ")
    Column(
        modifier.press({ app.nav.to(Place.Call) }).semantics { onClick(t("android.call.open")) { app.nav.to(Place.Call); true } }.heightIn(min = Touch).then(inside),
        Arrangement.Center,
    ) {
        Say(call.line(server, held), Modifier.semantics { liveRegion = LiveRegionMode.Polite }, SmallStrong, if (call.status == CallStatus.CONNECTED && !held) look.live else look.text2, lines = 1)
        if (where.isNotEmpty()) Say(where, style = Small, color = look.text3, lines = 1)
    }
}

/**
 * The microphone: a switch; with push to talk, what one holds to speak. While nobody can hear the
 * person whatever they do, it says so and is no switch.
 */
@Composable
private fun Mic(call: CallState) {
    val app = app
    val settings by app.store.settings.collectAsStateWithLifecycle()
    val servers by app.core.servers.collectAsStateWithLifecycle()
    val haptics = LocalHapticFeedback.current
    when (call.silenced(servers.firstOrNull { it.address == call.server })) {
        Silenced.CHANNEL -> IconButton("mic-off", t("sidebar.voice.listenOnly"), {}, enabled = false)
        Silenced.MODERATOR -> IconButton("mic-off", t("sidebar.occupant.mutedByModerator"), {}, enabled = false)
        null -> if (settings.mode == "ptt" && !call.muted) {
            val held = remember { mutableStateOf(false) }
            Box(
                Modifier.size(Touch).clip(RoundedCornerShape(RadiusS)).background(if (held.value) look.accent else Color.Transparent).talk(held),
                Alignment.Center,
            ) { Icon("mic", color = if (held.value) look.onAccent else look.accent) }
        } else IconButton(
            if (call.muted) "mic-off" else "mic", t(if (call.muted) "sidebar.voice.unmute" else "sidebar.voice.mute"),
            {
                haptics.performHapticFeedback(if (call.muted) HapticFeedbackType.ToggleOn else HapticFeedbackType.ToggleOff)
                app.muteVoice(!call.muted)
            },
            color = if (call.muted) look.danger else look.text2,
        )
    }
}

@Composable
private fun Deafen(call: CallState) {
    val app = app
    val haptics = LocalHapticFeedback.current
    IconButton(
        if (call.deafened) "headphones-off" else "headphones", t(if (call.deafened) "sidebar.voice.undeafen" else "sidebar.voice.deafen"),
        {
            haptics.performHapticFeedback(if (call.deafened) HapticFeedbackType.ToggleOn else HapticFeedbackType.ToggleOff)
            app.core.voice.deafen(!call.deafened)
        },
        color = if (call.deafened) look.danger else look.text2,
    )
}

@Composable
private fun Leave() {
    val app = app
    val haptics = LocalHapticFeedback.current
    IconButton("hangup", t("sidebar.voice.leave"), { haptics.performHapticFeedback(HapticFeedbackType.Confirm); app.core.voice.leave() }, color = look.danger)
}

/**
 * What one holds to speak. The phone ticks when it opens and when it closes, for a thumb that
 * covers it. Whatever takes the finger away, a page that opens or a call that ends, lets go of it.
 * For whoever cannot hold (a screen reader), a tap switches.
 */
@Composable
fun Modifier.talk(held: MutableState<Boolean>): Modifier {
    val app = app
    val haptics = LocalHapticFeedback.current
    val set by rememberUpdatedState { on: Boolean ->
        if (held.value != on) {
            held.value = on
            haptics.performHapticFeedback(if (on) HapticFeedbackType.ToggleOn else HapticFeedbackType.ToggleOff)
            app.core.voice.talk(on)
        }
    }
    DisposableEffect(Unit) { onDispose { set(false) } }
    return this.pointerInput(Unit) {
        awaitEachGesture {
            // Taken at once, so that nothing around it scrolls or slides away with the finger.
            awaitFirstDown().consume()
            set(true)
            try {
                do {
                    val event = awaitPointerEvent()
                    event.changes.forEach { it.consume() }
                } while (event.changes.any { it.pressed })
            } finally {
                set(false)
            }
        }
    }.semantics {
        role = Role.Button
        contentDescription = t("android.call.talk")
        if (held.value) stateDescription = t("android.call.talking")
        onClick { set(!held.value); true }
    }
}

/** The end of a call that the person has seen, so that the panel does not say it again. */
private var seen: CallState? by mutableStateOf(null)

/** The call one is in, below the channels: how it is and where, its switches; or why it ended. */
@Composable
fun VoicePanel() {
    val app = app
    val call by app.core.call.collectAsStateWithLifecycle()
    val servers by app.core.servers.collectAsStateWithLifecycle()
    val ground = Modifier.padding(horizontal = S2).fillMaxWidth()
    if (!call.on) {
        if (call.why != null && seen !== call) Row(
            ground.press({ seen = call }, radius = Radius, ground = look.surface).heightIn(min = Touch).padding(S3),
            Arrangement.spacedBy(S2), Alignment.CenterVertically,
        ) {
            Say(said(app.whyEnded(call)), Modifier.weight(1f), Small, look.text2)
            Icon("x", size = 16.dp, color = look.text3)
        }
        return
    }
    val server = servers.firstOrNull { it.address == call.server }
    Column(ground.clip(RoundedCornerShape(Radius)).background(look.surface).padding(S2)) {
        CallLine(call, Modifier.fillMaxWidth(), Modifier.padding(horizontal = S2))
        Row(Modifier.fillMaxWidth(), Arrangement.SpaceBetween) {
            Mic(call)
            Deafen(call)
            RouteIcon()
            if (server?.has("sound") == true) IconButton("music", t("sidebar.voice.soundboard"), { app.nav.up(Place.Soundboard(call.server)) })
            Leave()
        }
    }
}
