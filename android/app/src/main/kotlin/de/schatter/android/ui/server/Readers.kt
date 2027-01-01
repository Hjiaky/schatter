package de.schatter.android.ui.server

import android.content.ClipData
import android.content.ClipboardManager
import android.content.Context
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.ExperimentalLayoutApi
import androidx.compose.foundation.layout.FlowRow
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.text.selection.SelectionContainer
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableIntStateOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.platform.testTag
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.unit.dp
import de.schatter.android.core.EncChannel
import de.schatter.android.core.Reader
import de.schatter.android.core.Role
import de.schatter.android.core.Server
import de.schatter.android.ui.MAX_DEVICES
import de.schatter.android.ui.MAX_PEOPLE
import de.schatter.android.ui.Place
import de.schatter.android.ui.app
import de.schatter.android.ui.kindName
import de.schatter.android.ui.nameOfChannel
import de.schatter.android.ui.parts.Avatar
import de.schatter.android.ui.parts.Button
import de.schatter.android.ui.parts.Field
import de.schatter.android.ui.parts.Hint
import de.schatter.android.ui.parts.Kind
import de.schatter.android.ui.parts.PageFrame
import de.schatter.android.ui.parts.Say
import de.schatter.android.ui.parts.Section
import de.schatter.android.ui.parts.Tick
import de.schatter.android.ui.people.shortId
import de.schatter.android.ui.t
import de.schatter.android.ui.theme.Mono
import de.schatter.android.ui.theme.S1
import de.schatter.android.ui.theme.S2
import de.schatter.android.ui.theme.S3
import de.schatter.android.ui.theme.Small
import de.schatter.android.ui.theme.look
import de.schatter.android.ui.tn
import kotlinx.serialization.json.JsonArray
import kotlinx.serialization.json.JsonPrimitive
import kotlinx.serialization.json.put

/** Whom is asked about being let in at once: of more, one types a name. */
private const val SHOWN = 50

/** Whether one is a keeper of a channel in which something went wrong that only beginning anew mends. */
internal fun mends(server: Server, channel: String): Boolean {
    val known = server.encrypted(channel) ?: return false
    if (!known.keeper || server.enc.trouble != null) return false
    val full = (known.access.why as? JsonPrimitive)?.content == "full"
    return (known.access.how == "broken" && !full) || server.logs[channel]?.lines.orEmpty().any { it.what == "bad" }
}

/**
 * Who can read an encrypted channel: its people with their devices, as the channel itself has them,
 * and not as the server says. Keepers let people in and take them out here, name other keepers, and
 * begin a broken channel anew (client/src/components/Readers.svelte).
 */
