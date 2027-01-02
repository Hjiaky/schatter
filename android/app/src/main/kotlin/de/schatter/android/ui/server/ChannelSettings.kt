package de.schatter.android.ui.server

import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableIntStateOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.saveable.rememberSaveableStateHolder
import androidx.compose.runtime.setValue
import androidx.compose.ui.Modifier
import de.schatter.android.core.Channel
import de.schatter.android.core.ChannelKind
import de.schatter.android.core.Server
import de.schatter.android.core.isEncrypted
import de.schatter.android.ui.Place
import de.schatter.android.ui.app
import de.schatter.android.ui.atMost
import de.schatter.android.ui.cleanName
import de.schatter.android.ui.nameError
import de.schatter.android.ui.parts.Button
import de.schatter.android.ui.parts.Field
import de.schatter.android.ui.parts.Hint
import de.schatter.android.ui.parts.Kind
import de.schatter.android.ui.parts.Line
import de.schatter.android.ui.parts.PageFrame
import de.schatter.android.ui.parts.Say
import de.schatter.android.ui.parts.Section
import de.schatter.android.ui.parts.Segments
import de.schatter.android.ui.parts.Toggle
import de.schatter.android.ui.parts.TwoButtons
import de.schatter.android.ui.parts.Wrong
import de.schatter.android.ui.t
import de.schatter.android.ui.theme.S2
import de.schatter.android.ui.theme.S3
import de.schatter.android.ui.theme.Small
import de.schatter.android.ui.theme.look
import de.schatter.android.ui.troubleText
import kotlinx.serialization.json.JsonArray
import kotlinx.serialization.json.JsonNull
import kotlinx.serialization.json.JsonPrimitive
import kotlinx.serialization.json.put

/** One channel; `""`: who may what in all of them, where a channel says nothing itself; null: a new one. */
@Composable
fun ChannelSettingsPage(server: String, channel: String?, kind: ChannelKind = ChannelKind.TEXT) {
    val s = serverFor(Place.ChannelSettings(server, channel, kind), server) {
        it.canManage && (channel.isNullOrEmpty() || it.channel(channel) != null)
    } ?: return
    if (channel == null) NewChannel(s, kind) else Channel(s, s.channel(channel))
}

private fun subjects(list: List<String>?) = list?.let { l -> JsonArray(l.map(::JsonPrimitive)) } ?: JsonNull

@Composable
private fun Channel(server: Server, channel: Channel?) {
    val app = app
    val core = app.core
    val id = channel?.id ?: ""
    val access = rememberAsking()
    var own by remember { mutableStateOf<Lists?>(null) }
    var fallback by remember { mutableStateOf<Lists?>(null) }
    var silent by remember { mutableStateOf(false) }
    var again by remember { mutableIntStateOf(0) }
    val acl = server.has("acl")
    LaunchedEffect(server.ready, again) {
        if (!server.ready || !acl) return@LaunchedEffect
        silent = false
        // What applies where a channel has no list of its own.
        if (id.isNotEmpty()) fallback = core.lists(server.address, "") ?: fallback
        own = core.lists(server.address, id) ?: own
        silent = own == null || (id.isNotEmpty() && fallback == null)
    }
    fun set(perm: String, list: List<String>?, done: () -> Unit = {}) = access.run(done) {
        core.act(server.address, "acl_set") { put("channel", id); put("perm", perm); put("subjects", subjects(list)) }
            .also { said -> if (said == null) core.lists(server.address, id)?.let { own = it } }
    }

    // What was typed and how far one had scrolled is still there on the way back from a list.
    val holder = rememberSaveableStateHolder()
    /** The list that is being changed. */
    var editing by rememberSaveable { mutableStateOf<String?>(null) }
    val lists = own
    Perms.firstOrNull { it.id == editing }?.let { perm ->
        if (lists != null) return SubjectPicker(
            server, t(perm.label), lists[perm.id].orEmpty(), { editing = null; access.refused = null }, access,
        ) { chosen -> set(perm.id, chosen) { editing = null } }
    }

    holder.SaveableStateProvider("page") {
        PageFrame(if (channel != null) t("dialogs.channel.title", "name" to channel.name) else t("dialogs.accessDefaults")) {
            if (channel != null) Details(server, channel)
            // Where the server knows guest mode, who sees a channel is one choice above the lists.
            val encrypted = isEncrypted(id)
            val simple = channel != null && server.has("guests") && !encrypted
            if (encrypted) Line(t("encrypted.readers"), { app.nav.to(Place.Readers(server.address, id)) }, t("encrypted.keeperWhy"))
            val known = lists != null && (channel == null || fallback != null)
            if (acl && known) {
                val free = server.ready && !access.busy
                if (simple) {
                    val base = fallback?.get("view").orEmpty()
                    VisibleTo(server, visibleOf(lists["view"], base, server.guestMode), base, lists["view"].orEmpty(), free) { v ->
                        if (v == Visible.CUSTOM) editing = "view" else set("view", subjectsFor(v, emptyList()))
                    }
                }
                Section(t("dialogs.acl.heading"), hint = t("dialogs.acl.hint") + if (server.guestMode) " " + t("dialogs.acl.guestsHint") else "") {
                    Column {
                        for (p in permsOf(server, channel)) if (!simple || p.id != "view") {
                            Line(t(p.label), { access.refused = null; editing = p.id }, summary(server, p, lists, fallback.takeIf { channel != null }), free)
                        }
                    }
                }
                Refused(access)
            } else if (acl && silent) Section(t("dialogs.acl.heading")) {
                Wrong(t("core.conn.noResponse"))
                Button(t("sidebar.conn.tryNow"), { again++ }, enabled = server.ready)
            }
            if (channel != null) Delete(server, channel)
        }
    }
}

