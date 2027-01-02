package de.schatter.android.ui.shell

import androidx.compose.foundation.Image
import androidx.compose.foundation.background
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.BoxScope
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.PaddingValues
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxHeight
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.navigationBarsPadding
import androidx.compose.foundation.layout.offset
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.statusBarsPadding
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.LazyItemScope
import androidx.compose.foundation.lazy.LazyListScope
import androidx.compose.foundation.lazy.items
import androidx.compose.foundation.lazy.rememberLazyListState
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.key
import androidx.compose.runtime.remember
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.draw.rotate
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.layout.ContentScale
import androidx.compose.ui.platform.testTag
import androidx.compose.ui.semantics.CustomAccessibilityAction
import androidx.compose.ui.semantics.LiveRegionMode
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.customActions
import androidx.compose.ui.semantics.heading
import androidx.compose.ui.semantics.liveRegion
import androidx.compose.ui.semantics.selected
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.semantics.stateDescription
import androidx.compose.ui.unit.dp
import androidx.lifecycle.compose.collectAsStateWithLifecycle
import de.schatter.android.AppState
import de.schatter.android.core.CallState
import de.schatter.android.core.Channel
import de.schatter.android.core.ChannelKind
import de.schatter.android.core.Role
import de.schatter.android.core.Server
import de.schatter.android.core.VoiceState
import de.schatter.android.core.isEncrypted
import de.schatter.android.ui.Nav.Drawer
import de.schatter.android.ui.Place
import de.schatter.android.ui.Words
import de.schatter.android.ui.app
import de.schatter.android.ui.parts.Avatar
import de.schatter.android.ui.parts.Bar
import de.schatter.android.ui.parts.Button
import de.schatter.android.ui.parts.Count
import de.schatter.android.ui.parts.Dot
import de.schatter.android.ui.parts.Icon
import de.schatter.android.ui.parts.IconButton
import de.schatter.android.ui.parts.Kind
import de.schatter.android.ui.parts.Label
import de.schatter.android.ui.parts.Say
import de.schatter.android.ui.parts.picture
import de.schatter.android.ui.parts.press
import de.schatter.android.ui.t
import de.schatter.android.ui.theme.*
import de.schatter.android.ui.tn
import de.schatter.android.ui.voice.VoicePanel
import kotlinx.coroutines.launch
import java.text.Collator

/** The channels of a server, or the conversations (client/src/components/Sidebar.svelte). */
@Composable
fun Sidebar(servers: List<Server>, server: Server?) {
    val app = app
    val nav = app.nav
    Column(Modifier.fillMaxHeight().background(look.surfaceSide).statusBarsPadding().navigationBarsPadding()) {
        Bar(Modifier.padding(start = S1)) {
            when {
                nav.dms -> {
                    Say(t("sidebar.section.directMessages"), Modifier.weight(1f).padding(start = S3).semantics { heading() }, BodyStrong, lines = 1)
                    if (servers.any(::canWrite)) IconButton("plus", t("sidebar.dm.new"), { nav.up(Place.NewDm) })
                }
                server != null -> Row(
                    Modifier.weight(1f).press({ nav.up(Place.ServerMenu(server.address)) }).heightIn(min = Touch).padding(horizontal = S3),
                    Arrangement.spacedBy(S2), Alignment.CenterVertically,
                ) {
                    Say(server.name, Modifier.weight(1f), BodyStrong, lines = 1)
                    Icon("chevron", size = 16.dp, color = look.text3)
                }
                else -> Say("Schatter", Modifier.padding(start = S3), BodyStrong)
            }
        }
        Box(Modifier.weight(1f).fillMaxWidth()) {
            if (nav.dms) Conversations(servers)
            else if (server != null) key(server.address) { Channels(server) }
        }
        VoicePanel()
        Me(server)
    }
}

