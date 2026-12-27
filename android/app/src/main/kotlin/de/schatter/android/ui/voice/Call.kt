package de.schatter.android.ui.voice

import androidx.compose.foundation.background
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.BoxScope
import androidx.compose.foundation.layout.BoxWithConstraints
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.PaddingValues
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxHeight
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.safeDrawingPadding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.layout.wrapContentWidth
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.items
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.foundation.verticalScroll
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.hapticfeedback.HapticFeedbackType
import androidx.compose.ui.platform.LocalDensity
import androidx.compose.ui.platform.LocalHapticFeedback
import androidx.compose.ui.semantics.LiveRegionMode
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.semantics.clearAndSetSemantics
import androidx.compose.ui.semantics.liveRegion
import androidx.compose.ui.semantics.selected
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.style.TextAlign
import androidx.compose.ui.unit.dp
import androidx.lifecycle.compose.collectAsStateWithLifecycle
import de.schatter.android.core.CallState
import de.schatter.android.core.CallStatus
import de.schatter.android.core.LinkState
import de.schatter.android.core.Server
import de.schatter.android.core.VoiceState
import de.schatter.android.platform.Route
import de.schatter.android.platform.Routes
import de.schatter.android.ui.Place
import de.schatter.android.ui.app
import de.schatter.android.ui.parts.Bar
import de.schatter.android.ui.parts.Icon
import de.schatter.android.ui.parts.IconButton
import de.schatter.android.ui.parts.Say
import de.schatter.android.ui.parts.Sheet
import de.schatter.android.ui.parts.SheetBody
import de.schatter.android.ui.parts.Slider
import de.schatter.android.ui.parts.press
import de.schatter.android.ui.t
import de.schatter.android.ui.theme.*
import kotlin.math.roundToInt

/**
 * The page of the call: how it is, who is in it and how loud each of them is, the screens that
 * are shared, and below, under the thumb, everything one does in a call.
 */
@Composable
fun CallPage() {
    val app = app
    val call by app.core.call.collectAsStateWithLifecycle()
    val servers by app.core.servers.collectAsStateWithLifecycle()
    val speaking by app.core.speaking.collectAsStateWithLifecycle()
    val link by app.core.link.collectAsStateWithLifecycle()
    val held by app.phone.held.collectAsStateWithLifecycle()
    // A call that ended has no page. What lies over it (a shared screen) closes itself.
    LaunchedEffect(call.on, app.nav.pages) { if (!call.on && app.nav.pages.lastOrNull() == Place.Call) app.nav.back() }
    val server = servers.firstOrNull { it.address == call.server }
    val channel = server?.channel(call.channel)
    Column(Modifier.fillMaxSize().safeDrawingPadding()) {
        Bar {
            IconButton("left", t("android.back"), app.nav::back)
            Column(Modifier.weight(1f).padding(horizontal = S1)) {
                Say(channel?.name ?: "", style = BodyStrong, lines = 1)
                if (servers.size > 1 && server != null) Say(server.name, style = Small, color = look.text3, lines = 1)
            }
            if (server?.has("voice_text") == true && channel != null) IconButton("chat", t("sidebar.channel.chat", "name" to channel.name), {
                app.nav.back()
                app.open(call.server, call.channel)
            })
        }
        if (server == null || !call.on) return@Column
        BoxWithConstraints(Modifier.weight(1f)) {
            val folk = occupants(server, call.channel)
            val tall = maxHeight > 560.dp
            if (maxHeight < 480.dp && maxWidth > maxHeight) Row(Modifier.fillMaxSize()) {
                Folk(server, folk, call, held, link, speaking, fire = false, Modifier.weight(1f).fillMaxHeight())
                Controls(server, call, Modifier.width(352.dp).fillMaxHeight())
            } else Column(Modifier.fillMaxSize()) {
                Folk(server, folk, call, held, link, speaking, fire = tall, Modifier.weight(1f))
                Controls(server, call, Modifier.fillMaxWidth())
            }
        }
    }
}

