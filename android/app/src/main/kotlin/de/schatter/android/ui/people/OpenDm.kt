package de.schatter.android.ui.people

import de.schatter.android.AppState
import de.schatter.android.core.text
import kotlinx.coroutines.flow.filter
import kotlinx.coroutines.flow.first
import kotlinx.coroutines.flow.map
import kotlinx.coroutines.flow.mapNotNull
import kotlinx.coroutines.flow.merge
import kotlinx.coroutines.flow.onSubscription
import kotlinx.coroutines.launch
import kotlinx.coroutines.withTimeoutOrNull
import kotlinx.serialization.json.put

/**
 * Shows the conversation with [user], and has the server begin it if there is none yet
 * (`openDm` in client/src/lib/server.svelte.ts). Whatever lies over the chat goes.
 *
 * Package "conversations" makes this a function of [AppState], which then takes its place
 * wherever it is called; this file goes with that.
 */
fun AppState.openDm(server: String, user: String) {
    val s = core.server(server) ?: return
    val existing = s.dms.firstOrNull { it.peer == user }?.channel
    if (existing == null && !s.canReach(user)) return
    fun show(channel: String) {
        while (nav.sheets.isNotEmpty()) nav.down()
        while (nav.pages.isNotEmpty()) nav.back()
        open(server, channel)
    }
    if (existing != null) return show(existing)
    scope.launch {
        val begun = core.servers.mapNotNull { all -> all.firstOrNull { it.address == server }?.dms?.firstOrNull { it.peer == user } }
            .map { Result.success(it.channel) }
        // A request that is not signed has no id: the first refusal that names nothing is its answer.
        val refused = core.frames.onSubscription { core.ask(server, "dm_open") { put("user", user) } }
            .filter { it.server == server && it.t == "error" && it.frame.text("ref") == null }
            .map { Result.failure<String>(Exception(it.frame.text("message") ?: it.frame.text("code"))) }
        val answer = withTimeoutOrNull(10_000) { merge(begun, refused).first() }
        if (answer == null) nav.remark = "core.conn.noResponse"
        else answer.fold(::show) { nav.remark = it.message }
    }
}