/** The server's picture and its channels, those of a voice channel with who is in it below them. */
@Composable
private fun Channels(server: Server) {
    val app = app
    val settings by app.store.settings.collectAsStateWithLifecycle()
    val call by app.core.call.collectAsStateWithLifecycle()
    val list = rememberLazyListState()
    val moving = rememberMoving(list, server.address)
    // A server may say the same channel twice; a list that is keyed by them may not.
    val channels = remember(server.channels) { server.channels.distinctBy { it.id } }
    val text = channels.filter { it.kind == ChannelKind.TEXT }
    val voice = channels.filter { it.kind == ChannelKind.VOICE }
    LaunchedEffect(text, voice) { moving.agreed(text.map { it.id }); moving.agreed(voice.map { it.id }) }
    val inside = remember(server.voice, server.members, server.former) { occupants(server) }
    val icon = picture(server, "icon", server.info?.icon)

    LazyColumn(Modifier.fillMaxWidth(), list, PaddingValues(start = S2, end = S2, bottom = S4)) {
        // Part of what scrolls, unlike on a desk: a phone held sideways has no height to give away.
        if (icon != null) item("banner") {
            val folded = settings.bannerFolded
            Box(
                Modifier.fillMaxWidth()
                    .press({ app.store.set { it.copy(bannerFolded = !folded) } }, label = t(if (folded) "sidebar.banner.show" else "sidebar.banner.hide")),
                Alignment.Center,
            ) {
                if (!folded) Image(icon, null, Modifier.fillMaxWidth().heightIn(max = 320.dp), contentScale = ContentScale.FillWidth)
                else Box(Modifier.fillMaxWidth().heightIn(min = Touch), Alignment.Center) {
                    Box(Modifier.fillMaxWidth().background(look.fill, RoundedCornerShape(RadiusS)), Alignment.Center) { Icon("chevron", size = 16.dp, color = look.text3) }
                }
            }
        }
        // The server lists such a phone no encrypted channels: without a word they would just not be there.
        if (server.enc.out == "removed") item("removed") {
            Notice(t("encrypted.ownGone"), t("encrypted.own"), "encrypted-removed") { app.nav.to(Place.Settings("profile")) }
        }
        for (gone in server.enc.channels.filter { it.missing }) item("missing ${gone.channel}") {
            Notice(t("encrypted.missing", "name" to gone.name.ifEmpty { gone.channel.take(8) }), t("encrypted.missingForget"), "encrypted-missing") { askForget(app, server, gone) }
        }
        section(server, ChannelKind.TEXT, text, moving) { c -> TextRow(server, c, text, moving) }
        section(server, ChannelKind.VOICE, voice, moving, below = { c ->
            // While one is carried the people are out of the way.
            if (moving.id == null) items(inside[c.id].orEmpty(), key = { "in " + it.user }) { Occupant(server, it, call) }
        }) { c -> VoiceRow(server, c, voice, moving, call) }
    }
}

/** What has to be heard of encrypted channels before the list begins, and what to do about it. */
@Composable
private fun Notice(text: String, go: String, tag: String, onClick: () -> Unit) = Column(
    Modifier.fillMaxWidth().padding(vertical = S1).clip(RoundedCornerShape(RadiusS)).background(look.dangerSoft).padding(S3).testTag(tag),
    Arrangement.spacedBy(S2),
) {
    Say(text, Modifier.semantics { liveRegion = LiveRegionMode.Polite }, Small)
    Button(go, onClick, kind = Kind.QUIET)
}

/** Who is in which voice channel, by name as the language sorts them. */
private fun occupants(server: Server): Map<String, List<VoiceState>> {
    val by = Collator.getInstance(Words.locale)
    return server.voice.values.filter { it.channel != null }.sortedWith { a, b -> by.compare(server.nameOf(a.user), server.nameOf(b.user)) }.groupBy { it.channel!! }
}

private fun LazyListScope.section(
    server: Server, kind: ChannelKind, same: List<Channel>, moving: Moving,
    below: LazyListScope.(Channel) -> Unit = {}, row: @Composable LazyItemScope.(Channel) -> Unit,
) {
    val makes = server.ready && server.atLeast(Role.ADMIN)
    // To a guest who sees none, the heading would say that there is something.
    if (same.isEmpty() && !makes) return
    val word = if (kind == ChannelKind.TEXT) "text" else "voice"
    item(word) {
        val nav = app.nav
        Row(Modifier.fillMaxWidth().padding(top = S2).heightIn(min = if (makes) Touch else 36.dp), verticalAlignment = Alignment.CenterVertically) {
            Label(t("sidebar.section.$word"), Modifier.weight(1f).padding(start = S3).semantics { heading() })
            if (makes) IconButton(
                "plus", t(if (kind == ChannelKind.TEXT) "sidebar.channel.newText" else "sidebar.channel.newVoice"),
                { nav.to(Place.ChannelSettings(server.address, null, kind)) }, size = 18.dp, color = look.text3,
            )
        }
    }
    // As someone carries them, or as they stand.
    val order = moving.order?.takeIf { o -> o.size == same.size && same.all { it.id in o } }
    val shown = if (order == null) same else same.sortedBy { order.indexOf(it.id) }
    for (c in shown) {
        item(c.id) { row(c) }
        below(c)
    }
}

@Composable
private fun LazyItemScope.TextRow(server: Server, c: Channel, same: List<Channel>, moving: Moving) =
    ChannelRow(server, c, same, moving) {
        // The lock stands for an encrypted channel alone, by its id: whatever else a server says of a channel looks otherwise.
        val lock = t("encrypted.lock")
        if (isEncrypted(c.id)) Icon("lock", Modifier.semantics { contentDescription = lock }, 18.dp, look.accent)
        else Icon(if (c.restricted) "eye-off" else "hash", size = 18.dp, color = look.text3)
    }

