package de.schatter.android.ui.server

import de.schatter.android.ui.people.hasRegular
import de.schatter.android.ui.people.canSetRole
import de.schatter.android.ui.people.canModerate
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.PaddingValues
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.safeDrawingPadding
import androidx.compose.foundation.layout.widthIn
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.LazyListScope
import androidx.compose.foundation.lazy.items
import androidx.compose.foundation.lazy.rememberLazyListState
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.unit.dp
import androidx.lifecycle.compose.collectAsStateWithLifecycle
import de.schatter.android.AppState
import de.schatter.android.core.Core
import de.schatter.android.core.Member
import de.schatter.android.core.Role
import de.schatter.android.core.Server
import de.schatter.android.core.WireJson
import de.schatter.android.ui.Place
import de.schatter.android.ui.app
import de.schatter.android.ui.parts.Avatar
import de.schatter.android.ui.parts.Bar
import de.schatter.android.ui.parts.Button
import de.schatter.android.ui.parts.IconButton
import de.schatter.android.ui.parts.Say
import de.schatter.android.ui.parts.Segments
import de.schatter.android.ui.parts.press
import de.schatter.android.ui.t
import de.schatter.android.ui.theme.*
import kotlinx.coroutines.launch
import kotlinx.serialization.Serializable
import kotlinx.serialization.json.JsonArray
import kotlinx.serialization.json.decodeFromJsonElement
import kotlinx.serialization.json.put

/**
 * Moderation (client/src/components/Moderation.svelte): of the server as a whole, or with [user] of
 * one person, which in the web client is their menu and its dialogs.
 */
@Composable
fun ModerationPage(server: String, user: String?, action: String? = null) {
    val app = app
    val servers by app.core.servers.collectAsStateWithLifecycle()
    val s = servers.firstOrNull { it.address == server }
    var measure by rememberSaveable { mutableStateOf(Measure.entries.firstOrNull { it.k == action }) }
    Box(Modifier.fillMaxSize()) {
        Column(Modifier.fillMaxSize().safeDrawingPadding()) {
            Bar {
                IconButton("left", t("android.back"), app.nav::back)
                Say(t("dialogs.moderation.title"), Modifier.weight(1f), BodyStrong, lines = 1)
            }
            when {
                s == null || !s.canModerate -> Hint(t("android.mod.notYours"), Modifier.padding(horizontal = S4))
                user == null -> Overview(s)
                else -> OnePerson(s, user) { measure = it }
            }
        }
        // Someone who is gone, or above one by now, is nobody to do this to.
        val what = measure
        if (what != null && s != null && user != null && user in s.members && canModerate(s, user)) MeasureSheet(s, user, what) { measure = null }
    }
}

private enum class Tab { PEOPLE, BANS, LOG }

/** A ban, as the server lists it (core/src/wire.rs, `Ban`). */
@Serializable
internal data class Ban(
    val user: String,
    val name: String? = null,
    val by: String = "",
    val at: Long = 0,
    val until: Long? = null,
    val reason: String? = null,
)

/** The bans of a server; asked for when a page shows them, and again after one was changed. */
internal class Bans(private val core: Core, private val server: String) {
    var all: List<Ban> by mutableStateOf(emptyList())
        private set
    var asking: Loading by mutableStateOf(Loading.NOTHING_YET)
        private set
    private val names = Names(core, server)

    suspend fun load() {
        if (asking == Loading.FAILED) asking = Loading.WAITING
        val answer = core.askFor(server, "bans_get", "bans")
        if (answer == null) {
            asking = Loading.FAILED
            return
        }
        // A server lists a thousand at most, each person once.
        all = (answer["bans"] as? JsonArray).orEmpty().take(1000)
            .mapNotNull { try { WireJson.decodeFromJsonElement<Ban>(it) } catch (_: Exception) { null } }.distinctBy { it.user }
        asking = Loading.DONE
        names.want(all.map { it.by })
    }
}

/** By whom, until when and why, as the web client puts it. */
internal fun banLine(server: Server, b: Ban): String {
    val by = called(server, b.by)
    val end = b.until?.let { t("dialogs.bans.until", "date" to fullTime(it)) } ?: t("dialogs.bans.untilLifted")
    val reason = b.reason?.let { plain(it, 300) }.orEmpty()
    return if (reason.isEmpty()) t("dialogs.bans.by", "name" to by, "end" to end)
    else t("dialogs.bans.byReason", "name" to by, "end" to end, "reason" to reason)
}

/** Who only joined and was not made a member yet: those here first. */
internal fun guestsOf(server: Server): List<Member> =
    if (!server.hasRegular) emptyList()
    else server.members.values.filter { it.role == Role.MEMBER && !it.gone }.sortedWith(compareByDescending<Member> { it.online }.thenBy { it.name.lowercase() })

