package de.schatter.android.ui.people

import de.schatter.android.core.casesOn
import de.schatter.android.ui.cards.SkinBand
import android.content.ClipData
import android.content.ClipboardManager
import android.os.Build
import androidx.compose.foundation.background
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.BoxScope
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.ColumnScope
import androidx.compose.foundation.layout.ExperimentalLayoutApi
import androidx.compose.foundation.layout.FlowRow
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.foundation.text.KeyboardOptions
import androidx.compose.foundation.verticalScroll
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.draw.rotate
import androidx.compose.ui.layout.Layout
import androidx.compose.ui.semantics.clearAndSetSemantics
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.heading
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.input.KeyboardType
import androidx.compose.ui.text.style.TextAlign
import androidx.compose.ui.unit.Constraints
import androidx.compose.ui.unit.dp
import androidx.lifecycle.Lifecycle
import androidx.lifecycle.compose.LocalLifecycleOwner
import androidx.lifecycle.compose.collectAsStateWithLifecycle
import androidx.lifecycle.repeatOnLifecycle
import de.schatter.android.AppState
import de.schatter.android.core.Role
import de.schatter.android.core.Server
import de.schatter.android.ui.Place
import de.schatter.android.ui.app
import de.schatter.android.ui.contactName
import de.schatter.android.ui.fingerprint
import de.schatter.android.ui.parts.Avatar
import de.schatter.android.ui.parts.Button
import de.schatter.android.ui.parts.Count
import de.schatter.android.ui.parts.Field
import de.schatter.android.ui.parts.Icon
import de.schatter.android.ui.parts.Kind
import de.schatter.android.ui.parts.Label
import de.schatter.android.ui.parts.MenuItem
import de.schatter.android.ui.parts.Say
import de.schatter.android.ui.parts.Sheet
import de.schatter.android.ui.parts.Toggle
import de.schatter.android.ui.parts.press
import de.schatter.android.ui.said
import de.schatter.android.ui.t
import de.schatter.android.ui.theme.*
import de.schatter.android.ui.tn
import kotlinx.coroutines.delay
import kotlinx.coroutines.flow.onSubscription
import kotlinx.coroutines.launch
import kotlinx.serialization.json.JsonObjectBuilder
import kotlinx.serialization.json.put
import kotlinx.serialization.json.putJsonArray
import kotlin.math.roundToInt

private val BAND = 104.dp
private val FACE = 72.dp
private val CHECK = 20.dp
/** How often the details are asked for anew while they are open, as in the web client. */
private const val ASK_EVERY = 4000L

/** What someone is doing, in a line; [live]: it is of now, in a call. */
data class Doing(val text: String, val live: Boolean)

/** The first of these that holds: in voice, no member any more, not connected, idle, online. */
fun statusOf(server: Server, user: String, speaking: Boolean = false, idle: Long = 0): Doing {
    val voice = server.voice[user]
    if (voice?.channel != null) {
        val channel = server.channel(voice.channel)?.name ?: return Doing(t("people.status.voice"), true)
        val key = if (voice.screen) "people.status.sharing" else if (speaking) "people.status.speaking" else "people.status.inVoice"
        return Doing(t(key, "channel" to channel), true)
    }
    val member = server.members[user] ?: return Doing(t("people.status.gone"), false)
    if (!member.online) return Doing(t("people.status.notConnected"), false)
    return Doing(if (idle >= 60_000) t("people.status.idle", "time" to formatSpan(idle)) else t("people.status.online"), false)
}

/**
 * A person's card and, under it, their menu (client/src/components/PersonCard.svelte): what one
 * does often comes first; what one does seldom, and what can hurt, is folded away below.
 */
@Composable
fun BoxScope.PersonSheet(server: String, user: String) {
    val app = app
    val servers by app.core.servers.collectAsStateWithLifecycle()
    val s = servers.firstOrNull { it.address == server }
    // The server was taken off the list while its member's card was open.
    if (s == null) return LaunchedEffect(Unit) { app.nav.down() }
    val rights = s.rights(user)
    val name = s.nameOf(user)
    var details by remember { mutableStateOf(false) }
    val seen = presence(s, user, rights, details)

    Sheet(app.nav::down, t("people.card.label", "name" to name), heading = false) {
        Column(Modifier.weight(1f, fill = false).verticalScroll(rememberScrollState()).padding(top = S1, bottom = S4)) {
            Card(s, user, name, rights, seen)
            Column(Modifier.padding(top = S3)) {
                if (rights.details) {
                    Fold(t("people.connection"), "sliders", details) { details = !details }
                    if (details) Details(s, user, rights, seen)
                }
                KeyItem(user)
                if (rights.groups) Groups(s, user)
                if (!rights.self) ContactItem(user, name)
                if (rights.block) {
                    val blocked = user in s.blocked
                    MenuItem(t(if (blocked) "people.unblock" else "people.block"), {
                        app.nav.down()
                        app.core.ask(server, "block") { put("user", user); put("on", !blocked) }
                    }, "x")
                }
                if (rights.gift) MenuItem(t("people.giveCases"), { app.nav.up(Place.GiftCases(server, user)) }, "case")
                if (rights.roles.isNotEmpty() || rights.bot || rights.moderate) Moderation(s, user, rights)
            }
        }
    }
}

