package de.schatter.android.ui.server

import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.BoxScope
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.setValue
import androidx.compose.ui.Modifier
import de.schatter.android.core.Server
import de.schatter.android.core.WireJson
import de.schatter.android.core.text
import de.schatter.android.ui.Place
import de.schatter.android.ui.app
import de.schatter.android.ui.parts.Button
import de.schatter.android.ui.parts.Field
import de.schatter.android.ui.parts.Kind
import de.schatter.android.ui.parts.Say
import de.schatter.android.ui.parts.Sheet
import de.schatter.android.ui.parts.SheetBody
import de.schatter.android.ui.parts.Toggle
import de.schatter.android.ui.t
import de.schatter.android.ui.theme.*
import kotlinx.coroutines.launch
import kotlinx.serialization.json.JsonObject
import kotlinx.serialization.json.buildJsonObject
import kotlinx.serialization.json.decodeFromJsonElement
import kotlinx.serialization.json.put

/** What needs saying more about before it is done; `k` is the action's name (core/src/wire.rs, `Action`). */
internal enum class Measure(val k: String, val title: String, val lead: String, val action: String) {
    TIMEOUT("timeout", "dialogs.moderate.titleTimeout", "dialogs.moderate.timeoutLead", "dialogs.moderate.actionTimeout"),
    KICK("kick", "dialogs.moderate.titleKick", "dialogs.moderate.kickLead", "dialogs.moderate.actionKick"),
    BAN("ban", "dialogs.moderate.titleBan", "dialogs.moderate.banLead", "dialogs.moderate.actionBan"),
}

// In seconds, as in Dialogs.svelte.
private val TIMEOUTS = listOf(
    600L to "dialogs.moderate.tenMinutes", 3600L to "dialogs.moderate.hour", 86400L to "dialogs.moderate.day",
    604800L to "dialogs.moderate.week", 2419200L to "dialogs.moderate.fourWeeks",
)
private val BANS = listOf(
    0L to "dialogs.moderate.untilLifted", 3600L to "dialogs.moderate.hour", 86400L to "dialogs.moderate.day", 604800L to "dialogs.moderate.week",
)
private val PURGES = listOf(
    0L to "dialogs.moderate.purgeNothing", 3600L to "dialogs.moderate.purgeHour", 86400L to "dialogs.moderate.purgeDay",
    604800L to "dialogs.moderate.purgeWeek", 3153600000L to "dialogs.moderate.purgeAll",
)

/** A reason as the server takes it: one line of at most [max] characters. */
internal fun reasonOf(text: String, max: Int): String {
    val line = text.filterNot { it in '\u202A'..'\u202E' || it in '\u2066'..'\u2069' }.map { if (it.isISOControl() || it == '\u2028' || it == '\u2029') ' ' else it }.joinToString("")
    return if (line.codePointCount(0, line.length) <= max) line else line.substring(0, line.offsetByCodePoints(0, max))
}

/** What is stated, and signed, for [measure]. Times in seconds; 0 is none. */
internal fun fieldsOf(measure: Measure, user: String, seconds: Long, purge: Long, blockAddr: Boolean, reason: String, now: Long): JsonObject = buildJsonObject {
    put("user", user)
    if (measure != Measure.KICK && seconds > 0) put("until", now + seconds * 1000)
    if (reason.isNotBlank()) put("reason", reason.trim())
    if (measure == Measure.BAN) {
        if (purge > 0) put("purge", purge)
        if (blockAddr) put("block_addr", true)
    }
}

/** A time-out, a kick or a ban: what it does, for how long and why (the dialog `moderate` in Dialogs.svelte). */
@Composable
internal fun BoxScope.MeasureSheet(server: Server, user: String, measure: Measure, onClose: () -> Unit) {
    val app = app
    val name = called(server, user)
    var seconds by rememberSaveable { mutableStateOf(if (measure == Measure.BAN) 0L else 3600L) }
    var purge by rememberSaveable { mutableStateOf(0L) }
    var blockAddr by rememberSaveable { mutableStateOf(false) }
    var reason by rememberSaveable { mutableStateOf("") }
    var busy by remember { mutableStateOf(false) }
    var info: MemberInfo? by remember { mutableStateOf(null) }
    // A new identity needs a new invite: so which one let them in is worth knowing before a ban.
    if (measure == Measure.BAN) LaunchedEffect(user) {
        val told = app.core.askFor(server.address, "member_info", "member_info", { (it["info"] as? JsonObject)?.text("user") == user }) { put("user", user) }
        info = told?.get("info")?.let { try { WireJson.decodeFromJsonElement<MemberInfo>(it) } catch (_: Exception) { null } }
        Names(app.core, server.address).want(listOf(info?.invitedBy))
    }

    fun go() {
        busy = true
        val fields = fieldsOf(measure, user, seconds, purge, blockAddr, reason, System.currentTimeMillis())
        app.scope.launch {
            val done = try {
                app.did(server.address, measure.k) { fields.forEach { (k, v) -> put(k, v) } }
            } finally {
                busy = false
            }
            if (done) onClose()
        }
    }

    Sheet(onClose, t(measure.title, "name" to name)) {
        SheetBody {
            Say(t(measure.lead), color = look.text2)
            info?.takeIf { it.invite != null }?.let {
                Say(
                    if (it.invitedBy == null) t("dialogs.moderate.viaInvite") else t("dialogs.moderate.viaInviteBy", "name" to called(server, it.invitedBy)),
                    style = Small, color = look.text3,
                )
            }
            if (measure != Measure.KICK) {
                Choices(t("dialogs.moderate.forLabel"), (if (measure == Measure.BAN) BANS else TIMEOUTS).map { (s, k) -> s to t(k) }, seconds) { seconds = it }
            }
            if (measure == Measure.BAN) {
                Choices(t("dialogs.moderate.purgeLabel"), PURGES.map { (s, k) -> s to t(k) }, purge) { purge = it }
                Toggle(t("dialogs.moderate.blockAddr"), blockAddr, { blockAddr = it })
            }
            val most = server.info?.limits?.reason?.takeIf { it > 0 } ?: 200
            Field(reason, { reason = reasonOf(it, most) }, label = t("dialogs.moderate.reasonLabel"))
        }
        // Under the thumb however long the rest is.
        Row(Modifier.fillMaxWidth().padding(horizontal = S5).padding(top = S3, bottom = S4), Arrangement.spacedBy(S3)) {
            Button(t("common.cancel"), onClose, Modifier.weight(1f))
            Button(
                t(measure.action),
                {
                    val span = PURGES.firstOrNull { it.first == purge && purge > 0 }?.second
                    if (measure == Measure.BAN && span != null) {
                        // A ban can be lifted, but what was deleted is gone: asked about by itself.
                        app.nav.up(Place.Confirm(t("android.mod.purgeTitle"), t("android.mod.purgeBody", "name" to name, "span" to t(span)), t(measure.action), run = ::go))
                    } else go()
                },
                Modifier.weight(1f), Kind.DANGER, enabled = !busy,
            )
        }
    }
}