@Composable
private fun Folk(server: Server, folk: List<VoiceState>, call: CallState, held: Boolean, link: LinkState, speaking: Set<String>, fire: Boolean, modifier: Modifier) {
    val me = server.me?.id
    val others = folk.filter { it.user != me }
    val screens = screensOf(folk)
    LazyColumn(modifier.fillMaxWidth(), contentPadding = PaddingValues(horizontal = S4, vertical = S2), verticalArrangement = Arrangement.spacedBy(S2)) {
        item("state") {
            Column(Modifier.fillMaxWidth().padding(bottom = S3), Arrangement.spacedBy(S1), Alignment.CenterHorizontally) {
                if (fire) Fire(folk.isNotEmpty(), folk.any { it.user in speaking }, Modifier.padding(bottom = S2))
                Say(call.line(server, held), Modifier.semantics { liveRegion = LiveRegionMode.Polite }, BodyStrong, if (call.status == CallStatus.CONNECTED && !held) look.live else look.text2, TextAlign.Center)
                if (call.status == CallStatus.CONNECTED) Link(link)
            }
        }
        if (screens.isNotEmpty()) item("screens") { Screens(server, screens, here = true, speaking, Modifier.padding(bottom = S3)) }
        val filmed = filmed(server, folk)
        if (filmed.isNotEmpty()) item("cameras") { Cameras(server, filmed, speaking, alone = filmed.size == 1, Modifier.padding(bottom = S3)) }
        folk.firstOrNull { it.user == me }?.let { item(it.user) { Someone(server, it, it.user in speaking, self = true) } }
        items(others, key = { it.user }) { Someone(server, it, it.user in speaking, self = false) }
        if (others.isEmpty()) item("alone") {
            Say(t("android.call.alone"), Modifier.fillMaxWidth().padding(S4), Small, look.text3, TextAlign.Center)
        }
    }
}

/** Someone in the call: what is said of them, and how loud they are here. */
@Composable
private fun Someone(server: Server, o: VoiceState, speaking: Boolean, self: Boolean) {
    val app = app
    val settings by app.store.settings.collectAsStateWithLifecycle()
    val name = server.nameOf(o.user)
    val mark = markOf(server, o)
    val percent = (settings.volumeOf(o.user) * 100).roundToInt()
    Column(Modifier.fillMaxWidth().clip(RoundedCornerShape(RadiusL)).background(look.surfaceSide)) {
        Row(
            Modifier.fillMaxWidth().press({ app.nav.up(Place.Person(server.address, o.user)) }, radius = RadiusL).padding(start = S3, end = S4, top = S3, bottom = if (self) S3 else 0.dp),
            Arrangement.spacedBy(S3), Alignment.CenterVertically,
        ) {
            Face(server, o.user, 44.dp, speaking)
            Column(Modifier.weight(1f)) {
                Say(if (self) t("people.nameYou", "name" to name) else name, style = BodyStrong, lines = 1)
                if (mark != null) Row(horizontalArrangement = Arrangement.spacedBy(S1), verticalAlignment = Alignment.CenterVertically) {
                    Icon(mark.icon, size = 14.dp, color = look.text3)
                    Say(if (mark.icon == "screen" && o.title != null) t("voice.title.short", "title" to isolated(o.title)) else mark.words, style = Small, color = look.text3, lines = 1)
                }
            }
            if (!self) Say(t("voice.tile.percent", "percent" to percent), Modifier.clearAndSetSemantics { }, Small, if (percent == 100) look.text3 else look.text2)
        }
        if (!self) Slider(
            settings.volumeOf(o.user), { app.setVolume(o.user, it) },
            t("sidebar.volume.label", "name" to name, "percent" to percent),
            Modifier.padding(horizontal = S2), 0f..MAX_VOLUME, notch = 1f,
        )
    }
}

private enum class Quality(val bars: Int, val key: String) {
    GOOD(3, "android.call.link.good"),
    WEAK(2, "android.call.link.weak"),
    BAD(1, "android.call.link.bad"),
}

/** How well a call can go over this: what is lost is heard sooner than what is late. Null while nothing is known. */
private fun quality(link: LinkState): Quality? {
    val rtt = link.rtt?.takeIf { it.isFinite() && it >= 0 }
    val loss = listOfNotNull(link.lossUp, link.lossDown).filter { it.isFinite() }.maxOrNull()
    if (rtt == null && loss == null) return null
    return when {
        (rtt ?: 0f) > 400 || (loss ?: 0f) > 0.1f -> Quality.BAD
        (rtt ?: 0f) > 200 || (loss ?: 0f) > 0.03f -> Quality.WEAK
        else -> Quality.GOOD
    }
}