/** Saves someone as a contact, or lets go of them: on this phone and for its owner alone, so nothing is sent. */
@Composable
internal fun ContactItem(user: String, name: String, then: () -> Unit = {}) {
    val app = app
    val contacts by app.store.contacts.collectAsStateWithLifecycle()
    val saved = user in contacts
    MenuItem(t(if (saved) "people.removeContact" else "people.saveContact"), {
        then()
        if (!app.store.contact(user, if (saved) null else name)) app.nav.remark = if (saved) "people.contactNotRemoved" else "people.contactNotKept"
    }, if (saved) "x" else "check")
}

/** Does what a moderator does and closes the card; what the server says against it is shown as a remark. */
private fun AppState.moderate(server: String, k: String, fields: JsonObjectBuilder.() -> Unit) {
    nav.down()
    scope.launch { core.act(server, k, fields)?.let { nav.remark = it.ifEmpty { "core.conn.noResponse" } } }
}

// ------------------------------------------------------------------- the card

@OptIn(ExperimentalLayoutApi::class)
@Composable
private fun Card(server: Server, user: String, name: String, rights: Rights, seen: Seen?) {
    val app = app
    val member = server.members[user]
    val call by app.core.call.collectAsStateWithLifecycle()
    val talking by app.core.speaking.collectAsStateWithLifecycle()
    val contacts by app.store.contacts.collectAsStateWithLifecycle()
    val voice = server.voice[user]
    // In the call they are in: how loud they are is ours to set, and we know when they speak.
    val together = call.on && call.server == server.address && voice?.channel != null && voice.channel == call.channel
    val speaking = together && user in talking
    val status = statusOf(server, user, speaking, seen?.idle ?: 0)
    Box(Modifier.padding(horizontal = S4)) {
        SkinBand(server, user, Modifier.fillMaxWidth().height(BAND).clip(RoundedCornerShape(Radius)))
        Row(Modifier.padding(start = S3, top = BAND - FACE / 2), Arrangement.spacedBy(S3)) {
            // It rides the lower edge of the picture, cut out of it by a ring of the ground.
            Box(Modifier.background(look.surface, CircleShape).padding(3.dp)) {
                Avatar(server, user, FACE, speaking = speaking, dim = member != null && !member.online)
            }
            Column(Modifier.weight(1f).padding(top = FACE / 2 + S2)) {
                // The check has a place at the edge that is kept free without one too: no name
                // reaches it, so what stands there is the app's word and not the name's.
                Row(horizontalArrangement = Arrangement.spacedBy(S2), verticalAlignment = Alignment.CenterVertically) {
                    Say(if (rights.self) t("people.nameYou", "name" to name) else name, Modifier.weight(1f).semantics { heading() }, Large, lines = 2)
                    if (!rights.self) Box(Modifier.size(CHECK)) { if (user in contacts) ContactCheck() }
                }
                val savedAs = contacts[user].orEmpty()
                if (!rights.self && savedAs.isNotEmpty() && savedAs != contactName(name)) Say(t("people.contactAs", "name" to savedAs), style = Small, color = look.text3, lines = 2)
                Say(fingerprint(user), style = Mono, color = look.text3, lines = 1)
            }
        }
    }
    Column(Modifier.padding(horizontal = S5).padding(top = S3), Arrangement.spacedBy(S3)) {
        val marks = buildList {
            if (member?.bot == true) add(t("people.bot"))
            if (member != null) {
                if ((member.mutedUntil ?: 0) > System.currentTimeMillis()) add(t("people.timedOut"))
                else if (member.role > Role.REGULAR) add(t(roleKey(member.role)))
            }
        }
        val groups = server.groups.filter { member != null && it.id in member.groups }
        if (marks.isNotEmpty() || groups.isNotEmpty()) FlowRow(horizontalArrangement = Arrangement.spacedBy(S2), verticalArrangement = Arrangement.spacedBy(S2)) {
            for (mark in marks) Mark(mark)
            for (g in groups) Mark(g.name) { Swatch(g.color) }
        }
        Say(status.text, color = if (status.live) look.live else look.text2)
        if (rights.self || rights.message || rights.poke) Often(server, user, rights)
        if (together && !rights.self) {
            if (voice.screen) Button(t("sidebar.screen.watchShort"), {
                app.core.voice.watch(user, true)
                app.nav.to(Place.Screen(user))
            }, Modifier.fillMaxWidth(), icon = "screen")
            // The page asks for the camera itself.
            if (voice.camera) Button(t("voice.camera.watch", "name" to name), { app.nav.to(Place.Screen(voice.cameraKey)) }, Modifier.fillMaxWidth(), icon = "camera")
            Volume(user, name)
        }
    }
}

