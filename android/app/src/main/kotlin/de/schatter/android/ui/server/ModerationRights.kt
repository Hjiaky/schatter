package de.schatter.android.ui.server

import de.schatter.android.core.Role
import de.schatter.android.core.Server

// Who may do what to whom (client/src/lib/server.svelte.ts, PersonCard.svelte). It decides only what
// is offered: the server decides again at every request.
// TODO(people): goes when ui/people/Rights.kt is there, which has the same functions.

/** Whether one is a moderator here at all: sees the bans and the log. */
internal fun moderates(server: Server): Boolean = server.has("mod") && server.atLeast(Role.MOD)

/** The server tells members from guests. */
internal fun hasRegular(server: Server): Boolean =
    server.has("regular") || server.members.values.any { it.role == Role.REGULAR }

/** Whether one may act on [user]: only on someone below oneself. Who is no member ranks lowest. */
internal fun canModerate(server: Server, user: String): Boolean {
    val me = server.me ?: return false
    return moderates(server) && user != me.id && me.role > (server.members[user]?.role ?: Role.UNKNOWN)
}

internal fun canBan(server: Server, user: String): Boolean = canModerate(server, user)

/** Whether one may give [user] the role [role]: moderators make members and guests, admins the rest, each only below themselves. */
internal fun canSetRole(server: Server, user: String, role: Role): Boolean {
    val me = server.me ?: return false
    val theirs = server.members[user]?.role ?: return false
    if (!canModerate(server, user) || role >= me.role || role == theirs) return false
    return when (role) {
        Role.MEMBER -> true
        Role.REGULAR -> hasRegular(server)
        // Above: only an admin is above a moderator, only the owner above an admin.
        Role.MOD, Role.ADMIN -> true
        // Handing a server over is not offered, as in the web client.
        Role.OWNER, Role.UNKNOWN -> false
    }
}
