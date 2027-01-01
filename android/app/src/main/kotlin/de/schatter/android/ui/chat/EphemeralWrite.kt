package de.schatter.android.ui.chat

import android.content.ActivityNotFoundException
import android.content.Context
import android.net.Uri
import android.provider.OpenableColumns
import android.view.inputmethod.EditorInfo
import androidx.activity.compose.LocalActivity
import androidx.activity.compose.rememberLauncherForActivityResult
import androidx.activity.result.contract.ActivityResultContracts
import androidx.compose.foundation.background
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.BoxScope
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.runtime.Composable
import androidx.compose.runtime.DisposableEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableIntStateOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.ExperimentalComposeUiApi
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.platform.InterceptPlatformTextInput
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.platform.PlatformTextInputMethodRequest
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.semantics.toggleableState
import androidx.compose.ui.state.ToggleableState
import androidx.compose.ui.unit.dp
import androidx.lifecycle.compose.collectAsStateWithLifecycle
import de.schatter.android.core.EphPick
import de.schatter.android.core.EphRefused
import de.schatter.android.core.Limits
import de.schatter.android.core.Server
import de.schatter.android.core.isEncrypted
import de.schatter.android.ui.app
import de.schatter.android.ui.parts.Button
import de.schatter.android.ui.parts.Field
import de.schatter.android.ui.parts.Icon
import de.schatter.android.ui.parts.IconButton
import de.schatter.android.ui.parts.Kind
import de.schatter.android.ui.parts.Label
import de.schatter.android.ui.parts.Say
import de.schatter.android.ui.parts.Secret
import de.schatter.android.ui.parts.Segments
import de.schatter.android.ui.parts.Sheet
import de.schatter.android.ui.parts.SheetBody
import de.schatter.android.ui.parts.press
import de.schatter.android.ui.t
import de.schatter.android.ui.theme.*
import de.schatter.android.ui.tn
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.launch
import kotlinx.coroutines.withContext
import java.io.ByteArrayOutputStream

/** How long one can be shown (client/src/components/Chat.svelte, `TTLS`). */
private val TTLS = listOf(60 to "chat.eph.ttl.minute", 600 to "chat.eph.ttl.tenMinutes", 3600 to "chat.eph.ttl.hour", 86_400 to "chat.eph.ttl.day")

/** Files one message carries at most, whatever a server says (core/src/ephemeral.rs, `MAX_FILES`). */
private const val FILES = 10

/** Bytes of all of them together, whatever a server says (`MAX_BYTES` there): they are read into memory. */
private const val BYTES = 8L * 1024 * 1024

/** What a server takes of files, as far as any client sends it. */
internal fun ephMost(limits: Limits): Long = limits.ephFiles.coerceIn(0, BYTES)

/** What is being written, for as long as the sheet is up. Never part of what the system saves of a screen. */
private class Writing(val server: String, val channel: String) {
    var text by mutableStateOf("")
    var files by mutableStateOf(emptyList<EphPick>())
    var ttl by mutableIntStateOf(600)
    var busy by mutableStateOf(false)
    /** Why it did not go, or a file was not taken. */
    var wrong: String? by mutableStateOf(null)
}

/** Kept over a turn of the phone, which draws everything anew, and over nothing else. */
private var writing: Writing? = null

/** Whether one may write one here at all, and add files to it. */
internal fun mayWriteEphemeral(server: Server, channel: String): Boolean =
    server.ready && server.has("eph") && server.can("send", channel) &&
        // One that waits for a key would go out at a time nobody thinks of it any more.
        (!isEncrypted(channel) || server.encrypted(channel)?.access?.open == true) && (server.me?.mutedUntil ?: 0) <= System.currentTimeMillis()

internal fun mayAttachEphemeral(server: Server, channel: String): Boolean =
    (server.info?.limits?.ephFiles ?: 0) > 0 && !server.isGuest && (server.dm(channel) != null || server.can("attach", channel))

/** Writing an ephemeral message: what it is, the text, its files, and how long it is shown. */
@Composable
fun BoxScope.EphemeralSheet(server: String, channel: String) {
    val app = app
    val context = LocalContext.current
    val activity = LocalActivity.current
    val servers by app.core.servers.collectAsStateWithLifecycle()
    val on = servers.firstOrNull { it.address == server }
    val w = remember { writing?.takeIf { it.server == server && it.channel == channel } ?: Writing(server, channel).also { writing = it } }
    DisposableEffect(w) {
        onDispose { if (activity?.isChangingConfigurations != true && writing === w) writing = null }
    }
    Secret()
    Sheet(app.nav::down, t("chat.eph.label")) {
        SheetBody {
            if (on == null || !mayWriteEphemeral(on, channel)) {
                return@SheetBody Say(t(if (on?.ready == true) "chat.readOnly" else "core.conn.notConnected"), color = look.text2)
            }
            val dm = on.dm(channel) != null
            Say(t(if (isEncrypted(channel)) "encrypted.eph" else if (channel in on.sealed) "chat.eph.modeSealed" else if (dm) "chat.eph.modeDm" else "chat.eph.mode"), style = Small, color = look.text2)
            val label = on.channel(channel)?.let { "#${it.name}" } ?: on.dm(channel)?.let { on.nameOf(it.peer) } ?: ""
            val most = on.info?.limits?.contentMax ?: 4000
            NothingLearned {
                Field(w.text, { w.text = it }, Modifier.fillMaxWidth(), placeholder = t("chat.eph.placeholder", "label" to label), lines = 8, enabled = !w.busy)
            }
            val length = lengthOf(w.text.trim())
            if (length > most - 400) Say("${most - length}", style = Small, color = if (length > most) look.danger else look.text3)

            for (file in w.files) Picked(file, { w.files = w.files.map { if (it === file) EphPick(it.name, it.bytes, !it.spoiler) else it } }) {
                w.files = w.files.filter { it !== file }
            }
            if (mayAttachEphemeral(on, channel)) {
                val pick = rememberLauncherForActivityResult(ActivityResultContracts.OpenMultipleDocuments()) { uris ->
                    app.scope.launch { take(context, on, w, uris) }
                }
                Button(t("chat.attach"), {
                    try {
                        pick.launch(arrayOf("*/*"))
                    } catch (_: ActivityNotFoundException) {
                        w.wrong = t("android.eph.noApp")
                    }
                }, icon = "clip", enabled = !w.busy)
            }
            Column(verticalArrangement = Arrangement.spacedBy(S2)) {
                Label(t("chat.eph.ttl"))
                Segments(TTLS.map { (seconds, key) -> seconds to t(key) }, w.ttl, { w.ttl = it })
            }
            w.wrong?.let { Say(it, style = Small, color = look.danger) }
            val ready = !w.busy && length <= most && (length > 0 || w.files.isNotEmpty())
            Button(t("chat.send"), {
                w.busy = true
                w.wrong = null
                // Not this sheet's own: closed while it is under way, the message goes all the same.
                app.scope.launch {
                    val refused = app.core.ephemeral.say(server, channel, w.text.trim(), w.ttl, w.files, app.store.settings.value.stripLocation)
                    w.busy = false
                    when {
                        writing !== w -> if (refused != null) app.nav.remark = why(refused)
                        refused != null -> w.wrong = why(refused)
                        else -> app.nav.down()
                    }
                }
            }, Modifier.fillMaxWidth(), Kind.PRIMARY, enabled = ready, icon = "send")
        }
    }
}