@Composable
private fun Details(server: Server, channel: Channel) {
    val core = app.core
    val asking = rememberAsking()
    var name by rememberSaveable(channel.name) { mutableStateOf(channel.name) }
    var topic by rememberSaveable(channel.topic) { mutableStateOf(channel.topic) }
    // A name left as it is, or emptied, is not changed and so not judged.
    val next = cleanName(name).takeIf { it.isNotEmpty() && it != channel.name }
    val wrong = next?.let { nameError(it, server.channelNameLimit) }
    val about = topic.trim().takeIf { it != channel.topic }
    val free = server.ready && !asking.busy
    Section(null) {
        Column(Modifier.fillMaxWidth(), Arrangement.spacedBy(S3)) {
            Field(name, { name = it.take(256) }, label = t("common.name"))
            wrong?.let { Wrong(it) }
            Field(topic, { topic = atMost(it.replace('\n', ' '), TOPIC_LIMIT) }, label = t("dialogs.channel.topic"), lines = 4)
            Refused(asking)
            Button(
                t("common.save"),
                {
                    asking.run {
                        core.act(server.address, "channel_update") {
                            put("id", channel.id)
                            if (next != null) put("name", next)
                            if (about != null) put("topic", about)
                        }
                    }
                },
                Modifier.fillMaxWidth(), Kind.PRIMARY, free && wrong == null && (next != null || about != null),
            )
            // Among those of its kind, one place up or down.
            val same = server.channels.filter { it.kind == channel.kind }
            val at = same.indexOfFirst { it.id == channel.id }
            fun move(to: Channel, position: Long) = asking.run {
                core.act(server.address, "channel_update") { put("id", channel.id); put("position", position) }
            }
            if (same.size > 1) TwoButtons(
                { m -> Button(t("dialogs.channel.moveUp"), { same.getOrNull(at - 1)?.let { move(it, it.position) } }, m, enabled = free && at > 0) },
                { m -> Button(t("dialogs.channel.moveDown"), { same.getOrNull(at + 1)?.let { move(it, it.position + 1) } }, m, enabled = free && at < same.lastIndex) },
                inOrder = true,
            )
        }
    }
}

