package de.schatter.android.ui.files

import android.content.ActivityNotFoundException
import android.content.ClipData
import android.content.Context
import android.content.Intent
import android.net.Uri
import androidx.activity.compose.rememberLauncherForActivityResult
import androidx.activity.result.contract.ActivityResultContracts
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.core.content.FileProvider
import de.schatter.android.AppState
import de.schatter.android.core.Core
import de.schatter.android.core.FileRef
import de.schatter.android.core.Said
import de.schatter.android.core.safeFileName
import de.schatter.android.core.text
import de.schatter.android.ui.Words
import de.schatter.android.ui.app
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.flow.first
import kotlinx.coroutines.flow.onSubscription
import kotlinx.coroutines.launch
import kotlinx.coroutines.withContext
import java.io.File
import java.io.IOException
import java.text.NumberFormat
import java.util.UUID

// A file of the server's on its way out of the app: fetched and checked by the core, then opened by
// another app, saved where the person says, or shared.

/** A size as the web client writes it (client/src/lib/util.ts, `formatBytes`). */
fun sizeText(n: Long): String {
    fun one(v: Double) = NumberFormat.getInstance(Words.locale).apply { maximumFractionDigits = 1 }.format(v)
    return when {
        n < 1024 -> "$n B"
        n < 1024 * 1024 -> "${one(n / 1024.0)} KB"
        else -> "${one(n / 1024.0 / 1024.0)} MB"
    }
}

/** Has the core fetch a file and hold it against its hash; throws a [Said] where that fails. */
suspend fun Core.fetch(server: String, ref: FileRef): File {
    val news = mediaNews.onSubscription { media.file(server, ref) }
        .first { it.text("t") == "file" && it.text("server") == server && it.text("id") == ref.id && ("path" in it || "why" in it) }
    return news.text("path")?.let(::File) ?: throw Said(news.text("why") ?: "core.file.notLoaded")
}

/**
 * What another app may be asked to open, by the end of a file's name, and as what. It is a list of
 * what is only looked at or listened to: a program, a page, a drawing with a script in it, or
 * anything not known is never opened from here, only saved. What the sender says it is does not count.
 */
private val OPENED: Map<String, String> = mapOf(
    "png" to "image/png", "jpg" to "image/jpeg", "jpeg" to "image/jpeg", "gif" to "image/gif", "webp" to "image/webp",
    "avif" to "image/avif", "heic" to "image/heic", "heif" to "image/heif", "bmp" to "image/bmp",
    "mp3" to "audio/mpeg", "m4a" to "audio/mp4", "aac" to "audio/aac", "ogg" to "audio/ogg", "oga" to "audio/ogg",
    "opus" to "audio/ogg", "wav" to "audio/x-wav", "flac" to "audio/flac",
    "mp4" to "video/mp4", "m4v" to "video/mp4", "webm" to "video/webm", "mkv" to "video/x-matroska", "mov" to "video/quicktime", "3gp" to "video/3gpp",
    "txt" to "text/plain", "log" to "text/plain", "md" to "text/plain", "csv" to "text/csv",
    "pdf" to "application/pdf", "epub" to "application/epub+zip", "rtf" to "application/rtf",
    "odt" to "application/vnd.oasis.opendocument.text", "ods" to "application/vnd.oasis.opendocument.spreadsheet",
    "odp" to "application/vnd.oasis.opendocument.presentation",
    "docx" to "application/vnd.openxmlformats-officedocument.wordprocessingml.document",
    "xlsx" to "application/vnd.openxmlformats-officedocument.spreadsheetml.sheet",
    "pptx" to "application/vnd.openxmlformats-officedocument.presentationml.presentation",
)

/** The type a file of this name is opened as; null for one that is only ever saved. */
fun opensAs(name: String): String? = OPENED[name.substringAfterLast('.', "").lowercase()]

/** The folder a camera or another app reaches into; see res/xml/file_paths.xml. */
internal fun lent(context: Context, folder: String): File =
    File(File(context.cacheDir, folder), UUID.randomUUID().toString()).apply { mkdirs() }

internal fun addressOf(context: Context, file: File): Uri = FileProvider.getUriForFile(context, context.packageName + ".files", file)

/** Lets go of what was lent to other apps before this start. */
fun clearLent(context: Context) {
    for (folder in listOf("open", "camera")) File(context.cacheDir, folder).deleteRecursively()
}

/** A copy of [file] under its [name], with an address another app can read while it is asked to. */
private suspend fun lend(context: Context, file: File, name: String): Uri = withContext(Dispatchers.IO) {
    val copy = File(lent(context, "open"), safeFileName(name))
    try {
        file.copyTo(copy, overwrite = true)
    } catch (_: IOException) {
        // No room for it, or the system has cleared the cache meanwhile.
        throw Said("android.file.notSaved")
    }
    addressOf(context, copy)
}

private fun Context.begin(intent: Intent): Boolean = try {
    startActivity(intent.addFlags(Intent.FLAG_GRANT_READ_URI_PERMISSION or Intent.FLAG_ACTIVITY_NEW_TASK))
    true
} catch (_: ActivityNotFoundException) {
    false
}

/** Opens a file that was fetched in another app. One that is not in the list stays shut. */
suspend fun openFile(context: Context, file: File, name: String) {
    val type = opensAs(name) ?: throw Said("android.file.onlySaved")
    val view = Intent(Intent.ACTION_VIEW).setDataAndType(lend(context, file, name), type)
    if (!context.begin(view)) throw Said("android.file.noApp")
}

/** Hands a file that was fetched to an app the person picks. */
suspend fun shareFile(context: Context, file: File, name: String) {
    val address = lend(context, file, name)
    val send = Intent(Intent.ACTION_SEND).setType(opensAs(name) ?: "application/octet-stream")
        .putExtra(Intent.EXTRA_STREAM, address).addFlags(Intent.FLAG_GRANT_READ_URI_PERMISSION)
    // The chooser passes the right to read on by this.
    send.clipData = ClipData.newRawUri(null, address)
    if (!context.begin(Intent.createChooser(send, null))) throw Said("android.file.noApp")
}

/** Asks where to save a file that was fetched, and writes it there. */
@Composable
fun rememberSave(): (file: File, name: String) -> Unit {
    val app = app
    var saving by remember { mutableStateOf<File?>(null) }
    // Of no type: the system would otherwise put an ending of its own behind the name.
    val where = rememberLauncherForActivityResult(ActivityResultContracts.CreateDocument("application/octet-stream")) { to ->
        val file = saving
        saving = null
        // In the app's scope: it goes on when the message is no longer on the screen.
        if (to != null && file != null) app.scope.launch { app.nav.remark = save(app, file, to) }
    }
    return { file, name ->
        saving = file
        try {
            where.launch(safeFileName(name))
        } catch (_: ActivityNotFoundException) {
            app.nav.remark = "android.file.noApp"
        }
    }
}

private suspend fun save(app: AppState, file: File, to: Uri): String = withContext(Dispatchers.IO) {
    try {
        // "wt": what is written over goes whole.
        app.context.contentResolver.openOutputStream(to, "wt")!!.use { out -> file.inputStream().use { it.copyTo(out) } }
        "android.file.saved"
    } catch (_: Exception) {
        "android.file.notSaved"
    }
}
