package de.schatter.android.ui.files

import android.content.ClipData
import android.content.ContentValues
import android.content.Context
import android.content.Intent
import android.net.Uri
import android.os.Build
import android.os.Environment
import android.provider.MediaStore
import androidx.annotation.RequiresApi
import androidx.core.content.FileProvider
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.withContext
import java.io.File
import java.io.IOException
import java.util.UUID

private val UNSAFE = Regex("""[/\\\p{Cc}\p{Cs}\u202A-\u202E\u2066-\u2069\u2028\u2029]""")

/** A name a file can have here (`safeFileName` of the web client): no path, nothing that turns the text around, at most 255 bytes. */
fun safeFileName(raw: String): String {
    val name = StringBuilder()
    var bytes = 0
    // A pair of surrogates is one sign; one alone is none.
    for (point in raw.trim().codePoints().toArray()) {
        val sign = String(Character.toChars(point)).let { if (UNSAFE.matches(it)) "_" else it }
        bytes += sign.toByteArray().size
        if (bytes > 255) break
        name.append(sign)
    }
    return name.trim().toString().takeUnless { it.isEmpty() || it == "." || it == ".." } ?: "file"
}

/** Puts a copy of a picture into the phone's gallery. Needs no permission; an older Android asks where instead ([writeTo]). */
@RequiresApi(Build.VERSION_CODES.Q)
suspend fun savePicture(context: Context, file: File, name: String, type: String): Boolean = withContext(Dispatchers.IO) {
    val resolver = context.contentResolver
    val values = ContentValues().apply {
        put(MediaStore.MediaColumns.DISPLAY_NAME, safeFileName(name))
        put(MediaStore.MediaColumns.MIME_TYPE, type)
        put(MediaStore.MediaColumns.RELATIVE_PATH, Environment.DIRECTORY_PICTURES + "/Schatter")
        put(MediaStore.MediaColumns.IS_PENDING, 1)
    }
    var made: Uri? = null
    try {
        val uri = resolver.insert(MediaStore.Images.Media.getContentUri(MediaStore.VOLUME_EXTERNAL_PRIMARY), values) ?: return@withContext false
        made = uri
        copy(context, file, uri)
        resolver.update(uri, ContentValues().apply { put(MediaStore.MediaColumns.IS_PENDING, 0) }, null, null)
        true
    } catch (_: Exception) {
        // The gallery is another app's: what it throws is not ours to know. Nothing half stays.
        runCatching { made?.let { resolver.delete(it, null, null) } }
        false
    }
}

/** Writes a file to where the person said. */
suspend fun writeTo(context: Context, file: File, uri: Uri): Boolean = withContext(Dispatchers.IO) {
    runCatching { copy(context, file, uri) }.isSuccess
}

private fun copy(context: Context, file: File, to: Uri) {
    val out = context.contentResolver.openOutputStream(to) ?: throw IOException("nowhere to write")
    out.use { file.inputStream().use { input -> input.copyTo(it) } }
}

/** Copies made to be shared are let go of after this long: the other app has read them by then. */
private const val SHARED_FOR = 60 * 60 * 1000L

/** The address another app is given a [file] of this one's by; only of those in the folders of res/xml/shared_files.xml. */
internal fun addressOf(context: Context, file: File): Uri = FileProvider.getUriForFile(context, "${context.packageName}.files", file)

/** The address of a copy of [file] that has the name its sender gave it: all that an app it is handed to can read. */
internal fun lend(context: Context, file: File, name: String): Uri {
    val folder = context.cacheDir.resolve("shared")
    folder.listFiles()?.filter { it.lastModified() < System.currentTimeMillis() - SHARED_FOR }?.forEach(File::deleteRecursively)
    val copy = folder.resolve(UUID.randomUUID().toString()).apply { mkdirs() }.resolve(safeFileName(name))
    file.copyTo(copy)
    return addressOf(context, copy)
}

/** What opens the phone's own choice of apps to share a file with; null if the copy it needs cannot be made. */
suspend fun shareFile(context: Context, file: File, name: String, type: String): Intent? = withContext(Dispatchers.IO) {
    try {
        val uri = lend(context, file, name)
        val send = Intent(Intent.ACTION_SEND).setType(type).putExtra(Intent.EXTRA_STREAM, uri).addFlags(Intent.FLAG_GRANT_READ_URI_PERMISSION)
        send.clipData = ClipData.newRawUri(null, uri)
        Intent.createChooser(send, null)
    } catch (_: Exception) {
        null
    }
}
