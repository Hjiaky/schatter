package de.schatter.android.ui.server

import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.setValue
import androidx.lifecycle.compose.collectAsStateWithLifecycle
import de.schatter.android.core.Role
import de.schatter.android.core.Server
import de.schatter.android.ui.Place
import de.schatter.android.ui.app
import de.schatter.android.ui.parts.Wrong
import de.schatter.android.ui.said
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.launch

/** One thing asked of a server at a time, and what it said when it refused. */
class Asking(private val scope: CoroutineScope) {
    var busy by mutableStateOf(false)
        private set
    var refused: String? by mutableStateOf(null)

    /** [what] gives null when the server did it, or what it said instead (`core.act`). */
    fun run(done: () -> Unit = {}, what: suspend () -> String?) {
        if (busy) return
        busy = true
        refused = null
        scope.launch {
            try {
                val said = what()
                if (said == null) done() else refused = said.ifEmpty { "core.conn.noResponse" }
            } finally {
                busy = false
            }
        }
    }
}

@Composable
fun rememberAsking(): Asking {
    val scope = rememberCoroutineScope()
    return remember { Asking(scope) }
}

/** What the server said when it refused: its own words, or ours where it said none. */
@Composable
fun Refused(asking: Asking) {
    asking.refused?.let { Wrong(said(it)) }
}

/**
 * The server a page is about; null, and the page [place] closes, once it is not there anymore or
 * one [may] no longer do there what the page is for.
 */
@Composable
fun serverFor(place: Place, address: String, may: (Server) -> Boolean): Server? {
    val app = app
    val all by app.core.servers.collectAsStateWithLifecycle()
    val server = all.firstOrNull { it.address == address }?.takeIf(may)
    LaunchedEffect(server == null, app.nav.pages) {
        // One on top of it closes first, by itself.
        if (server == null && app.nav.pages.lastOrNull() == place) app.nav.back()
    }
    return server
}

/** An admin or the owner. */
val Server.canManage: Boolean get() = atLeast(Role.ADMIN)
val Server.isOwner: Boolean get() = me?.role == Role.OWNER
val Server.guestMode: Boolean get() = has("guests") && info?.guests == true

/** As the web client's `canInvite`. */
val Server.canInvite: Boolean
    get() = when {
        me == null -> false
        !has("mod") -> canManage
        isGuest -> false
        else -> atLeast(Role.MOD) || (info?.memberInvites == true && me.mutedUntil == null)
    }

// A server from before it said its limits has those of the first version of the protocol.
val Server.channelNameLimit: Int get() = info?.limits?.channelName?.takeIf { it > 0 } ?: 48
val Server.serverNameLimit: Int get() = info?.limits?.serverName?.takeIf { it > 0 } ?: 48
val Server.nameLimit: Int get() = info?.limits?.name?.takeIf { it > 0 } ?: 32
const val TOPIC_LIMIT = 200
