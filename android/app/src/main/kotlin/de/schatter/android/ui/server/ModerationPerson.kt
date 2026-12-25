package de.schatter.android.ui.server

import de.schatter.android.ui.people.hasRegular
import de.schatter.android.ui.people.canBan
import de.schatter.android.ui.people.canSetRole
import de.schatter.android.ui.people.canModerate
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.ColumnScope
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.widthIn
import androidx.compose.foundation.rememberScrollState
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
import androidx.compose.ui.semantics.heading
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.unit.dp
import de.schatter.android.AppState
import de.schatter.android.core.Role
import de.schatter.android.core.Server
import de.schatter.android.core.WireJson
import de.schatter.android.core.text
import de.schatter.android.ui.Place
import de.schatter.android.ui.app
import de.schatter.android.ui.parts.Avatar
import de.schatter.android.ui.parts.Button
import de.schatter.android.ui.parts.Say
import de.schatter.android.ui.t
import de.schatter.android.ui.theme.*
import kotlinx.coroutines.launch
import kotlinx.serialization.Serializable
import kotlinx.serialization.json.JsonNull
import kotlinx.serialization.json.JsonObject
import kotlinx.serialization.json.decodeFromJsonElement
import kotlinx.serialization.json.put

/** How someone got here (core/src/wire.rs, `MemberInfo`). */
@Serializable
internal data class MemberInfo(
    val name: String = "",
    @kotlinx.serialization.SerialName("joined_at") val joinedAt: Long = 0,
    val invite: String? = null,
    @kotlinx.serialization.SerialName("invited_by") val invitedBy: String? = null,
)

/** A role someone can be given: how the web client's menu calls it, and what it will mean for them. */
internal class RoleStep(val role: Role, val label: String, val what: String)

/** What [user]'s role can be changed to, in the steps of the web client's menu (PersonCard.svelte). */
internal fun roleSteps(server: Server, user: String): List<RoleStep> {
    val theirs = server.members[user]?.role ?: return emptyList()
    val base = if (server.hasRegular) Role.REGULAR else Role.MEMBER
    val guests = server.info?.guests == true
    val steps = when (theirs) {
        Role.ADMIN -> listOf(RoleStep(base, "people.removeAdmin", "android.mod.removeAdminBody"))
        Role.MOD -> listOf(
            RoleStep(Role.ADMIN, "people.makeAdmin", "android.mod.makeAdminBody"),
            RoleStep(base, "people.removeMod", "android.mod.removeModBody"),
        )
        Role.REGULAR, Role.MEMBER -> listOf(
            if (theirs == Role.MEMBER) RoleStep(Role.REGULAR, "people.makeRegular", if (guests) "android.mod.makeRegularBody" else "android.mod.makeRegularOpenBody")
            else RoleStep(Role.MEMBER, "people.removeRegular", if (guests) "android.mod.removeRegularBody" else "android.mod.removeRegularOpenBody"),
            RoleStep(Role.MOD, "people.makeMod", "android.mod.makeModBody"),
            RoleStep(Role.ADMIN, "people.makeAdmin", "android.mod.makeAdminBody"),
        )
        Role.OWNER, Role.UNKNOWN -> emptyList()
    }
    return steps.filter { canSetRole(server, user, it.role) }
}

internal suspend fun AppState.endTimeout(server: String, user: String) = did(server, "timeout") { put("user", user); put("until", JsonNull) }