@Composable
fun ReadersPage(server: String, channel: String) {
    val s = serverFor(Place.Readers(server, channel), server) { it.channel(channel) != null } ?: return
    val app = app
    val core = app.core
    val asking = rememberAsking()
    val known = s.encrypted(channel)?.takeIf { it.readers.isNotEmpty() }
    val me = s.me?.id
    val keeper = known?.keeper == true

    // The server's list is for those who keep the channel, and for admins.
    var listed by remember { mutableStateOf(emptyList<String>()) }
    var again by remember { mutableIntStateOf(0) }
    val asks = s.ready && (keeper || s.canManage)
    LaunchedEffect(asks, again, known?.readers?.size) {
        if (asks) core.lists(server, channel)?.let { lists -> listed = lists["view"].orEmpty().filter { it.startsWith("u:") }.map { it.drop(2) } }
    }
    val free = s.ready && !asking.busy
    /** What was pressed has an answer; whom it did not reach is said by a remark of its own. */
    fun run(what: suspend () -> String?) = asking.run({ again++ }) { what().takeIf { it != NO_DEVICE } }
    fun ask(title: String, why: String, go: String, danger: Boolean, what: suspend () -> String?) =
        app.nav.up(Place.Confirm(title, why, go, danger) { run(what) })
    fun letIn(user: String) = s.nameOf(user).let { name ->
        ask("${t("encrypted.letIn")}: $name", t("encrypted.letInWhy", "name" to name), t("encrypted.letIn"), false) { core.encrypted.letIn(server, channel, user) }
    }
    fun takeOut(user: String) = s.nameOf(user).let { name ->
        ask("${t("encrypted.takeOut")}: $name", t("encrypted.takeOutWhy", "name" to name), t("encrypted.takeOut"), true) {
            if (keeper) core.encrypted.takeOut(server, channel, user)
            // An admin who is not in it has the server's list alone.
            else core.act(server, "acl_set") {
                put("channel", channel); put("perm", "view"); put("subjects", JsonArray(listed.filter { it != user }.map { JsonPrimitive("u:$it") }))
            }
        }
    }

    PageFrame(t("encrypted.readers")) {
        Column(verticalArrangement = Arrangement.spacedBy(S2)) {
            Say("${s.nameOfChannel(channel)}")
            s.channel(channel)?.topic?.takeIf { it.isNotEmpty() }?.let { SelectionContainer { Say(it, style = Small, color = look.text2) } }
            Refused(asking)
            if (known == null) Hint(t(if (s.canManage) "encrypted.closedAdmin" else "encrypted.closed")) else {
                Hint(t("encrypted.readersWhy"))
                val keepers = known.readers.count { it.keeper }
                if (keepers == 0) Hint(t("encrypted.keeperNone")) else if (keeper && keepers == 1) Hint(t("encrypted.keeperAlone"))
            }
        }
        if (known != null) {
            People(s, known, free, ::takeOut) { users -> run { core.encrypted.keepers(server, channel, users) } }
            if (known.readers.size > 1) Button(t("encrypted.leave"), {
                ask(t("encrypted.leave"), t("encrypted.leaveWhy"), t("encrypted.leave"), true) { core.encrypted.leave(server, channel) }
            }, Modifier.fillMaxWidth(), Kind.DANGER, free)
            Code(known.code)
        }

        val inside = known?.readers.orEmpty().map(Reader::user).toSet()
        val waiting = (if (known == null) listed else known.waiting).filter { it !in inside }
        if (waiting.isNotEmpty() && (keeper || (s.canManage && known == null))) {
            Section(t(if (known == null) "encrypted.listedAdmin" else "encrypted.listed"), hint = if (known == null) null else t("encrypted.listedWhy")) {
                for (user in waiting) Person(s, user) {
                    if (keeper) Small(t("encrypted.letIn"), s.nameOf(user), free) { letIn(user) }
                    Small(t("encrypted.takeOut"), s.nameOf(user), free) { takeOut(user) }
                }
            }
        }
        if (keeper && known.access.open) LetIn(s, known, waiting, free, ::letIn)
        if (mends(s, channel) && known != null) Repair(s, known, free) { without -> run { core.encrypted.repair(server, channel, without) } }
    }
}

/** The core says so of a press that came to nothing, and names them beside it. */
private const val NO_DEVICE = "enc_no_device"

@Composable
private fun People(server: Server, known: EncChannel, free: Boolean, takeOut: (String) -> Unit, keepers: (List<String>) -> Unit) {
    val me = server.me?.id
    val names = known.readers.filter { it.keeper }.map(Reader::user)
    Column(Modifier.testTag("readers"), Arrangement.spacedBy(S3)) {
        for (r in known.readers.sortedWith(compareBy({ !it.keeper }, { server.nameOf(it.user).lowercase() }, { it.user }))) {
            val about = tn("encrypted.devices", r.devices.size) + ": " + r.devices.map { kindName(it.kind) }.sorted().joinToString(", ")
            Person(server, r.user, if (r.keeper) t("encrypted.keeper") else null, about) {
                if (known.keeper && !(r.keeper && names.size == 1)) Small(t(if (r.keeper) "encrypted.keeperTake" else "encrypted.keeperMake"), server.nameOf(r.user), free) {
                    keepers(if (r.keeper) names - r.user else names + r.user)
                }
                if (known.keeper && r.user != me) Small(t("encrypted.takeOut"), server.nameOf(r.user), free) { takeOut(r.user) }
            }
        }
        if (known.readers.any { r -> r.devices.any { it.kind == "web" } }) Hint(t("encrypted.browserWhy"))
        if (known.readers.any { r -> server.isBot(r.user) || r.devices.any { it.kind == "bot" } }) Hint(t("encrypted.botWhy"))
    }
}