@Composable
private fun Link(link: LinkState) {
    val q = quality(link) ?: return
    val ink = if (q == Quality.BAD) look.danger else look.text2
    Row(horizontalArrangement = Arrangement.spacedBy(S2), verticalAlignment = Alignment.CenterVertically) {
        Row(horizontalArrangement = Arrangement.spacedBy(2.dp), verticalAlignment = Alignment.Bottom) {
            for (n in 1..3) Box(Modifier.size(3.dp, (4 * n).dp).clip(RoundedCornerShape(1.dp)).background(if (n <= q.bars) ink else look.fillHover))
        }
        val ping = link.rtt?.takeIf { it.isFinite() && it >= 0 }?.let { " · ${it.roundToInt().coerceAtMost(9999)} ms" } ?: ""
        Say(t(q.key) + ping, style = Small, color = if (q == Quality.BAD) ink else look.text3)
    }
}

/** Below, under the thumb. */
@Composable
private fun Controls(server: Server, call: CallState, modifier: Modifier) {
    val app = app
    val settings by app.store.settings.collectAsStateWithLifecycle()
    val haptics = LocalHapticFeedback.current
    val routes by app.phone.routes.collectAsStateWithLifecycle()
    val quiet = call.silenced(server)
    val push = settings.mode == "ptt" && quiet == null
    fun toggled(on: Boolean) = haptics.performHapticFeedback(if (on) HapticFeedbackType.ToggleOn else HapticFeedbackType.ToggleOff)
    val buttons = buildList<@Composable (Modifier) -> Unit> {
        add { m ->
            Large(
                if (call.muted || quiet != null) "mic-off" else "mic", t("android.call.mic"),
                when (quiet) {
                    Silenced.CHANNEL -> t("sidebar.voice.listenOnly")
                    Silenced.MODERATOR -> t("sidebar.occupant.mutedByModerator")
                    null -> t(if (call.muted) "sidebar.voice.unmute" else "sidebar.voice.mute")
                },
                { toggled(call.muted); app.muteVoice(!call.muted) }, m, off = call.muted, enabled = quiet == null,
            )
        }
        add { m ->
            Large(
                if (call.deafened) "headphones-off" else "headphones", t("android.call.sound"), t(if (call.deafened) "sidebar.voice.undeafen" else "sidebar.voice.deafen"),
                { toggled(call.deafened); app.core.voice.deafen(!call.deafened) }, m, off = call.deafened,
            )
        }
        // Between two short names, since its own is long and may stand out over its place.
        if (routes.all.size > 1) add { m -> RouteButton(routes, m) }
        if (server.has("sound")) add { m -> Large("music", t("android.call.sounds"), t("sidebar.voice.soundboard"), { app.nav.up(Place.Soundboard(call.server)) }, m) }
        add { m ->
            Large("hangup", t("android.call.leave"), t("sidebar.voice.leave"), { haptics.performHapticFeedback(HapticFeedbackType.Confirm); app.core.voice.leave() }, m, end = true)
        }
    }
    Column(
        modifier.padding(S2).clip(RoundedCornerShape(RadiusL)).background(look.surfaceRail).verticalScroll(rememberScrollState()).padding(S3),
        Arrangement.spacedBy(S3, Alignment.CenterVertically),
    ) {
        if (push) Talk(call)
        Row(Modifier.fillMaxWidth()) { for (b in buttons) b(Modifier.weight(1f)) }
    }
}

/** A round button with its name below. [off]: what it stands for is switched off. */
@Composable
private fun Large(icon: String, name: String, label: String, onClick: () -> Unit, modifier: Modifier, off: Boolean = false, end: Boolean = false, enabled: Boolean = true, waits: Boolean = false) {
    val ground = if (end) look.danger else if (off) look.dangerSoft else look.fill
    val ink = if (end) look.onDanger else if (off) look.danger else if (waits) look.text3 else look.text
    Column(modifier, Arrangement.spacedBy(S1), Alignment.CenterHorizontally) {
        Box(
            Modifier.size(56.dp).press(onClick, enabled, 28.dp, ground, if (end) look.danger.copy(alpha = 0.8f) else look.fillHover, label), Alignment.Center,
        ) { Icon(icon, size = 24.dp, color = ink) }
        // Large writing does not fit below them, and two rows of buttons would leave no room for the people.
        if (LocalDensity.current.fontScale <= 1.15f) Say(name, Modifier.wrapContentWidth(unbounded = true).clearAndSetSemantics { }, Small, look.text2, TextAlign.Center, lines = 1)
    }
}

