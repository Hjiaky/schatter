package de.schatter.android.core

import kotlinx.serialization.Serializable
import kotlinx.serialization.encodeToString

// Files as they are sent and filed, by the rules of client/src/lib/files.ts. Those of a message
// that came are read by `filesOf` (ui/files/ShownFile.kt).

/** A file as the author of a message signs it. */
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
)

/** The part `files` of a message's meta. */
fun filesPart(files: List<MetaFile>): String = WireJson.encodeToString(files)

private val NO_NAME = Regex("[/\\\\\\p{Cc}\\p{Cs}]")

private fun plain(s: String, max: Int): Boolean = s.isNotEmpty() && s.toByteArray().size <= max && s != "." && s != ".." && !NO_NAME.containsMatchIn(s)

/** The server's rule for a file's name: 1 to 255 bytes, no slashes or control characters. */
fun validFileName(s: String): Boolean = plain(s, 255)

/** `/`, or one to eight names of at most 64 bytes after a leading `/`. */
fun validFolder(s: String): Boolean =
    s == "/" || (s.startsWith("/") && s.drop(1).split("/").let { names -> names.size <= 8 && names.all { plain(it, 64) } })
