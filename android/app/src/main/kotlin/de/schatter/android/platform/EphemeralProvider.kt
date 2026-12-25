package de.schatter.android.platform

import android.content.ContentProvider
import android.content.ContentValues
import android.content.Context
import android.database.Cursor
import android.database.MatrixCursor
import android.net.Uri
import android.os.Handler
import android.os.HandlerThread
import android.os.ParcelFileDescriptor
import android.os.ProxyFileDescriptorCallback
import android.os.storage.StorageManager
import android.provider.OpenableColumns
import android.system.ErrnoException
import android.system.OsConstants
import java.io.FileNotFoundException
import java.util.UUID

/** A file lent to another app: read piece by piece out of memory, for as long as [read] gives anything. */
class Lent(val name: String, val kind: String, val size: Long, val read: (at: Long, length: Int) -> ByteArray?) : ProxyFileDescriptorCallback() {
    /** Whether there is still something to lend. */
    val here: Boolean get() = read(0, 1) != null

    override fun onGetSize() = size

    override fun onRead(offset: Long, length: Int, data: ByteArray): Int {
        val part = read(offset, length.coerceAtMost(data.size)) ?: throw ErrnoException("read", OsConstants.EIO)
        part.copyInto(data)
        return part.size
    }

    override fun onRelease() = Unit
}

/**
 * Hands a file of an ephemeral message to the app it is opened with. Nothing is written for that:
 * the other app reads out of this one's memory, and reads nothing any more once the message is
 * gone. What it copied until then is its own, which is said before it is opened.
 */
class EphemeralProvider : ContentProvider() {
    override fun onCreate() = true

    override fun getType(uri: Uri): String? = of(uri)?.kind

    override fun query(uri: Uri, projection: Array<out String>?, selection: String?, args: Array<out String>?, order: String?): Cursor? {
        val lent = of(uri) ?: return null
        val known = mapOf<String, Any>(OpenableColumns.DISPLAY_NAME to lent.name, OpenableColumns.SIZE to lent.size)
        val columns = projection?.filter { it in known } ?: known.keys.toList()
        return MatrixCursor(columns.toTypedArray(), 1).apply { addRow(columns.map { known[it] }) }
    }

    override fun openFile(uri: Uri, mode: String): ParcelFileDescriptor {
        val lent = of(uri)
        if (lent == null || mode != "r") throw FileNotFoundException()
        val storage = context!!.getSystemService(StorageManager::class.java)
        return storage.openProxyFileDescriptor(ParcelFileDescriptor.MODE_READ_ONLY, lent, handler)
    }

    override fun insert(uri: Uri, values: ContentValues?): Uri? = null
    override fun update(uri: Uri, values: ContentValues?, selection: String?, args: Array<out String>?) = 0
    override fun delete(uri: Uri, selection: String?, args: Array<out String>?) = 0

    companion object {
        /** Files lent at once; the one lent first is taken back past that. */
        private const val MOST = 16
        private val all = LinkedHashMap<String, Lent>()
        private val handler by lazy { Handler(HandlerThread("schatter-lent").apply { start() }.looper) }

        /** An address for [lent] nobody can guess; whom to give it to is up to the caller. */
        fun lend(context: Context, lent: Lent): Uri = synchronized(all) {
            all.values.removeAll { !it.here }
            while (all.size >= MOST) all.remove(all.keys.first())
            val key = UUID.randomUUID().toString()
            all[key] = lent
            Uri.Builder().scheme("content").authority("${context.packageName}.ephemeral").appendPath(key).build()
        }

        private fun of(uri: Uri): Lent? = synchronized(all) { all[uri.lastPathSegment] }?.takeIf { it.here }
    }
}
