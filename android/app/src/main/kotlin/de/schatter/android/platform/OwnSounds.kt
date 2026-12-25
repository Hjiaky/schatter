package de.schatter.android.platform

import android.content.ContentResolver
import android.net.Uri
import android.provider.OpenableColumns
import android.util.AtomicFile
import de.schatter.android.core.WireJson
import java.io.ByteArrayOutputStream
import java.io.File
import java.io.IOException
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.StateFlow
import kotlinx.coroutines.flow.asStateFlow
import kotlinx.coroutines.sync.Mutex
import kotlinx.coroutines.sync.withLock
import kotlinx.coroutines.withContext
import kotlinx.serialization.Serializable
import kotlinx.serialization.encodeToString

/** A button of the soundboard that is one's own. */
@Serializable
data class OwnSound(val id: String, val name: String, val color: String)

/**
 * One's own sounds, which stay on this phone (client/src/lib/sounds.svelte.ts): in [dir] a file
 * each under its id, and `list.json` with their names and colours, in the order they were added.
 */
class OwnSounds(private val dir: File) {
    private val index = AtomicFile(dir.resolve("list.json"))
    private val writing = Mutex()
    private val _list = MutableStateFlow(
        try {
            WireJson.decodeFromString<List<OwnSound>>(index.readFully().decodeToString())
        } catch (_: Exception) {
            emptyList()
        },
    )
    val list: StateFlow<List<OwnSound>> = _list.asStateFlow()

    fun path(sound: OwnSound): String = dir.resolve(sound.id).path

    /** Each of these says whether the phone kept it. */
    suspend fun add(sound: OwnSound, data: ByteArray): Boolean = change {
        dir.mkdirs()
        dir.resolve(sound.id).writeBytes(data)
        it + sound
    }

    suspend fun put(sound: OwnSound): Boolean = change { all -> all.map { if (it.id == sound.id) sound else it } }

    suspend fun remove(sound: OwnSound): Boolean = change { all -> all.filter { it.id != sound.id } }.also { gone ->
        if (gone) withContext(Dispatchers.IO) { dir.resolve(sound.id).delete() }
    }

    private suspend fun change(to: (List<OwnSound>) -> List<OwnSound>): Boolean = withContext(Dispatchers.IO) {
        writing.withLock {
            try {
                val next = to(_list.value)
                val out = index.startWrite()
                try {
                    out.write(WireJson.encodeToString(next).toByteArray())
                    index.finishWrite(out)
                } catch (e: IOException) {
                    index.failWrite(out)
                    throw e
                }
                _list.value = next
                true
            } catch (_: IOException) {
                false
            }
        }
    }

    companion object {
        /** The largest file taken: the web client's, and what the core reads. */
        const val MAX_BYTES = 5 * 1024 * 1024
    }
}

/** A file that was picked. [data] holds one byte more than was allowed where the file is larger. */
class SoundFile(val name: String, val type: String?, val data: ByteArray)

/** Reads a file another app handed over, no further than one byte past [max]; null if it cannot be read. */
suspend fun readSound(resolver: ContentResolver, uri: Uri, max: Int): SoundFile? = withContext(Dispatchers.IO) {
    try {
        val name = resolver.query(uri, arrayOf(OpenableColumns.DISPLAY_NAME), null, null, null)
            ?.use { if (it.moveToFirst()) it.getString(0) else null } ?: ""
        val out = ByteArrayOutputStream()
        resolver.openInputStream(uri)?.use { from ->
            val piece = ByteArray(64 * 1024)
            while (out.size() <= max) {
                val n = from.read(piece, 0, minOf(piece.size, max + 1 - out.size()))
                if (n < 0) break
                out.write(piece, 0, n)
            }
        } ?: return@withContext null
        SoundFile(name, resolver.getType(uri), out.toByteArray())
    } catch (_: Exception) {
        // Whatever the other app throws: it could not be read.
        null
    }
}