@Composable
private fun Overview(server: Server) {
    val app = app
    val scope = rememberCoroutineScope()
    var tab by rememberSaveable { mutableStateOf(Tab.PEOPLE) }
    val bans = remember(server.address) { Bans(app.core, server.address) }
    val log = remember(server.address) { AuditLog(app.core, server.address) }
    LaunchedEffect(tab, server.ready) {
        if (server.ready) when (tab) {
            Tab.PEOPLE -> {}
            Tab.BANS -> bans.load()
            Tab.LOG -> log.load()
        }
    }
    val guests = remember(server.members, server.info) { guestsOf(server) }
    val ends = remember(server.members) { server.members.values.mapNotNull { it.mutedUntil } }
    val now = nowUntil(ends)
    val timedOut = remember(server.members, now) { server.members.values.filter { (it.mutedUntil ?: 0) > now }.sortedBy { it.mutedUntil } }

    val people = t("android.mod.people")
    val tabs = listOf(
        Tab.PEOPLE to if (server.info?.guests == true && guests.isNotEmpty()) "$people · ${guests.size}" else people,
        Tab.BANS to t("dialogs.moderation.tabBans"),
        Tab.LOG to t("dialogs.moderation.tabAudit"),
    )
    // Wide enough to read, no wider.
    Column(Modifier.fillMaxSize(), horizontalAlignment = Alignment.CenterHorizontally) {
        Segments(tabs, tab, { tab = it }, Modifier.widthIn(max = 640.dp).padding(horizontal = S4))
        // Each its own place in its own list.
        val lists = listOf(rememberLazyListState(), rememberLazyListState(), rememberLazyListState())
        LazyColumn(
            Modifier.widthIn(max = 640.dp).fillMaxSize(), lists[tab.ordinal],
            contentPadding = PaddingValues(start = S4, end = S4, top = S3, bottom = S5),
        ) {
            when (tab) {
                Tab.PEOPLE -> people(app, server, timedOut, guests)
                Tab.BANS -> bans(app, server, bans) { scope.launch { bans.load() } }
                Tab.LOG -> auditRows(server, log, { scope.launch { log.load(more = true) } }, { scope.launch { log.load() } })
            }
        }
    }
}

/** Someone in a list; a press leads to what can be done about them. */
@Composable
private fun PersonRow(server: Server, m: Member, line: String, button: @Composable (Modifier) -> Unit) {
    val nav = app.nav
    WithButton(
        { at ->
            Row(
                at.press({ nav.to(Place.Moderation(server.address, m.id)) }).heightIn(min = Touch).padding(vertical = S1),
                Arrangement.spacedBy(S3), Alignment.CenterVertically,
            ) {
                Avatar(server, m.id, 32.dp, dim = !m.online)
                Column {
                    Say(plain(m.name, 64), lines = 2)
                    Say(line, style = Small, color = look.text3)
                }
            }
        },
        button,
    )
}

private fun LazyListScope.people(app: AppState, server: Server, timedOut: List<Member>, guests: List<Member>) {
    if (server.hasRegular) {
        item(key = "guests") {
            Column {
                Heading(t("people.group.guests"), S2)
                if (guests.isEmpty()) Hint(t("android.mod.noGuests"))
                else if (server.info?.guests == true) Hint(t("dialogs.guests.lead"))
            }
        }
        items(guests, key = { "guest-" + it.id }) { m ->
            PersonRow(server, m, t(if (m.online) "people.status.online" else "people.status.notConnected")) { at ->
                if (canSetRole(server, m.id, Role.REGULAR)) Doing(t("people.makeRegular"), at) {
                    app.did(server.address, "role") { put("user", m.id); put("role", "regular") }
                }
            }
        }
    }
    item(key = "timed-out") {
        Column {
            Heading(t("android.mod.timedOut"))
            if (timedOut.isEmpty()) Hint(t("android.mod.nobodyTimedOut"))
        }
    }
    items(timedOut, key = { "out-" + it.id }) { m ->
        PersonRow(server, m, t("dialogs.bans.until", "date" to fullTime(m.mutedUntil ?: 0))) { at ->
            if (canModerate(server, m.id)) Doing(t("people.endTimeout"), at) { app.endTimeout(server.address, m.id) }
        }
    }
    item(key = "invites") {
        // A tab of its own in the web client, a page of its own here.
        Column(Modifier.padding(top = S5)) {
            Deed(t("dialogs.moderation.tabInvites"), t("android.mod.invites"), danger = false) { app.nav.to(Place.Invites(server.address)) }
        }
    }
}

private fun LazyListScope.bans(app: AppState, server: Server, bans: Bans, load: () -> Unit) {
    items(bans.all, key = { it.user }) { b ->
        val name = plain(b.name ?: server.nameOf(b.user), 64)
        WithButton(
            { at ->
                Column(at.padding(vertical = S1)) {
                    Say(name, lines = 2)
                    Say(banLine(server, b), style = Small, color = look.text3)
                }
            },
            { at -> Button(t("dialogs.bans.lift"), { app.askToLift(server.address, b.user, name, load) }, at) },
        )
    }
    // As in the log: not the row it opened with.
    item(key = if (bans.all.isEmpty()) "none" else "end") {
        Column {
            when (bans.asking) {
                Loading.FAILED -> Failed(load)
                Loading.DONE -> if (bans.all.isEmpty()) Hint(t("dialogs.bans.empty"))
                else -> if (bans.all.isEmpty()) Hint(t("chat.loading"))
            }
            if (bans.asking == Loading.DONE) Hint(t("dialogs.bans.note"))
        }
    }
}

/** A ban is not lifted by a slip of the thumb: what it was for is gone with it. */
internal fun AppState.askToLift(server: String, user: String, name: String, then: () -> Unit) = nav.up(
    Place.Confirm(t("android.mod.liftTitle", "name" to name), t("android.mod.liftBody"), t("dialogs.bans.lift"), danger = false) {
        scope.launch {
            did(server, "unban") { put("user", user) }
            then()
        }
    },
)
