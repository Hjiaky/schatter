package de.schatter.android.ui.files

import android.text.format.DateUtils
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateMapOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.setValue
import de.schatter.android.core.Channel
import de.schatter.android.core.ChannelKind
import de.schatter.android.core.Core
import de.schatter.android.core.Role
import de.schatter.android.core.Server
import de.schatter.android.core.WireJson
import de.schatter.android.core.flag
import de.schatter.android.core.safeFileName
import de.schatter.android.core.text
import de.schatter.android.core.validFolder
import de.schatter.android.ui.Words
import de.schatter.android.ui.t
import kotlinx.coroutines.channels.Channel as Queue
import kotlinx.coroutines.coroutineScope
import kotlinx.coroutines.delay
import kotlinx.coroutines.flow.onSubscription
import kotlinx.coroutines.launch
import kotlinx.serialization.Serializable
import kotlinx.serialization.json.JsonArray
import kotlinx.serialization.json.decodeFromJsonElement
import kotlinx.serialization.json.put
import java.text.SimpleDateFormat
import java.util.Date

// What the file browser knows and decides, without a screen (client/src/components/FileBrowser.svelte).

/** A file as the server lists it (core/src/wire.rs, `FileEntry`); none of it is signed. */
@Serializable
data class FileEntry(
    val id: String,
    /** Only in the list of all channels. */
    val channel: String? = null,
    val folder: String = "/",
    val name: String,
    val hash: String,
    val size: Long = 0,
    val uploader: String = "",
    val ts: Long = 0,
    val msg: String = "",
) {
    /** Its name as it can be shown. */
    val shown: String get() = safeFileName(name)
    /** The folder it is shown in: a place that is none is the top. */
    val at: String get() = if (validFolder(folder)) folder else "/"
    /** Where it is, in the server's own words, as an action on it has to say. */
    val place: String get() = (if (folder == "/") "" else folder) + "/" + name
}

/** Whether a channel holds messages: a voice channel does where the server lets one write there. */
internal fun Server.hasChat(c: Channel): Boolean = c.kind != ChannelKind.VOICE || has("voice_text")

/** Channels whose files one may manage: those written in, but no conversation. */
fun managedChannels(server: Server): List<Channel> =
    if (!server.has("files")) emptyList()
    else server.channels.filter { it.kind != ChannelKind.DM && server.hasChat(it) && server.can("manage_messages", it.id) }.sortedBy { it.position }

/** Whether one may list the files of all channels at once. */
fun allFiles(server: Server): Boolean = server.has("files") && server.has("files_all") && server.atLeast(Role.ADMIN)

/** Whether one may rename, move or delete a file of this [uploader]: the rule for deleting messages. */
fun canActOnFile(server: Server, uploader: String): Boolean {
    val me = server.me ?: return false
    if (uploader == me.id) return true
    // Who is gone counts as lowest.
    val theirs = server.members[uploader]?.role ?: Role.MEMBER
    return theirs < me.role || (me.role < Role.MOD && theirs == me.role)
}

fun iconOf(c: Channel): String = if (c.kind == ChannelKind.VOICE) "speaker" else if (c.restricted) "lock" else "hash"

fun parentOf(folder: String): String = folder.substringBeforeLast('/').ifEmpty { "/" }
fun inside(folder: String, name: String): String = (if (folder == "/") "" else folder) + "/" + name
fun leafOf(folder: String): String = safeFileName(folder.substringAfterLast('/'))
fun depthOf(folder: String): Int = if (folder == "/") 0 else folder.count { it == '/' }

/** Every folder of a channel, each straight after its parent: a folder implies the ones above it. */
fun folderTree(folders: Collection<String>): List<String> {
    val all = hashSetOf("/")
    for (f in folders) {
        var at = f
        while (at != "/" && all.add(at)) at = parentOf(at)
    }
    // Name by name: as whole texts `/a-b` would stand between `/a` and `/a/b`.
    return all.sortedWith { a, b ->
        val x = a.split('/').filter { it.isNotEmpty() }
        val y = b.split('/').filter { it.isNotEmpty() }
        x.zip(y).firstNotNullOfOrNull { (p, q) -> p.compareTo(q).takeIf { it != 0 } } ?: (x.size - y.size)
    }
}

enum class SortBy(val word: String) { NAME("common.name"), CHANNEL("files.channel"), SIZE("files.size"), DATE("files.date"), FROM("files.from") }

fun sorted(files: List<FileEntry>, server: Server, by: SortBy, up: Boolean): List<FileEntry> {
    val order: Comparator<FileEntry> = when (by) {
        SortBy.NAME -> compareBy { it.name.lowercase() }
        SortBy.CHANNEL -> compareBy { server.channel(it.channel ?: "")?.name?.lowercase() ?: "" }
        SortBy.SIZE -> compareBy { it.size }
        SortBy.DATE -> compareBy { it.ts }
        SortBy.FROM -> compareBy { server.nameOf(it.uploader).lowercase() }
    }
    return files.sortedWith(if (up) order else order.reversed())
}

/** The day of something as the web client says it: today, yesterday, or the date. */
fun dayText(ms: Long): String = when {
    DateUtils.isToday(ms) -> t("core.day.today")
    DateUtils.isToday(ms + DateUtils.DAY_IN_MILLIS) -> t("core.day.yesterday")
    else -> SimpleDateFormat(android.text.format.DateFormat.getBestDateTimePattern(Words.locale, "dMMMy"), Words.locale).format(Date(ms))
}

/** The files of a server as the browser holds them, by channel; `""`: of all. */
class Listing(private val core: Core, private val server: String) {
    private val lists = mutableStateMapOf<String, List<FileEntry>>()
    /** The list of all was cut at its newest. */
    var more: Boolean by mutableStateOf(false)
        private set
    private val wanted = Queue<Unit>(Queue.CONFLATED)

    /** Null until the server has answered. */
    fun of(view: String): List<FileEntry>? = lists[view]

    fun again() {
        wanted.trySend(Unit)
    }

    /** Keeps the list of [view] up for as long as this runs; asked for once a second at most, whatever changes. */
    suspend fun keep(view: String): Unit = coroutineScope {
        launch {
            core.frames.onSubscription { again() }.collect { f ->
                if (f.server != server) return@collect
                when (f.t) {
                    "files" -> if (f.frame.text("channel") == view) {
                        lists[view] = (f.frame["entries"] as? JsonArray).orEmpty()
                            .mapNotNull { try { WireJson.decodeFromJsonElement<FileEntry>(it) } catch (_: Exception) { null } }.distinctBy { it.id }
                        more = view.isEmpty() && f.frame.flag("more")
                    }
                    "file_changed", "deleted" -> if (view.isEmpty() || f.frame.text("channel") == view) again()
                    "channel_deleted", "purged" -> again()
                }
            }
        }
        launch {
            core.came.collect { if (it.server == server && it.message.files.isNotEmpty() && (view.isEmpty() || it.message.channel == view)) again() }
        }
        for (ask in wanted) {
            core.ask(server, "files_list") { put("channel", view) }
            delay(1000)
        }
    }

    /** Renames a file, moves it, or both; null, or what the server said. */
    suspend fun move(file: FileEntry, folder: String, name: String): String? =
        core.act(server, "file_move") { put("file", file.id); put("from", file.place); put("folder", folder); put("name", name) }.also { again() }

    suspend fun delete(file: FileEntry): String? =
        core.act(server, "file_delete") { put("file", file.id); put("name", file.place) }.also { again() }
}