/** One's own mark for a contact. */
@Composable
private fun ContactCheck() = Box(
    Modifier.size(CHECK).background(look.accent, CircleShape).semantics { contentDescription = t("people.contact") }, Alignment.Center,
) { Icon("check", size = 14.dp, color = look.onAccent) }

/** What they are here: a role, a group. Not to be pressed. */
@Composable
private fun Mark(text: String, before: (@Composable () -> Unit)? = null) = Row(
    Modifier.clip(CircleShape).background(look.fill).padding(horizontal = S3, vertical = S1),
    Arrangement.spacedBy(S2), Alignment.CenterVertically,
) {
    before?.invoke()
    Say(text, style = Small, color = look.text2, lines = 1)
}

/** What one does often: write and poke, or on one's own card the way to change it. */
@Composable
private fun Often(server: Server, user: String, rights: Rights) {
    val app = app
    Beside {
        if (rights.self) {
            Button(t("people.editProfile"), { app.nav.to(Place.Settings("profile")) })
            if (server.has("cases_switch")) Box(contentAlignment = Alignment.TopEnd) {
                val waiting = if (server.casesOn) server.cases?.n ?: 0 else 0
                Button(t("people.collection"), { app.nav.to(Place.Collection(server.address)) }, Modifier.fillMaxWidth())
                if (waiting > 0) Box(Modifier.padding(S1).clearAndSetSemantics { contentDescription = tn("cases.waiting", waiting) }) { Count(waiting) }
            }
        } else {
            if (rights.message) Button(t("people.message"), { app.openDm(server.address, user) }, kind = Kind.PRIMARY)
            if (rights.poke) Button(t("people.poke"), { app.nav.instead(Place.Poke(server.address, user)) })
        }
    }
}

/** Buttons beside each other, equally wide; one under the other where one of them would be cut (large type, long words). */
@Composable
internal fun Beside(modifier: Modifier = Modifier, content: @Composable () -> Unit) = Layout(content, modifier.fillMaxWidth()) { buttons, room ->
    val gap = S2.roundToPx()
    val each = (room.maxWidth - gap * (buttons.size - 1)) / maxOf(1, buttons.size)
    val fits = buttons.all { it.maxIntrinsicWidth(Constraints.Infinity) <= each }
    val placed = buttons.map { it.measure(Constraints.fixedWidth(if (fits) each else room.maxWidth)) }
    val height = if (fits) placed.maxOfOrNull { it.height } ?: 0 else placed.sumOf { it.height + gap } - gap
    layout(room.maxWidth, height) {
        var at = 0
        for (p in placed) {
            if (fits) p.placeRelative(at, 0) else p.placeRelative(0, at)
            at += gap + if (fits) each else p.height
        }
    }
}

/** How loud they are for us, from nothing to twice; kept on this phone. */
@Composable
private fun Volume(user: String, name: String) {
    val app = app
    val settings by app.store.settings.collectAsStateWithLifecycle()
    var gain by remember(user) { mutableStateOf((settings.volumes[user] ?: 1f).coerceIn(0f, LOUDEST)) }
    val label = t("sidebar.volume.label", "name" to name, "percent" to (gain * 100).roundToInt())
    Column {
        Label(label)
        Slider(gain, LOUDEST, 0.05f, label, {
            gain = it
            app.core.voice.volume(user, it)
        }) { app.store.set { it.copy(volumes = it.volumes + (user to gain)) } }
    }
}

// ------------------------------------------------------------------- the menu

