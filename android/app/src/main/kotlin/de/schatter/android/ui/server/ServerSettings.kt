package de.schatter.android.ui.server

import android.net.Uri
import androidx.activity.compose.rememberLauncherForActivityResult
import androidx.activity.result.PickVisualMediaRequest
import androidx.activity.result.contract.ActivityResultContracts.PickVisualMedia
import androidx.compose.foundation.Image
import androidx.compose.foundation.background
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.widthIn
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.saveable.rememberSaveableStateHolder
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.layout.ContentScale
import androidx.compose.ui.text.style.TextAlign
import androidx.compose.ui.unit.dp
import de.schatter.android.core.Role
import de.schatter.android.core.Server
import de.schatter.android.core.SoundSlots
import de.schatter.android.ui.Place
import de.schatter.android.ui.app
import de.schatter.android.ui.cleanName
import de.schatter.android.ui.nameError
import de.schatter.android.ui.parts.Button
import de.schatter.android.ui.parts.Field
import de.schatter.android.ui.parts.IconButton
import de.schatter.android.ui.parts.Kind
import de.schatter.android.ui.parts.PageFrame
import de.schatter.android.ui.parts.Say
import de.schatter.android.ui.parts.Section
import de.schatter.android.ui.parts.Toggle
import de.schatter.android.ui.parts.TwoButtons
import de.schatter.android.ui.parts.Wrong
import de.schatter.android.ui.parts.initials
import de.schatter.android.ui.parts.picture
import de.schatter.android.ui.t
import de.schatter.android.ui.theme.*
import de.schatter.android.ui.tn
import kotlinx.coroutines.flow.first
import kotlinx.coroutines.withTimeoutOrNull
import kotlinx.serialization.json.put

/** Name, picture and switches of a server: the owner's, and the tables an admin's too. */
@Composable
fun ServerSettingsPage(server: String) {
    val s = serverFor(Place.ServerSettings(server), server) { it.canManage } ?: return
    val app = app
    val picture = rememberAsking()
    // What was typed is still there on the way back from the two pages inside.
    val holder = rememberSaveableStateHolder()
    var still by remember { mutableStateOf<Chosen.Still?>(null) }
    var guests by rememberSaveable { mutableStateOf(false) }
    still?.let { return CutPage(s, it, picture) { still = null; picture.refused = null } }
    if (guests && s.isOwner) return GuestMode(s) { guests = false }

    holder.SaveableStateProvider("page") {
        PageFrame(t("dialogs.serverSettings.title")) {
            if (s.isOwner) {
                if (s.has("avatar")) Picture(s, picture) { still = it }
                Name(s)
            }
            Column(Modifier.fillMaxWidth(), Arrangement.spacedBy(S3)) {
                if (s.isOwner && s.has("mod")) Switch(s, t("dialogs.modInvites.memberInvites"), s.info?.memberInvites == true) { on ->
                    app.core.act(server, "server_update") { put("invites_by", if (on) "member" else "mod") }
                }
                if (s.isOwner && s.has("guests")) GuestSwitch(s) { guests = true }
                // Games are not played on the phone; whether the others have them is switched here all the same.
                if (s.has("table_switch")) Switch(s, t("dialogs.serverSettings.tables"), s.has("table"), t("dialogs.serverSettings.tablesNote")) { on ->
                    app.core.act(server, "tables") { put("on", on) }
                }
                if (s.isOwner && s.has("cases_switch")) Switch(s, t("dialogs.serverSettings.cases"), s.has("cases"), t("dialogs.serverSettings.casesNote")) { on ->
                    app.core.act(server, "cases") { put("on", on) }
                }
            }
            if (s.isOwner && s.has("sound")) Slots(s)
        }
    }
}

/** A switch that shows what the server says it is, not what was pressed. */
@Composable
private fun Switch(server: Server, text: String, on: Boolean, hint: String? = null, set: suspend (Boolean) -> String?) {
    val asking = rememberAsking()
    Column {
        Toggle(text, on, { asking.run { set(it) } }, hint = hint, enabled = server.ready)
        Refused(asking)
    }
}

/** Both ways are asked about first: on, it takes things away from guests; off, it shows them everything. */
@Composable
private fun GuestSwitch(server: Server, onAsk: () -> Unit) {
    val app = app
    val off = rememberAsking()
    Column {
        Toggle(t("dialogs.serverSettings.guests"), server.guestMode, { on ->
            if (on) onAsk()
            else app.nav.up(Place.Confirm(t("dialogs.guests.offTitle"), t("dialogs.guests.offBody"), t("dialogs.guests.offAction")) {
                off.run { app.core.act(server.address, "guests") { put("on", false) } }
            })
        }, hint = t("dialogs.serverSettings.guestsNote"), enabled = server.ready)
        Refused(off)
    }
}