private fun why(no: EphRefused): String =
    if (no.why == "core.msg.filesPerMsg") tn("core.msg.filesPerMsg", no.limit.toInt()) else t(no.why, "size" to ephAmount(no.limit))

@Composable
private fun Picked(file: EphPick, onSpoiler: () -> Unit, onRemove: () -> Unit) = Row(
    Modifier.fillMaxWidth().clip(RoundedCornerShape(RadiusS)).background(look.fill).padding(start = S3),
    Arrangement.spacedBy(S2), Alignment.CenterVertically,
) {
    Icon("file")
    Column(Modifier.weight(1f)) {
        Say(file.name, style = Small, lines = 1)
        Say(ephAmount(file.bytes.size.toLong()), style = Small, color = look.text3, lines = 1)
    }
    Row(
        Modifier.press(onSpoiler, role = Role.Checkbox).semantics { toggleableState = ToggleableState(file.spoiler) }.heightIn(min = Touch).padding(horizontal = S2),
        Arrangement.spacedBy(S1), Alignment.CenterVertically,
    ) {
        if (file.spoiler) Icon("check", size = 16.dp, color = look.accent)
        Say(t("chat.spoiler"), style = Small, color = if (file.spoiler) look.accent else look.text2, lines = 1)
    }
    IconButton("x", t("chat.file.remove", "name" to file.name), onRemove, size = 18.dp)
}

/** Reads what was picked into memory, as much of it as the server takes; the rest is said and left out. */
private suspend fun take(context: Context, server: Server, w: Writing, uris: List<Uri>) {
    val limits = server.info?.limits ?: return
    val count = limits.filesPerMsg.coerceIn(1, FILES)
    w.wrong = null
    for (uri in uris) {
        if (w.files.size >= count) {
            w.wrong = tn("chat.filesMost", count)
            break
        }
        val room = ephMost(limits) - w.files.sumOf { it.bytes.size.toLong() }
        val (name, bytes) = withContext(Dispatchers.IO) { ephNameOf(context, uri) to ephBytes(context, uri, room) }
        when {
            bytes == null -> w.wrong = t("core.file.notLoaded")
            bytes.isEmpty() -> w.wrong = t("chat.file.empty", "name" to name)
            bytes.size > room -> w.wrong = t("chat.eph.tooLarge", "size" to ephAmount(ephMost(limits)))
            w.files.any { it.bytes.contentEquals(bytes) } -> w.wrong = t("chat.file.duplicate")
            else -> w.files += EphPick(name, bytes)
        }
    }
}

private fun ephNameOf(context: Context, uri: Uri): String = try {
    context.contentResolver.query(uri, arrayOf(OpenableColumns.DISPLAY_NAME), null, null, null)?.use { if (it.moveToFirst()) it.getString(0) else null }
} catch (_: Exception) {
    null
} ?: uri.lastPathSegment?.substringAfterLast('/') ?: "file"

/** The bytes of a file, [room] and one more at most: that one says it was too large. Null if it cannot be read. */
internal fun ephBytes(context: Context, uri: Uri, room: Long): ByteArray? = try {
    context.contentResolver.openInputStream(uri)?.use { from ->
        val out = ByteArrayOutputStream()
        val part = ByteArray(64 * 1024)
        while (out.size() <= room) {
            val got = from.read(part, 0, minOf(part.size.toLong(), room + 1 - out.size()).toInt())
            if (got <= 0) break
            out.write(part, 0, got)
        }
        out.toByteArray()
    }
} catch (_: Exception) {
    null
}

/** Has the keyboard take what is typed in [content] for something it is not to learn from. */
@OptIn(ExperimentalComposeUiApi::class)
@Composable
private fun NothingLearned(content: @Composable () -> Unit) = InterceptPlatformTextInput(
    interceptor = { request, next ->
        next.startInputMethod(PlatformTextInputMethodRequest { info ->
            request.createInputConnection(info).also { info.imeOptions = info.imeOptions or EditorInfo.IME_FLAG_NO_PERSONALIZED_LEARNING }
        })
    },
    content = content,
)