/** A line of the menu that opens what is under it. */
@Composable
private fun Fold(text: String, icon: String, open: Boolean, toggle: () -> Unit) = Row(
    Modifier.fillMaxWidth().padding(horizontal = S3).press(toggle).folds(open, toggle).heightIn(min = 48.dp).padding(horizontal = S3),
    Arrangement.spacedBy(S4), Alignment.CenterVertically,
) {
    Icon(icon)
    Say(text, Modifier.weight(1f))
    Icon("chevron", Modifier.rotate(if (open) 180f else 0f), 16.dp, look.text3)
}

/** Copies the key; the whole of it stands there, to be compared where a short one is not enough. */
@Composable
private fun KeyItem(user: String) {
    val app = app
    Row(
        Modifier.fillMaxWidth().padding(horizontal = S3).press({
            app.context.getSystemService(ClipboardManager::class.java)?.setPrimaryClip(ClipData.newPlainText(null, user))
            // From Android 13 on the system says so itself.
            if (Build.VERSION.SDK_INT < Build.VERSION_CODES.TIRAMISU) app.nav.remark = "common.copied"
        }).heightIn(min = 48.dp).padding(horizontal = S3, vertical = S2),
        Arrangement.spacedBy(S4),
    ) {
        Icon("copy")
        Column(Modifier.weight(1f)) {
            Say(t("people.copyIdentity"))
            Say(user, style = Mono, color = look.text3)
        }
    }
}

@Composable
private fun Groups(server: Server, user: String) {
    val app = app
    var open by remember { mutableStateOf(false) }
    val theirs = server.members[user]?.groups.orEmpty()
    Fold(t("people.groups"), "users", open) { open = !open }
    if (open) Column(Modifier.padding(start = S6 + S5, end = S5)) {
        // It shows what is so, not what was pressed: the server may refuse.
        for (g in server.groups) Row(Modifier.fillMaxWidth(), Arrangement.spacedBy(S3), Alignment.CenterVertically) {
            Swatch(g.color)
            Toggle(g.name, g.id in theirs, { on ->
                app.scope.launch {
                    app.core.act(server.address, "group_member") { put("group", g.id); put("user", user); put("on", on) }?.let { app.nav.remark = it }
                }
            })
        }
    }
}

/** What takes standing here to do. The heavier things have a page that asks how long and why. */
@Composable
private fun Moderation(server: Server, user: String, rights: Rights) {
    val app = app
    val at = server.address
    val member = server.members[user] ?: return
    var open by remember { mutableStateOf(false) }
    Fold(t("sidebar.menu.moderation"), "lock", open) { open = !open }
    if (open) Column(Modifier.padding(start = S6 + S1)) {
        for (change in rights.roles) MenuItem(t(change.key), {
            app.moderate(at, "role") { put("user", user); put("role", change.to.name.lowercase()) }
        })
        if (rights.bot) MenuItem(t(if (member.bot) "people.removeBot" else "people.makeBot"), {
            app.moderate(at, "bot") { put("user", user); put("on", !member.bot) }
        })
        if (rights.voice) {
            val gagged = server.voice[user]?.gagged == true
            MenuItem(t(if (gagged) "people.voiceUnmute" else "people.voiceMute"), {
                app.moderate(at, "voice_mute") { put("user", user); put("on", !gagged) }
            })
            MenuItem(t("people.voiceKick"), { app.moderate(at, "voice_kick") { put("user", user) } })
        }
        if (rights.moderate) {
            if ((member.mutedUntil ?: 0) > System.currentTimeMillis()) MenuItem(t("people.endTimeout"), {
                app.moderate(at, "timeout") { put("user", user); put("until", null as Long?) }
            }) else MenuItem(t("people.timeOut"), { app.nav.to(Place.Moderation(at, user, "timeout")) })
            MenuItem(t("people.kick"), { app.nav.to(Place.Moderation(at, user, "kick")) }, danger = true)
            MenuItem(t("people.ban"), { app.nav.to(Place.Moderation(at, user, "ban")) }, danger = true)
        }
    }
}

// ---------------------------------------------------------------- the details

/** How they are connected, and when that was known. */
private class Seen(val presence: Presence, val now: Long) {
    val idle: Long get() = presence.activeAt?.let { now - it } ?: 0
}

/**
 * Asks how someone is connected: once for a card that was opened, and every few seconds while
 * [open] shows it and the app is in front. Null until the answer came: what was known from an
 * earlier look is old.
 */