/**
 * Where the call is heard, by the name of it. Of two places a tap takes the other one; of more it
 * asks which. It stands back while the phone is still on its way there (Bluetooth connects).
 */
@Composable
private fun RouteButton(routes: Routes, modifier: Modifier) {
    val to = routes.wanted ?: routes.used
    Large("speaker", to?.let { t(it.kind.word) } ?: t("android.call.route"), routes.label(), nextRoute(routes), modifier, waits = routes.used != to)
}

/** The same without its name, for the panel. */
@Composable
fun RouteIcon() {
    val app = app
    val routes by app.phone.routes.collectAsStateWithLifecycle()
    if (routes.all.size > 1) IconButton("speaker", routes.label(), nextRoute(routes))
}

private fun Routes.label() = t("android.call.route") + ((wanted ?: used)?.let { ": " + it.title() } ?: "")

/** Of two places the other one, of more the question which. */
@Composable
private fun nextRoute(routes: Routes): () -> Unit {
    val app = app
    val haptics = LocalHapticFeedback.current
    return {
        haptics.performHapticFeedback(HapticFeedbackType.ToggleOn)
        val other = routes.all.singleOrNull { it != (routes.wanted ?: routes.used) }
        if (routes.all.size == 2 && other != null) app.phone.pick(other) else app.nav.up(Place.Routes)
    }
}

/** What a place is called: a Bluetooth device by the name it gives itself. */
private fun Route.title() = if (name.isEmpty()) t(kind.word) else name

/** Where the call is to be heard, where there are more than two places. */
@Composable
fun BoxScope.RoutesSheet() {
    val app = app
    val routes by app.phone.routes.collectAsStateWithLifecycle()
    // The call ended, or the phone took it: there is nothing to choose.
    LaunchedEffect(routes.all.isEmpty()) { if (routes.all.isEmpty()) app.nav.down() }
    Sheet(app.nav::down, t("android.call.route")) {
        SheetBody {
            for (route in routes.all) {
                val on = route == (routes.wanted ?: routes.used)
                Row(
                    Modifier.fillMaxWidth().press({ app.phone.pick(route); app.nav.down() }, role = Role.RadioButton, ground = if (on) look.fill else Color.Transparent)
                        .semantics { selected = on }.heightIn(min = HRow).padding(horizontal = S3, vertical = S2),
                    Arrangement.spacedBy(S3), Alignment.CenterVertically,
                ) {
                    Column(Modifier.weight(1f)) {
                        Say(route.title(), lines = 1)
                        if (route.name.isNotEmpty()) Say(t(route.kind.word), style = Small, color = look.text3)
                    }
                    if (on) Icon("check", color = look.accent)
                }
            }
        }
    }
}

/** Push to talk: held, the others hear. While muted it says that it does nothing. */
@Composable
private fun Talk(call: CallState) {
    val held = remember { mutableStateOf(false) }
    val on = held.value && !call.muted
    Row(
        Modifier.fillMaxWidth().heightIn(min = 72.dp).clip(RoundedCornerShape(RadiusL))
            .background(if (on) look.accent else look.fill)
            .then(if (call.muted) Modifier else Modifier.talk(held)).padding(S3),
        Arrangement.spacedBy(S2, Alignment.CenterHorizontally), Alignment.CenterVertically,
    ) {
        val ink = if (on) look.onAccent else if (call.muted) look.text3 else look.text
        Icon(if (call.muted) "mic-off" else "mic", size = 24.dp, color = ink)
        Say(if (call.muted) t("sidebar.voice.stateMuted") else if (on) t("android.call.talking") else t("android.call.talk"), style = BodyStrong, color = ink)
    }
}