@Composable
private fun Picture(server: Server, asking: Asking, onStill: (Chosen.Still) -> Unit) {
    val app = app
    val files = app.context.contentResolver
    val choose = rememberLauncherForActivityResult(PickVisualMedia()) { uri: Uri? ->
        if (uri == null) return@rememberLauncherForActivityResult
        val (bytes, side) = server.pictureLimits
        asking.run {
            when (val chosen = read(files, uri, bytes, side)) {
                is Chosen.Bad -> chosen.why
                is Chosen.Moving -> app.core.setIcon(server.address, chosen.bytes)
                is Chosen.Still -> { onStill(chosen); null }
            }
        }
    }
    val hash = server.info?.icon
    val free = server.ready && !asking.busy
    Section(t("dialogs.serverSettings.picture")) {
        val icon = picture(server, "icon", hash)
        if (icon != null) Image(icon, null, Modifier.heightIn(max = 96.dp).widthIn(max = 240.dp).clip(RoundedCornerShape(RadiusL)), contentScale = ContentScale.Fit)
        else Box(Modifier.size(64.dp).clip(RoundedCornerShape(RadiusL)).background(look.fill), Alignment.Center) {
            Say(initials(server.name), style = Large, color = look.text2, lines = 1)
        }
        Refused(asking)
        val pick = { choose.launch(PickVisualMediaRequest(PickVisualMedia.ImageOnly)) }
        if (hash == null) Button(t("dialogs.serverSettings.choosePicture"), pick, Modifier.fillMaxWidth(), enabled = free)
        else TwoButtons(
            { Button(t("dialogs.serverSettings.choosePicture"), pick, it, enabled = free) },
            { Button(t("common.remove"), { asking.run { app.core.setIcon(server.address, null) } }, it, Kind.QUIET, free) },
        )
    }
}

@Composable
private fun Name(server: Server) {
    val core = app.core
    val asking = rememberAsking()
    var name by rememberSaveable(server.name) { mutableStateOf(server.name) }
    val next = cleanName(name)
    val wrong = if (next.isEmpty() || next == server.name) null else nameError(next, server.serverNameLimit)
    Section(null) {
        Field(name, { name = it.take(256) }, label = t("common.name"))
        wrong?.let { Wrong(it) }
        Refused(asking)
        Button(
            t("common.save"), { asking.run { core.act(server.address, "server_update") { put("name", next) } } },
            Modifier.fillMaxWidth(), Kind.PRIMARY, server.ready && !asking.busy && next.isNotEmpty() && next != server.name && wrong == null,
        )
    }
}

/** How many sounds of their own each role may keep in the soundboard. */
@Composable
private fun Slots(server: Server) {
    val core = app.core
    val asking = rememberAsking()
    val now = server.soundboard.slots
    fun set(slots: SoundSlots) = asking.run {
        core.ask(server.address, "sound_slots") { put("member", slots.member); put("mod", slots.mod); put("admin", slots.admin) }
        // Not signed, so nothing answers but the state itself.
        val done = withTimeoutOrNull(10_000) { core.servers.first { core.server(server.address)?.soundboard?.slots == slots } }
        if (done == null) "core.conn.noResponse" else null
    }
    Section(t("dialogs.sound.lead"), hint = t("dialogs.sound.note")) {
        Column {
            Stepper(t("dialogs.sound.members"), now.member, server.ready) { set(now.copy(member = it)) }
            Stepper(t("dialogs.sound.mods"), now.mod, server.ready) { set(now.copy(mod = it)) }
            Stepper(t("dialogs.sound.admins"), now.admin, server.ready) { set(now.copy(admin = it)) }
        }
        Refused(asking)
    }
}

@Composable
private fun Stepper(text: String, n: Int, enabled: Boolean, onChange: (Int) -> Unit) =
    Row(Modifier.fillMaxWidth().heightIn(min = Touch), verticalAlignment = Alignment.CenterVertically) {
        Say(text, Modifier.weight(1f))
        IconButton("minus", t("android.fewer", "name" to text), { onChange(n - 1) }, enabled = enabled && n > 0)
        Say(n.toString(), Modifier.widthIn(min = 32.dp), BodyStrong, align = TextAlign.Center, lines = 1)
        IconButton("plus", t("android.more", "name" to text), { onChange(n + 1) }, enabled = enabled && n < 64)
    }

/**
 * Guest mode is about to be switched on: what it means, and the two things that go with it.
 * Without the first, everyone who never became a member loses what they see; without the second,
 * a guest sees nothing at all (client/src/components/GuestMode.svelte).
 */
@Composable
private fun GuestMode(server: Server, onBack: () -> Unit) {
    val core = app.core
    val asking = rememberAsking()
    val there = server.members.values.count { it.role == Role.MEMBER && !it.gone }
    var promote by rememberSaveable { mutableStateOf(true) }
    var lobby by rememberSaveable { mutableStateOf(server.channels.none { it.guests }) }
    var name by rememberSaveable { mutableStateOf(t("dialogs.guests.lobbyName")) }
    val called = cleanName(name)
    val wrong = if (lobby && called.isNotEmpty()) nameError(called, server.channelNameLimit) else null
    PageFrame(
        t("dialogs.guests.title"), onBack,
        foot = {
            Refused(asking)
            Button(
                t("dialogs.guests.confirm"),
                {
                    asking.run(onBack) {
                        core.act(server.address, "guests") {
                            put("on", true)
                            if (promote && there > 0) put("promote", true)
                            if (lobby) put("lobby", called)
                        }
                    }
                },
                Modifier.fillMaxWidth(), Kind.PRIMARY, server.ready && !asking.busy && wrong == null && !(lobby && called.isEmpty()),
            )
        },
    ) {
        Section(null) {
            Say(t("dialogs.guests.lead"), color = look.text2)
        }
        Column(Modifier.fillMaxWidth(), Arrangement.spacedBy(S3)) {
            if (there > 0) Toggle(tn("dialogs.guests.promote", there), promote, { promote = it }, hint = t("dialogs.guests.promoteNote"))
            Toggle(t("dialogs.guests.lobby"), lobby, { lobby = it }, hint = t("dialogs.guests.lobbyNote"))
            if (lobby) {
                Field(name, { name = it.take(256) }, label = t("dialogs.guests.lobbyLabel"))
                wrong?.let { Wrong(it) }
            }
        }
    }
}