@Composable
private fun presence(server: Server, user: String, rights: Rights, open: Boolean): Seen? {
    val core = app.core
    val owner = LocalLifecycleOwner.current
    val address = server.address
    var seen by remember(address, user) { mutableStateOf<Seen?>(null) }
    val ask = rights.details && (open || server.members[user]?.online == true)
    LaunchedEffect(address, user, ask, open) {
        if (!ask) return@LaunchedEffect
        owner.repeatOnLifecycle(Lifecycle.State.STARTED) {
            core.frames.onSubscription {
                launch {
                    do {
                        core.ask(address, "presence_get") { put("user", user) }
                        delay(ASK_EVERY)
                    } while (open)
                }
            }.collect { news ->
                if (news.server == address && news.t == "presence") {
                    readOrNull<Presence>(news.frame["presence"])?.takeIf { it.user == user }?.let { seen = Seen(it, System.currentTimeMillis()) }
                }
            }
        }
    }
    return seen
}

@Composable
private fun ColumnScope.Details(server: Server, user: String, rights: Rights, seen: Seen?) {
    val core = app.core
    var info by remember(user) { mutableStateOf<MemberInfo?>(null) }
    if (rights.origin) LaunchedEffect(server.address, user) {
        val answer = core.askFor(server.address, "member_info", "member_info", { readOrNull<MemberInfo>(it["info"])?.user == user }) { put("user", user) }
        info = readOrNull(answer?.get("info"))
        // Whoever invited them may be gone; the server still knows what they were called.
        val by = info?.invitedBy ?: return@LaunchedEffect
        if (core.server(server.address)?.let { by in it.members || by in it.former } == false) {
            core.ask(server.address, "members_get") { putJsonArray("ids") { add(kotlinx.serialization.json.JsonPrimitive(by)) } }
        }
    }
    if (seen == null) return
    val p = seen.presence
    val now = seen.now
    Column(
        Modifier.fillMaxWidth().padding(horizontal = S5).padding(bottom = S2).clip(RoundedCornerShape(Radius)).background(look.surfaceRail).padding(S3),
        Arrangement.spacedBy(S2),
    ) {
        if (p.voice != null) Label(t("people.facts.connection"), Modifier.semantics { heading() })
        if (p.onlineSince != null) {
            Fact(t("people.connectedFor"), formatSpan(now - p.onlineSince))
            Fact(t("people.idleFor"), if (seen.idle < 60_000) t("people.activeNow") else formatSpan(seen.idle))
        } else Fact(t("people.connected"), t("people.notConnected"))
        Fact(t("people.memberSince"), formatDay(p.joinedAt))
        if (p.onlineSince != null) Fact(t("people.devices"), p.devices.toString())
        p.voice?.let { v ->
            Label(t("people.facts.voice"), Modifier.padding(top = S2).semantics { heading() })
            Fact(t("people.inVoiceFor.short"), formatSpan(now - v.since), t("people.inVoiceFor"))
            Fact(t("people.ping"), v.rtt?.let { "${it.roundToInt()} ms" } ?: "–")
            Fact(t("people.loss.short"), formatShare(v.lossUp), t("people.loss"), formatShare(v.lossDown))
            Fact(t("people.rate.short"), "${formatBytes(v.rateUp)}/s", t("people.rate"), "${formatBytes(v.rateDown)}/s")
            Fact(t("people.total.short"), formatBytes(v.bytesUp), t("people.total"), formatBytes(v.bytesDown))
        }
        info?.takeIf { it.invite != null }?.let { i ->
            Say(
                if (i.invitedBy != null) t("dialogs.moderate.viaInviteBy", "name" to server.nameOf(i.invitedBy)) else t("dialogs.moderate.viaInvite"),
                Modifier.padding(top = S1), Small, look.text3,
            )
        }
    }
}

/**
 * One fact in one line. With [down], [value] goes up from them and that comes down to them: the
 * arrows are pictures, and a screen reader is told the words. [full]: the name, where [name] is short for it.
 */
@Composable
private fun Fact(name: String, value: String, full: String = name, down: String? = null) {
    val aloud = if (down == null) "$full: $value" else "$full: ${t("people.sending")} $value, ${t("people.receiving")} $down"
    Row(Modifier.fillMaxWidth().clearAndSetSemantics { contentDescription = aloud }, Arrangement.spacedBy(S3), Alignment.CenterVertically) {
        Say(name, Modifier.weight(1f), Small, look.text2)
        Say(if (down == null) value else "↑ $value   ↓ $down", style = Small, align = TextAlign.End)
    }
}