/** Someone with the start of their key, for a name is the server's word, and what can be done about them. */
@OptIn(ExperimentalLayoutApi::class)
@Composable
private fun Person(server: Server, user: String, mark: String? = null, about: String? = null, does: @Composable () -> Unit) =
    Row(Modifier.fillMaxWidth(), Arrangement.spacedBy(S3)) {
        Avatar(server, user, 36.dp)
        Column(Modifier.weight(1f)) {
            Row(horizontalArrangement = Arrangement.spacedBy(S2)) {
                Say(server.nameOf(user), Modifier.weight(1f, fill = false).alignByBaseline(), lines = 1)
                Say(shortId(user), Modifier.alignByBaseline(), Mono, look.text3, lines = 1)
            }
            listOfNotNull(mark, about).takeIf { it.isNotEmpty() }?.let { Say(it.joinToString(" · "), style = Small, color = look.text3) }
            FlowRow(Modifier.padding(top = S1), Arrangement.spacedBy(S2), Arrangement.spacedBy(S1)) { does() }
        }
    }

@Composable
private fun Small(text: String, of: String, enabled: Boolean, onClick: () -> Unit) =
    Button(text, onClick, Modifier.semantics { contentDescription = "$text: $of" }, enabled = enabled)

@Composable
private fun Code(code: String) {
    val app = app
    var copied by remember(code) { mutableStateOf(false) }
    Section(t("encrypted.code"), hint = t("encrypted.codeWhy")) {
        Row(Modifier.fillMaxWidth(), Arrangement.spacedBy(S2), Alignment.CenterVertically) {
            SelectionContainer(Modifier.weight(1f)) { Say(code, Modifier.testTag("readers-code"), Mono) }
            Button(t(if (copied) "common.copied" else "common.copy"), {
                (app.context.getSystemService(Context.CLIPBOARD_SERVICE) as ClipboardManager).setPrimaryClip(ClipData.newPlainText("Schatter", code))
                copied = true
            }, kind = Kind.QUIET)
        }
    }
}

@Composable
private fun LetIn(server: Server, known: EncChannel, waiting: List<String>, free: Boolean, letIn: (String) -> Unit) {
    var query by rememberSaveable { mutableStateOf("") }
    val inside = known.readers.map(Reader::user).toSet() + waiting
    Section(t("encrypted.letInWho")) {
        if (known.readers.size >= MAX_PEOPLE || known.readers.sumOf { it.devices.size } >= MAX_DEVICES)
            return@Section Hint(t("encrypted.full", "people" to MAX_PEOPLE, "devices" to MAX_DEVICES))
        Field(query, { query = it.take(64) }, placeholder = t("sidebar.dm.search"))
        // Being vouched for comes before being let in.
        val others = peopleFor(server, query).filter { it.id !in inside && !(server.guestMode && it.role < Role.REGULAR) }.sortedBy { !it.online }
        if (others.isEmpty()) Hint(t("sidebar.dm.nobody"))
        for (m in others.take(SHOWN)) Person(server, m.id) { Small(t("encrypted.letIn"), m.name, free) { letIn(m.id) } }
    }
}

/** It begins anew, with those the last good state has but for whoever is ticked here. */
@Composable
private fun Repair(server: Server, known: EncChannel, free: Boolean, onRepair: (Set<String>) -> Unit) {
    var without by rememberSaveable { mutableStateOf(emptyList<String>()) }
    Section(t("encrypted.repair"), hint = t("encrypted.repairWhy")) {
        Column {
            for (user in known.repair.filter { it != server.me?.id }) Tick(
                t("encrypted.repairWithout", "name" to server.nameOf(user)), user in without,
                { without = if (user in without) without - user else without + user }, hint = shortId(user),
            )
        }
        Button(t("encrypted.repair"), { onRepair(without.toSet()) }, Modifier.fillMaxWidth().testTag("repair-go"), Kind.PRIMARY, free)
    }
}
