package de.schatter.android.ui.people

import de.schatter.android.core.Role
import de.schatter.android.core.Server

// What one may do with a person here, by the web client's rules (client/src/lib/server.svelte.ts,
// PersonCard.svelte). It decides only what is offered: whether something is done, the server says.
// Nothing here draws, asks or knows a clock, so every rule can be read off a test.

/** An admin or the owner. */
val Server.canManage: Boolean get() = atLeast(Role.ADMIN)

val Server.canModerate: Boolean get() = has("mod") && atLeast(Role.MOD)

/** Whether the server has the role between guest and moderator: it says so, or someone bears it. */
val Server.hasRegular: Boolean get() = has("regular") || members.values.any { it.role == Role.REGULAR }

val Server.casesOn: Boolean get() = has("cases")

/** The owner switches cases and gives them away. */
val Server.canSwitchCases: Boolean get() = me?.role == Role.OWNER && has("cases_switch")

/** Whether one may write to [user] alone or poke them: a guest only whom they have a conversation with. */
fun Server.canReach(user: String): Boolean = !isGuest || dms.any { it.peer == user }

/** Whether one may moderate [user]: only someone strictly below. Who is no member (any more) is below everyone. */
fun Server.outranks(user: String): Boolean {
    val mine = me ?: return false
    return canModerate && user != mine.id && mine.role > (members[user]?.role ?: Role.UNKNOWN)
}

/** Giving or taking a role: the words for it, and the role they have then. */
data class RoleChange(val key: String, val to: Role)

/** What is offered for one person, in the order the web client's menu has it. */
data class Rights(
    val self: Boolean = false,
    val message: Boolean = false,
    val poke: Boolean = false,
    /** How they are connected, and since when they are a member. */
    val details: Boolean = false,
    /** Through whose invite they came. */
    val origin: Boolean = false,
    val block: Boolean = false,
    val roles: List<RoleChange> = emptyList(),
    val bot: Boolean = false,
    val groups: Boolean = false,
    val gift: Boolean = false,
    /** Muting them in voice and putting them out of it. */
    val voice: Boolean = false,
    /** A time-out, a kick, a ban. */
    val moderate: Boolean = false,
)

/** What one may do with [user] now. Nothing while the server does not answer. */
fun Server.rights(user: String): Rights {
    val mine = me ?: return Rights()
    val self = user == mine.id
    val them = members[user]
    if (!ready || them == null) return Rights(self = self)
    val below = !self && them.role < mine.role
    val reach = !self && canReach(user)
    return Rights(
        self = self,
        message = reach && has("dm"),
        poke = reach && them.online && has("poke"),
        details = has("presence") && (self || !isGuest),
        origin = canModerate,
        block = !self && has("dm"),
        roles = if (below) roleChanges(mine.role, them.role) else emptyList(),
        bot = below && canManage && has("bot"),
        groups = canManage && groups.isNotEmpty(),
        gift = canSwitchCases && casesOn,
        voice = outranks(user) && voice[user]?.channel != null,
        moderate = outranks(user),
    )
}

private fun Server.roleChanges(mine: Role, theirs: Role): List<RoleChange> = buildList {
    // What someone is without a role above it: on a server without guests everybody is a plain member.
    val floor = if (hasRegular) Role.REGULAR else Role.MEMBER
    if (mine == Role.OWNER) {
        add(if (theirs == Role.ADMIN) RoleChange("people.removeAdmin", floor) else RoleChange("people.makeAdmin", Role.ADMIN))
    }
    if (hasRegular && mine >= Role.MOD) when (theirs) {
        Role.MEMBER -> add(RoleChange("people.makeRegular", Role.REGULAR))
        Role.REGULAR -> add(RoleChange("people.removeRegular", Role.MEMBER))
        else -> {}
    }
    if (canManage && has("mod")) when (theirs) {
        Role.MEMBER, Role.REGULAR -> add(RoleChange("people.makeMod", Role.MOD))
        Role.MOD -> add(RoleChange("people.removeMod", floor))
        else -> {}
    }
}

/** Whether one may act on [user]: only on someone below oneself. Who is no member ranks lowest. */
internal fun canModerate(server: Server, user: String): Boolean {
    val me = server.me ?: return false
    return server.canModerate && user != me.id && me.role > (server.members[user]?.role ?: Role.UNKNOWN)
}

internal fun canBan(server: Server, user: String): Boolean = canModerate(server, user)

/** Whether one may give [user] the role [role]: moderators make members and guests, admins the rest, each only below themselves. */
internal fun canSetRole(server: Server, user: String, role: Role): Boolean {
    val me = server.me ?: return false
    val theirs = server.members[user]?.role ?: return false
    if (!canModerate(server, user) || role >= me.role || role == theirs) return false
    return when (role) {
        Role.MEMBER -> true
        Role.REGULAR -> server.hasRegular
        // Above: only an admin is above a moderator, only the owner above an admin.
        Role.MOD, Role.ADMIN -> true
        // Handing a server over is not offered, as in the web client.
        Role.OWNER, Role.UNKNOWN -> false
    }
}