@Composable
private fun LazyItemScope.VoiceRow(server: Server, c: Channel, same: List<Channel>, moving: Moving, call: CallState) {
    val here = call.on && call.server == server.address && call.channel == c.id
    ChannelRow(server, c, same, moving) { Icon("speaker", size = 18.dp, color = if (here) look.live else look.text3) }
}

@Composable
private fun LazyItemScope.ChannelRow(server: Server, c: Channel, same: List<Channel>, moving: Moving, glyph: @Composable () -> Unit) {
    val app = app
    val scope = app.scope
    val on = !app.nav.dms && app.channelOf(server) == c.id
    val mentions = if (server.hasChat(c)) c.mentions.coerceAtLeast(0) else 0
    val new = server.unread(c)
    val menu = { app.nav.up(Place.ChannelMenu(server.address, c.id)) }
    val moves = mayMove(server)
    val held = moving.id == c.id
    val said = when {
        mentions > 0 -> tn("sidebar.mentions", mentions)
        new -> t("sidebar.unread")
        else -> null
    }
    val up = t("dialogs.channel.moveUp")
    val down = t("dialogs.channel.moveDown")
    val steps = if (!moves) Modifier else Modifier.semantics {
        fun step(by: Int): Boolean {
            val ids = same.map { it.id }.toMutableList()
            val to = ids.indexOf(c.id) + by
            if (to !in ids.indices) return false
            ids.remove(c.id)
            ids.add(to, c.id)
            scope.launch { move(app, server.address, same, ids, c.id) }
            return true
        }
        customActions = listOf(CustomAccessibilityAction(up) { step(-1) }, CustomAccessibilityAction(down) { step(1) })
    }
    val place = if (held || LocalCalm.current || moving.id == null) Modifier else Modifier.animateItem(fadeInSpec = null, fadeOutSpec = null)
    Row(
        place.carried(moving, c.id).fillMaxWidth().then(steps)
            .press({ app.open(server.address, c.id) }, ground = if (held) look.fillHover else if (on) look.fill else Color.Transparent, onLong = if (moves) null else menu)
            .semantics { selected = on; if (said != null) stateDescription = said }
            .then(if (moves) Modifier.movable(moving, server, same, c.id, t("sidebar.user.menu"), menu) else Modifier)
            .heightIn(min = HRow).padding(horizontal = S3),
        Arrangement.spacedBy(S2), Alignment.CenterVertically,
    ) {
        glyph()
        Row(Modifier.weight(1f), Arrangement.spacedBy(S2), Alignment.CenterVertically) {
            Say(c.name, Modifier.weight(1f, fill = false), color = if (on || new || mentions > 0) look.text else look.text2, lines = 1)
            // In guest mode the members are told where guests read and listen along.
            if (c.guests && server.info?.guests == true && server.has("guests") && !server.isGuest) {
                val hint = t("sidebar.channel.guestsHint")
                Icon("users", Modifier.semantics { contentDescription = hint }, 14.dp, look.text3)
            }
        }
        if (mentions > 0) Count(mentions, more = server.encrypted(c.id)?.more == true) else if (new) Dot()
    }
}

/** Someone in a voice channel: whether they speak, are heard, and share a screen. */
@Composable
private fun Occupant(server: Server, v: VoiceState, call: CallState) {
    val app = app
    val nav = app.nav
    val speaking by app.core.speaking.collectAsStateWithLifecycle()
    val settings by app.store.settings.collectAsStateWithLifecycle()
    val here = call.on && call.server == server.address && call.channel == v.channel
    val name = server.nameOf(v.user)
    val quiet = quietly(server, v)
    val title = v.title?.takeIf { v.screen && it.isNotBlank() }
    Row(Modifier.fillMaxWidth().padding(start = S5), verticalAlignment = Alignment.CenterVertically) {
        Row(
            Modifier.weight(1f).press({ nav.up(Place.Person(server.address, v.user)) }).heightIn(min = Touch).padding(start = S2, end = S3)
                .semantics { listOfNotNull(quiet?.second, if (v.screen) "sidebar.occupant.sharing" else null, if (v.camera) "sidebar.occupant.camera" else null).takeIf { it.isNotEmpty() }?.let { s -> stateDescription = s.joinToString(", ") { t(it) } } },
            Arrangement.spacedBy(S2), Alignment.CenterVertically,
        ) {
            Avatar(server, v.user, 24.dp, speaking = here && v.user in speaking, faces = settings.faces)
            Column(Modifier.weight(1f)) {
                Say(name, style = Small, color = look.text2, lines = 1)
                // What they say their screen shows: words of theirs, set apart from the ones around them.
                if (title != null) Say(t("voice.title.short", "title" to "\u2068$title\u2069"), style = Small, color = look.text3, lines = 1)
            }
            if (quiet != null) Icon(quiet.first, size = 14.dp, color = look.text3)
            if (v.screen && !(here && v.user != server.me?.id)) Icon("screen", size = 16.dp, color = look.text3)
            if (v.camera && !(here && v.user != server.me?.id)) Icon("camera", size = 16.dp, color = look.text3)
        }
        if (v.screen && here && v.user != server.me?.id) {
            val watching = v.user in call.watching
            IconButton("screen", t(if (watching) "sidebar.screen.stopWatching" else "sidebar.screen.watch", "name" to name), {
                // The page asks for the screen itself.
                if (watching) app.core.voice.watch(v.user, false)
                else {
                    nav.drawer = Drawer.NONE
                    nav.to(Place.Screen(v.user))
                }
            }, color = if (watching) look.accent else look.text2, size = 18.dp)
        }
        if (v.camera && here && v.user != server.me?.id) {
            val watching = v.cameraKey in call.watching
            IconButton("camera", t(if (watching) "voice.camera.stop" else "voice.camera.watch", "name" to name), {
                if (watching) app.core.voice.watch(v.cameraKey, false)
                else {
                    nav.drawer = Drawer.NONE
                    nav.to(Place.Screen(v.cameraKey))
                }
            }, color = if (watching) look.accent else look.text2, size = 18.dp)
        }
    }
}

