package de.schatter.android.core

import kotlinx.serialization.Serializable
import kotlinx.serialization.encodeToString
import kotlinx.serialization.json.JsonArray
import kotlinx.serialization.json.JsonObject
import kotlinx.serialization.json.JsonPrimitive
import kotlinx.serialization.json.booleanOrNull

// Files as a message names them, read as the web client does (client/src/lib/files.ts).

/** A file as the author of a message signed it. */
@Serializable
data class MetaFile(
    /** SHA-256 of what is in it. */
    val h: String,
    val n: String,
    val s: Long,
    val m: String,
    /** The size of a picture, as it is shown. */
    val w: Int? = null,
    val ht: Int? = null,
    /** The hash of its small picture. */
    val t: String? = null,
    /** Covered until one asks to see it. */
    val sp: Boolean = false,
) {
    val isPicture: Boolean get() = t != null && m.startsWith("image/")
    val isFilm: Boolean get() = MEDIA.matches(m) && m.startsWith("video/", ignoreCase = true)
    val isSound: Boolean get() = MEDIA.matches(m) && m.startsWith("audio/", ignoreCase = true)
}

/** What its sender may call sound or film; whatever else it says, it is only a file. */
private val MEDIA = Regex("(?:audio|video)/[a-z0-9.+-]{1,60}", RegexOption.IGNORE_CASE)

/** A file of a message as it is shown: what was signed, joined with what the server holds. */
data class ShownFile(
    val file: MetaFile,
    /** The server's id for it; null while the message is on its way, and when the file is gone. */
    val id: String?,
    /** The name its author signed, fit to be shown. */
    val name: String,
    /** The name the server has it under, where that is another: it was renamed, or so the server says. */
    val filed: String?,
    /** The server no longer has it. */
    val gone: Boolean,
)

private val HASH = Regex("[0-9a-f]{64}")
private val NO_NAME = Regex("[/\\\\\\p{Cc}\\p{Cs}]")
/** Slashes, control characters, and what turns the text around or breaks its line. */
private val UNSAFE = Regex("[/\\\\\\p{Cc}\\p{Cs}\\u202A-\\u202E\\u2066-\\u2069\\u2028\\u2029]")

private fun plain(s: String, max: Int): Boolean = s.isNotEmpty() && s.toByteArray().size <= max && s != "." && s != ".." && !NO_NAME.containsMatchIn(s)

/** The server's rule for a file's name: 1 to 255 bytes, no slashes or control characters. */
fun validFileName(s: String): Boolean = plain(s, 255)

/** `/`, or one to eight names of at most 64 bytes after a leading `/`. */
fun validFolder(s: String): Boolean =
    s == "/" || (s.startsWith("/") && s.drop(1).split("/").let { names -> names.size <= 8 && names.all { plain(it, 64) } })

/** A name the server accepts and that reads as what it is, at most 255 bytes, cut between characters. */
fun safeFileName(raw: String): String {
    var name = raw.take(2000).trim().replace(UNSAFE, "_")
    while (name.toByteArray().size > 255) name = name.dropLast(if (name.last().isLowSurrogate()) 2 else 1)
    name = name.trim()
    return if (name.isEmpty() || name == "." || name == "..") "file" else name
}

/** The files a message's signed [meta] lists. Anyone can sign anything: what does not fit is left out. */
fun metaFiles(meta: String?): List<MetaFile> {
    if (meta == null) return emptyList()
    val listed = try {
        (WireJson.parseToJsonElement(meta) as? JsonObject)?.get("files") as? JsonArray
    } catch (_: Exception) {
        null
    } ?: return emptyList()
    val out = ArrayList<MetaFile>()
    for (f in listed) {
        if (out.size >= 10) break
        if (f !is JsonObject) continue
        fun string(key: String) = (f[key] as? JsonPrimitive)?.takeIf { it.isString }?.content
        fun number(key: String) = (f[key] as? JsonPrimitive)?.takeIf { !it.isString }?.content?.toLongOrNull()
        fun side(key: String) = number(key)?.takeIf { it in 1..65535 }?.toInt()
        val h = string("h")?.takeIf(HASH::matches) ?: continue
        val n = string("n")?.takeIf(::validFileName) ?: continue
        val s = number("s")?.takeIf { it in 1..9_007_199_254_740_991 } ?: continue
        if (out.any { it.h == h }) continue
        val w = side("w")
        val ht = side("ht")
        out += MetaFile(
            h, n, s, string("m")?.take(100) ?: "application/octet-stream",
            w.takeIf { ht != null }, ht.takeIf { w != null }, string("t")?.takeIf(HASH::matches),
            (f["sp"] as? JsonPrimitive)?.takeIf { !it.isString }?.booleanOrNull == true,
        )
    }
    return out
}

/** The files of a message to show. [pending]: the server has not answered for it yet, so none of them is gone. */
fun filesOf(message: Message, pending: Boolean = false): List<ShownFile> = metaFiles(message.meta).map { f ->
    val ref = message.files.firstOrNull { it.h == f.h }
    val name = safeFileName(f.n)
    val filed = ref?.n?.takeIf { it != f.n && validFileName(it) && safeFileName(it) == it }
    ShownFile(f, ref?.id, name, filed, gone = ref == null && !pending)
}

/** The part `files` of a message's meta. */
fun filesPart(files: List<MetaFile>): String = WireJson.encodeToString(files)
