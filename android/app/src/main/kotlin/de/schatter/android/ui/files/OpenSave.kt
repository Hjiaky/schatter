package de.schatter.android.ui.files

import android.content.ActivityNotFoundException
import android.content.Context
import android.content.Intent
import androidx.activity.compose.rememberLauncherForActivityResult
import androidx.activity.result.contract.ActivityResultContracts
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import de.schatter.android.core.Said
import de.schatter.android.ui.app
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.launch
import kotlinx.coroutines.withContext
import java.io.File
import java.io.IOException

// A file of the server's on its way out of the app: fetched and checked by the core (`app.pictures.file`),
// then opened by another app, saved where the person says, or shared. What is lent is a copy (Save.kt).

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

private fun Context.begin(intent: Intent): Boolean = try {
    startActivity(intent.addFlags(Intent.FLAG_GRANT_READ_URI_PERMISSION or Intent.FLAG_ACTIVITY_NEW_TASK))
    true
} catch (_: ActivityNotFoundException) {
    false
}

/** Opens a file that was fetched in another app. One that is not in the list stays shut. Fails with a [Said]. */
suspend fun openFile(context: Context, file: File, name: String) {
    val type = opensAs(name) ?: throw Said("android.file.onlySaved")
    val address = try {
        withContext(Dispatchers.IO) { lend(context, file, name) }
    } catch (_: IOException) {
        // No room for the copy, or the system has cleared the cache meanwhile.
        throw Said("android.file.notSaved")
    }
    if (!context.begin(Intent(Intent.ACTION_VIEW).setDataAndType(address, type))) throw Said("android.file.noApp")
}

/** Hands a file that was fetched to an app the person picks. Fails with a [Said]. */
suspend fun shareWith(context: Context, file: File, name: String) {
    val choice = shareFile(context, file, name, opensAs(name) ?: "application/octet-stream") ?: throw Said("android.file.notSaved")
    if (!context.begin(choice)) throw Said("android.file.noApp")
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
        if (to != null && file != null) app.scope.launch { app.nav.remark = if (writeTo(app.context, file, to)) "android.file.saved" else "android.file.notSaved" }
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
