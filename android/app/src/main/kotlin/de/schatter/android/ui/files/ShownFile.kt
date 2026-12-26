package de.schatter.android.ui.files

import androidx.compose.runtime.mutableStateSetOf
import de.schatter.android.core.Message
import de.schatter.android.core.WireJson
import de.schatter.android.core.flag
import de.schatter.android.core.long
import de.schatter.android.core.text
import de.schatter.android.ui.Words
import kotlinx.serialization.json.JsonArray
import kotlinx.serialization.json.JsonObject
import java.text.NumberFormat
import kotlinx.serialization.json.JsonPrimitive
import kotlinx.serialization.json.longOrNull

/** A file of a message: what its author signed, and whether the server still has it (`filesOf` of the web client). */
data class ShownFile(
    val hash: String,
    val name: String,
    val size: Long,
    val type: String,
    /** The size of a picture as its author gave it; it may be wrong. */
    val width: Int?,
    val height: Int?,
    /** The hash of its thumbnail. */
    val thumb: String?,
    val spoiler: Boolean,
    /** The server's id for it; null once it no longer has the file. */
    val id: String?,
) {
    val isPicture get() = thumb != null && type.startsWith("image/")
}

/** Covered pictures someone has uncovered, by [spoilerKey], until the app is closed. */
val uncovered = mutableStateSetOf<String>()
fun spoilerKey(message: Message, file: ShownFile) = "${message.id}:${file.hash}"

private val HASH = Regex("[0-9a-f]{64}")
private val NOT_IN_A_NAME = Regex("""[/\\\p{Cc}\p{Cs}]""")

private fun validName(name: String) =
    name.toByteArray().size in 1..255 && name != "." && name != ".." && !NOT_IN_A_NAME.containsMatchIn(name)

/** The files a message lists, in a shape that is safe to show (`parseMetaFiles`): any member can sign anything, so what does not fit is left out. */
fun filesOf(message: Message): List<ShownFile> {
    val listed = try {
        (WireJson.parseToJsonElement(message.meta ?: return emptyList()) as? JsonObject)?.get("files") as? JsonArray
    } catch (_: Exception) {
        null
    }
    val out = LinkedHashMap<String, ShownFile>()
    for (f in listed.orEmpty()) {
        if (out.size >= 10) break
        if (f !is JsonObject) continue
        val hash = f.text("h")?.takeIf(HASH::matches) ?: continue
        val name = f.text("n")?.takeIf(::validName) ?: continue
        val size = f.long("s")?.takeIf { it in 1..(1L shl 53) } ?: continue
        val (w, h) = listOf("w", "ht").map { key -> f.long(key)?.takeIf { it in 1..65535 }?.toInt() }
        if (hash in out) continue
        out[hash] = ShownFile(
            hash, name, size, f.text("m")?.take(100) ?: "application/octet-stream",
            w.takeIf { h != null }, h.takeIf { w != null }, f.text("t")?.takeIf(HASH::matches), f.flag("sp"),
            message.files.firstOrNull { it.h == hash }?.id,
        )
    }
    return out.values.toList()
}

/** When the server deletes the files of a message by itself, or null if they are kept for good (`filesOf` in server.svelte.ts). */
fun filesEnd(message: Message): Long? {
    // Counted by the server from when the message reached it; one's own has not yet.
    if (message.seq <= 0) return null
    val ttl = try {
        ((WireJson.parseToJsonElement(message.meta ?: return null) as? JsonObject)?.get("ttl") as? JsonPrimitive)?.takeIf { !it.isString }?.longOrNull
    } catch (_: Exception) {
        null
    }
    if (ttl == null || ttl !in 60..30L * 86_400 || message.at > Long.MAX_VALUE - ttl * 1000) return null
    return message.at + ttl * 1000
}

/** A size as the web client writes it (`formatBytes`). */
fun formatBytes(n: Long): String {
    val format = NumberFormat.getInstance(Words.locale).apply { minimumFractionDigits = 1; maximumFractionDigits = 1 }
    return when {
        n < 1024 -> "$n B"
        n < 1024 * 1024 -> "${format.format(n / 1024.0)} KB"
        else -> "${format.format(n / 1024.0 / 1024.0)} MB"
    }
}