/** Why someone is not heard, or hears nobody: an icon, and the words for it. */
private fun quietly(server: Server, v: VoiceState): Pair<String, String>? {
    // A server from before `listen_only` says `gagged` for both; of oneself one knows which it is.
    val ours = v.user == server.me?.id && v.channel != null && !server.can("speak", v.channel)
    return when {
        v.listenOnly || ours -> "mic-off" to "sidebar.occupant.listenOnly"
        v.gagged -> "mic-off" to "sidebar.occupant.mutedByModerator"
        v.deafened -> "headphones-off" to "sidebar.occupant.deafened"
        v.muted -> "mic-off" to "sidebar.occupant.muted"
        else -> null
    }
}

/** Who one is here, and what belongs to oneself. */
@Composable
private fun Me(server: Server?) {
    val app = app
    val nav = app.nav
    val settings by app.store.settings.collectAsStateWithLifecycle()
    val identities by app.identities.collectAsStateWithLifecycle()
    val speaking by app.core.speaking.collectAsStateWithLifecycle()
    val id = server?.me?.id ?: identities.firstOrNull()?.id ?: return
    val name = server?.me?.name ?: identities.firstOrNull()?.name ?: return
    val quiet = if (settings.dnd) t("sidebar.user.dndOn") else null
    Row(Modifier.fillMaxWidth().padding(S2), Arrangement.spacedBy(S1), Alignment.CenterVertically) {
        val label = "$name, ${t("sidebar.user.settings")}"
        Row(
            Modifier.weight(1f).press({ nav.to(Place.Settings()) }, label = label).semantics { if (quiet != null) stateDescription = quiet }
                .heightIn(min = 48.dp).padding(horizontal = S2),
            Arrangement.spacedBy(S3), Alignment.CenterVertically,
        ) {
            Box {
                Avatar(server, id, 32.dp, speaking = id in speaking, faces = settings.faces)
                if (quiet != null) Dnd()
            }
            Say(name, Modifier.weight(1f), lines = 1)
        }
        IconButton("more", t("sidebar.user.menu"), { nav.up(Place.UserMenu) })
        if (server != null && collects(server)) {
            val waiting = waiting(server)
            Box {
                IconButton("case", if (waiting > 0) tn("sidebar.user.collectionWaiting", waiting) else t("sidebar.user.collection"), { nav.to(Place.Collection(server.address)) })
                if (waiting > 0) Box(Modifier.align(Alignment.TopEnd).background(look.surfaceSide, CircleShape).padding(2.dp)) { AsDrawn { Count(waiting) } }
            }
        }
    }
}

/** Do not disturb: a disc with a bar in it, on the corner of one's picture. */
@Composable
private fun BoxScope.Dnd() = Box(
    Modifier.align(Alignment.BottomEnd).offset(4.dp, 4.dp).size(16.dp).background(look.surfaceSide, CircleShape).padding(2.dp).background(look.danger, CircleShape),
    Alignment.Center,
) { Box(Modifier.size(6.dp, 2.dp).background(look.onDanger)) }

/** Whether there are cases on a server at all, on or off. */
internal fun collects(s: Server) = s.ready && s.has("cases_switch")
/** Cases that wait to be opened. */
internal fun waiting(s: Server) = if (s.has("cases")) s.cases?.n?.coerceIn(0, 9999) ?: 0 else 0