/** One person: where they stand, and everything one may do about it. [open] asks for the rest of a [Measure]. */
@Composable
internal fun ColumnScope.OnePerson(server: Server, user: String, open: (Measure) -> Unit) {
    val app = app
    val scope = rememberCoroutineScope()
    val member = server.members[user]
    var info: MemberInfo? by remember(user) { mutableStateOf(null) }
    val bans = remember(server.address) { Bans(app.core, server.address) }
    LaunchedEffect(user, server.ready) {
        if (!server.ready) return@LaunchedEffect
        val told = app.core.askFor(server.address, "member_info", "member_info", { (it["info"] as? JsonObject)?.text("user") == user }) { put("user", user) }
        info = told?.get("info")?.let { try { WireJson.decodeFromJsonElement<MemberInfo>(it) } catch (_: Exception) { null } }
        Names(app.core, server.address).want(listOf(info?.invitedBy))
    }
    // Only who is no member can be banned.
    LaunchedEffect(user, server.ready, member == null) { if (server.ready && member == null) bans.load() }
    val name = plain(member?.name ?: server.former[user] ?: info?.name?.ifEmpty { null } ?: server.nameOf(user), 64)
    val now = nowUntil(remember(member) { listOfNotNull(member?.mutedUntil) })
    val out = member?.mutedUntil?.takeIf { it > now }

    Column(
        Modifier.weight(1f).align(Alignment.CenterHorizontally).widthIn(max = 640.dp).fillMaxWidth()
            .verticalScroll(rememberScrollState()).padding(horizontal = S4).padding(bottom = S5),
        Arrangement.spacedBy(S3),
    ) {
        Row(Modifier.fillMaxWidth().padding(vertical = S2), Arrangement.spacedBy(S4), Alignment.CenterVertically) {
            Avatar(server, user, 56.dp, dim = member?.online != true)
            Column(Modifier.weight(1f)) {
                Say(name, Modifier.semantics { heading() }, Large, lines = 2)
                val role = when (member?.role) {
                    Role.OWNER -> t("people.role.owner")
                    Role.ADMIN -> t("people.role.admin")
                    Role.MOD -> t("people.role.mod")
                    Role.REGULAR -> t("people.role.regular")
                    // Without the role between, everyone who joined is a member.
                    Role.MEMBER -> t(if (server.hasRegular) "people.role.member" else "people.role.regular")
                    Role.UNKNOWN -> null
                    null -> t("people.status.gone")
                }
                if (role != null) Say(role, color = look.text2)
                info?.takeIf { member != null && it.joinedAt > 0 }?.let { Say("${t("people.memberSince")} ${fullDate(it.joinedAt)}", style = Small, color = look.text3) }
            }
        }

        if (member == null) {
            val ban = bans.all.firstOrNull { it.user == user }
            when {
                ban != null -> {
                    Say("${t("android.mod.banned")} ${banLine(server, ban)}", color = look.text2)
                    Button(t("dialogs.bans.lift"), { app.askToLift(server.address, user, name) { scope.launch { bans.load() } } }, Modifier.fillMaxWidth())
                }
                bans.asking == Loading.FAILED -> Failed { scope.launch { bans.load() } }
            }
            return@Column
        }
        if (!canModerate(server, user)) {
            Hint(t("android.mod.notBelow"))
            return@Column
        }

        if (out != null) {
            WithButton(
                { at ->
                    Column(at) {
                        Say(t("android.mod.timedOut"), style = BodyStrong)
                        Say(t("dialogs.bans.until", "date" to fullTime(out)), style = Small, color = look.text2)
                    }
                },
                { at -> Doing(t("people.endTimeout"), at) { app.endTimeout(server.address, user) } },
            )
        } else Deed(t("people.timeOut"), t("dialogs.moderate.timeoutLead"), danger = false) { open(Measure.TIMEOUT) }
        Deed(t("people.kick"), t("dialogs.moderate.kickLead"), danger = true) { open(Measure.KICK) }
        if (canBan(server, user)) Deed(t("people.ban"), t("dialogs.moderate.banLead"), danger = true) { open(Measure.BAN) }

        val steps = roleSteps(server, user)
        if (steps.isNotEmpty()) {
            Heading(t("android.mod.role"), S3)
            for (step in steps) {
                val label = t(step.label)
                val what = t(step.what, "name" to name)
                Deed(label, what, danger = false) {
                    app.nav.up(Place.Confirm("$label: $name", what, label, danger = false) {
                        app.scope.launch { app.did(server.address, "role") { put("user", user); put("role", step.role.name.lowercase()) } }
                    })
                }
            }
        }
    }
}