@Composable
private fun Delete(server: Server, channel: Channel) {
    val app = app
    val asking = rememberAsking()
    val body = when {
        channel.kind == ChannelKind.TEXT -> t("sidebar.confirm.deleteTextBody")
        server.has("voice_text") -> t("sidebar.confirm.deleteVoiceTextBody")
        else -> t("sidebar.confirm.deleteVoiceBody")
    }
    Column(Modifier.fillMaxWidth(), Arrangement.spacedBy(S2)) {
        Refused(asking)
        Button(
            t("android.delete", "name" to channel.name),
            {
                app.nav.up(Place.Confirm(t("sidebar.confirm.deleteTitle", "name" to channel.name), body, t("common.delete")) {
                    // The page closes when the channel is gone from the list.
                    asking.run { app.core.act(server.address, "channel_delete") { put("id", channel.id) } }
                })
            },
            Modifier.fillMaxWidth(), Kind.DANGER, server.ready && !asking.busy, "trash",
        )
    }
}

@Composable
private fun NewChannel(server: Server, first: ChannelKind) {
    val app = app
    val asking = rememberAsking()
    var kind by rememberSaveable { mutableStateOf(first) }
    var name by rememberSaveable { mutableStateOf("") }
    // Who sees it, once chosen; until then it is what applies without a list.
    var visible by rememberSaveable { mutableStateOf<Visible?>(null) }
    var named by rememberSaveable { mutableStateOf(emptyList<String>()) }
    var picking by rememberSaveable { mutableStateOf(false) }
    var fallback by remember { mutableStateOf<Lists>(emptyMap()) }
    val guests = server.has("guests")
    // Chosen here, and never again.
    var encrypt by rememberSaveable { mutableStateOf(false) }
    val offers = kind == ChannelKind.TEXT && server.has("mls") && server.has("act")
    val can = server.enc.trouble == null && server.enc.out != "removed" && server.enc.devices.isNotEmpty()
    val encrypting = encrypt && offers && can
    LaunchedEffect(server.ready) { if (guests && server.ready) app.core.lists(server.address, "")?.let { fallback = it } }

    if (picking) return SubjectPicker(server, t("dialogs.visible.label"), named, { picking = false }, asking, canReset = false) {
        named = it.orEmpty()
        visible = Visible.CUSTOM
        picking = false
    }

    val next = cleanName(name)
    val wrong = if (next.isEmpty()) null else nameError(next, server.channelNameLimit)
    PageFrame(
        t("dialogs.newChannel.title"),
        foot = {
            Refused(asking)
            Button(
                t("common.create"),
                {
                    asking.run(app.nav::back) {
                        if (encrypting) app.makeEncrypted(server.address, next)
                        else app.core.act(server.address, "channel_create") {
                            put("name", next)
                            put("kind", if (kind == ChannelKind.VOICE) "voice" else "text")
                            visible?.let { subjectsFor(it, named) }?.let { put("view", subjects(it)) }
                        }
                    }
                },
                Modifier.fillMaxWidth(), Kind.PRIMARY, server.ready && !asking.busy && next.isNotEmpty() && wrong == null,
            )
        },
    ) {
        Section(t("dialogs.newChannel.typeLabel")) {
            Segments(listOf(ChannelKind.TEXT to t("dialogs.newChannel.text"), ChannelKind.VOICE to t("dialogs.newChannel.voice")), kind, { kind = it })
        }
        Section(null) {
            Field(name, { name = it.take(256) }, label = t("common.name"))
            wrong?.let { Wrong(it) }
        }
        if (offers) Section(null) {
            Toggle(t("encrypted.make") + " (${t("encrypted.trial")})", encrypting, { encrypt = it }, enabled = can)
            server.enc.trouble?.let { Hint(troubleText(it)) }
            if (server.enc.out == "removed") Hint(t("encrypted.ownGone"))
            if (encrypting) for (key in listOf("makeWhy", "makePrice", "makeNotYet", "trialWhy", "makeThen")) Say(t("encrypted.$key"), style = Small, color = look.text2)
        }
        if (guests && !encrypting) {
            val base = fallback["view"].orEmpty()
            VisibleTo(server, visible ?: visibleOf(null, base, server.guestMode), base, named, true) {
                if (it == Visible.CUSTOM) picking = true else visible = it
            }
        }
    }
}
