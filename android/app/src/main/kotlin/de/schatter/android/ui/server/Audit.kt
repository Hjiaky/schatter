package de.schatter.android.ui.server

import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.lazy.LazyListScope
import androidx.compose.foundation.lazy.items
import androidx.compose.foundation.text.BasicText
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Modifier
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.SpanStyle
import androidx.compose.ui.text.buildAnnotatedString
import androidx.compose.ui.text.withStyle
import androidx.compose.ui.unit.dp
import de.schatter.android.core.Core
import de.schatter.android.core.Server
import de.schatter.android.core.WireJson
import de.schatter.android.core.flag
import de.schatter.android.core.long
import de.schatter.android.core.text
import de.schatter.android.ui.Words
import de.schatter.android.ui.parts.Avatar
import de.schatter.android.ui.parts.Button
import de.schatter.android.ui.parts.Kind
import de.schatter.android.ui.parts.Say
import de.schatter.android.ui.t
import de.schatter.android.ui.theme.*
import kotlinx.serialization.Serializable
import kotlinx.serialization.json.JsonArray
import kotlinx.serialization.json.JsonElement
import kotlinx.serialization.json.JsonObject
import kotlinx.serialization.json.decodeFromJsonElement
import kotlinx.serialization.json.put

/** An entry of the audit log, as the core passes it on (core/src/wire.rs, `AuditEntry`). */
@Serializable
internal data class AuditEntry(
    val seq: Long,
    val actor: String,
    val at: Long,
    val act: String = "",
    /** Whether [actor] signed it; null where nobody did, so that it is only the server's word. */
    val verified: Boolean? = null,
)

/** What is kept of an entry: [act] is read once, when it comes. */
internal class Logged(val seq: Long, val actor: String, val at: Long, val act: JsonObject?, val verified: Boolean?)

/** Entries read of one page, and kept in all: what a server sends beyond that is left out. */
private const val PAGE = 200
private const val KEPT = 5000

/**
 * Where to ask for older entries from, if anywhere: where the server said to go on, which gets past
 * entries this reader is not shown; else the oldest one here. Only ever further back than what was
 * asked last: a server that says there is more and names no older place is not asked again.
 */
internal fun olderFrom(next: Long?, oldest: Long?, asked: Long?): Long? {
    fun back(from: Long?) = from?.takeIf { it > 0 && (asked == null || it < asked) }
    return back(next) ?: back(oldest)
}

/** The audit log of a server, page by page. A page is asked for when the person asks, never by itself. */
internal class AuditLog(private val core: Core, private val server: String) {
    var entries: List<Logged> by mutableStateOf(emptyList())
        private set
    /** Where older entries are asked for from; null: there are none. */
    var older: Long? by mutableStateOf(null)
        private set
    var asking: Loading by mutableStateOf(Loading.NOTHING_YET)
        private set
    private val names = Names(core, server)
    private var turn = 0

    /** The newest page, or with [more] the next one. */
    suspend fun load(more: Boolean = false) {
        if (more && asking == Loading.WAITING) return
        val from = if (more) older ?: return else null
        val mine = ++turn
        asking = Loading.WAITING
        val page = core.askFor(server, "audit_get", "audit") { if (from != null) put("before", from) }
        // Another was asked for since.
        if (mine != turn) return
        if (page == null) {
            asking = Loading.FAILED
            return
        }
        val came = (page["entries"] as? JsonArray).orEmpty().take(PAGE).mapNotNull(::read).filter { from == null || it.seq < from }
        entries = ((if (from == null) emptyList() else entries) + came).distinctBy { it.seq }.sortedByDescending { it.seq }.take(KEPT)
        older = if (page.flag("more") && entries.size < KEPT) olderFrom(page.long("next"), entries.lastOrNull()?.seq, from) else null
        asking = Loading.DONE
        names.want(came.flatMap { listOf(it.actor, it.act?.text("user"), it.act?.text("author")) })
    }

    private fun read(e: JsonElement): Logged? = try {
        WireJson.decodeFromJsonElement<AuditEntry>(e).let { Logged(it.seq, it.actor, it.at, readAct(it.act), it.verified) }
    } catch (_: Exception) {
        null
    }
}

/** The log, as the rows of a list. */
internal fun LazyListScope.auditRows(server: Server, log: AuditLog, onMore: () -> Unit, onRetry: () -> Unit) {
    items(log.entries, key = { it.seq }) { AuditRow(server, it) }
    // Another row than the last one while there is nothing: a list keeps to the row it shows, and
    // would open at its end.
    item(key = if (log.entries.isEmpty()) "none" else "end") {
        when {
            log.asking == Loading.FAILED -> Failed(if (log.entries.isEmpty()) onRetry else onMore)
            log.asking == Loading.WAITING && log.entries.isEmpty() || log.asking == Loading.NOTHING_YET -> Hint(t("chat.loading"))
            log.older != null -> Button(t("dialogs.audit.older"), onMore, Modifier.padding(top = S3).fillMaxWidth(), enabled = log.asking != Loading.WAITING)
            log.entries.isEmpty() -> Hint(t("dialogs.audit.empty"))
        }
    }
}

@Composable
private fun AuditRow(server: Server, e: Logged) {
    val what = remember(e, server.members, server.former, server.channels, server.groups, server.info, Words.language) { describe(server, e.act) }
    val actor = called(server, e.actor)
    val mark = t(
        when (e.verified) {
            true -> "dialogs.audit.signed"
            false -> "dialogs.audit.badSignature"
            null -> "dialogs.audit.unsigned"
        },
    )
    Row(Modifier.fillMaxWidth().semantics(mergeDescendants = true) {}.padding(vertical = S2), Arrangement.spacedBy(S3)) {
        Avatar(server, e.actor, 32.dp, Modifier.padding(top = 2.dp))
        Column(Modifier.weight(1f)) {
            BasicText(
                buildAnnotatedString {
                    withStyle(SpanStyle(fontWeight = BodyStrong.fontWeight)) { append(actor) }
                    append(" ")
                    append(what)
                },
                style = Body.copy(color = look.text),
            )
            // One its actor did not sign, or signed wrongly, is marked as one not to trust.
            Say("${fullTime(e.at)} · $mark", style = Small, color = if (e.verified == true) look.text3 else look.danger)
        }
    }
}
