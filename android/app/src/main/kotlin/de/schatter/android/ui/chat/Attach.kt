package de.schatter.android.ui.chat

import android.Manifest
import android.content.ActivityNotFoundException
import android.content.pm.PackageManager
import android.net.Uri
import androidx.activity.compose.rememberLauncherForActivityResult
import androidx.activity.result.PickVisualMediaRequest
import androidx.activity.result.contract.ActivityResultContracts
import androidx.compose.foundation.Image
import androidx.compose.foundation.background
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.BoxScope
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.PaddingValues
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxHeight
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.lazy.LazyRow
import androidx.compose.foundation.lazy.items
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableLongStateOf
import androidx.compose.runtime.mutableStateListOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.produceState
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.graphics.ImageBitmap
import androidx.compose.ui.graphics.asImageBitmap
import androidx.compose.ui.layout.ContentScale
import androidx.compose.ui.semantics.ProgressBarRangeInfo
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.progressBarRangeInfo
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.unit.IntSize
import androidx.compose.ui.unit.dp
import androidx.core.content.ContextCompat
import de.schatter.android.AppState
import de.schatter.android.core.MetaFile
import de.schatter.android.core.Server
import de.schatter.android.core.UploadNews
import de.schatter.android.core.WireJson
import de.schatter.android.core.filesPart
import de.schatter.android.core.text
import de.schatter.android.platform.NotTaken
import de.schatter.android.platform.Picked
import de.schatter.android.platform.PickedFolder
import de.schatter.android.ui.app
import de.schatter.android.ui.files.addressOf
import de.schatter.android.ui.files.formatBytes
import de.schatter.android.ui.parts.Button
import de.schatter.android.ui.parts.Icon
import de.schatter.android.ui.parts.IconButton
import de.schatter.android.ui.parts.Kind
import de.schatter.android.ui.parts.MenuItem
import de.schatter.android.ui.parts.Say
import de.schatter.android.ui.parts.Sheet
import de.schatter.android.ui.parts.Toggle
import de.schatter.android.ui.parts.decode
import de.schatter.android.ui.said
import de.schatter.android.ui.t
import de.schatter.android.ui.theme.*
import de.schatter.android.ui.tn
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.Job
import kotlinx.coroutines.flow.first
import kotlinx.coroutines.flow.onSubscription
import kotlinx.coroutines.launch
import kotlinx.coroutines.withContext
import kotlinx.coroutines.withTimeoutOrNull
import kotlinx.serialization.json.JsonObject
import kotlinx.serialization.json.buildJsonObject
import kotlinx.serialization.json.encodeToJsonElement
import kotlinx.serialization.json.jsonObject
import kotlinx.serialization.json.put
import java.io.File
import java.text.SimpleDateFormat
import java.util.Date
import java.util.Locale
import java.util.UUID

/** Whether files can be sent there, as Chat.svelte decides it (`canAttach`): never in a conversation. */
fun mayAttach(server: Server, channel: String): Boolean =
    server.channel(channel) != null && server.has("files") && (server.info?.limits?.upload ?: 0) > 0 &&
        server.can("send", channel) && server.can("attach", channel)

/** A file in a composer. It uploads as soon as it is added. */
class StagedFile internal constructor(val key: Int, name: String, internal val folder: String = "/") {
    var name: String by mutableStateOf(name)
        internal set
    /** Covered until one asks to see it; may still change while it uploads. */
    var spoiler: Boolean by mutableStateOf(false)
    /** The app's copy, once it is made. */
    var picked: Picked? by mutableStateOf(null)
        internal set
    var sent: Long by mutableLongStateOf(0)
        internal set
    /** 0 until the upload has begun. */
    var size: Long by mutableLongStateOf(0)
        internal set
    var done: MetaFile? by mutableStateOf(null)
        internal set
    var error: String? by mutableStateOf(null)
        internal set
    internal var upload: String? = null
    internal var job: Job? = null

    /** Neither there nor given up. One that failed does not hold a message back. */
    val waiting: Boolean get() = done == null && error == null

    internal fun signed(): MetaFile? = done?.copy(sp = spoiler)
}

/** The files that wait to be sent to one channel. Used from the main thread. */
class StagedFiles internal constructor(
    private val app: AppState,
    private val folder: PickedFolder,
    val server: String,
    val channel: String,
    /** What to do with those that got through once none is on its way; without it they wait to be sent together. */
    private val whole: ((folder: String, files: List<MetaFile>) -> Unit)? = null,
) : Waiting {
    private val list = mutableStateListOf<StagedFile>()
    val files: List<StagedFile> get() = list
    override val any: Boolean get() = list.any { it.error == null }
    override val underway: Boolean get() = list.any { it.waiting }
    /** The folder of the channel that what is added now goes to. */
    var folderTo: String = "/"
    private var keys = 0

    /** Takes what was chosen or shared; what cannot be sent is said and left out. */
    fun choose(uris: List<Uri>) {
        for (uri in uris) {
            if (!room()) return
            add("") { max, row ->
                row.name = folder.nameOf(uri)
                folder.take(uri, max)
            }
        }
    }

    /** The same for what may be read only until this returns, as what a keyboard hands over: it is opened at once. */
    override fun add(uris: List<Uri>) {
        for (uri in uris) {
            if (!room()) return
            val opened = folder.open(uri)
            add("") { max, _ -> folder.take(uri, max, opened) }
        }
    }

    fun addPhoto(file: File) {
        if (!room()) return
        val name = "IMG_" + SimpleDateFormat("yyyyMMdd_HHmmss", Locale.ROOT).format(Date()) + ".jpg"
        add(name) { max, _ -> folder.takeOwn(file, name, max) }
    }

    private fun room(): Boolean {
        val most = app.core.server(server)?.info?.limits?.filesPerMsg?.takeIf { it > 0 } ?: 10
        app.nav.remark = when {
            whole != null -> return true
            list.size >= most -> tn("chat.filesMost", most)
            list.isEmpty() && app.staged.inUse() >= Staged.CHANNELS -> t("chat.filesElsewhere", "count" to Staged.CHANNELS)
            else -> return true
        }
        return false
    }

    private fun add(name: String, copy: suspend (max: Long, row: StagedFile) -> Picked) {
        val row = StagedFile(keys++, name, folderTo)
        list += row
        row.job = app.scope.launch {
            val max = app.core.server(server)?.info?.limits?.upload ?: 0
            val picked = try {
                if (max <= 0) throw NotTaken("core.file.noUploads")
                copy(max, row)
            } catch (e: NotTaken) {
                app.nav.remark = t(e.key, *e.values)
                leave(row)
                settle()
                return@launch
            }
            // Taken away while it was copied.
            if (row !in list) return@launch picked.drop()
            row.name = picked.name
            row.picked = picked
            begin(row)
        }
    }

    /** Uploads it, or again after it failed. */
    fun begin(row: StagedFile) {
        val picked = row.picked ?: return
        row.error = null
        row.sent = 0
        row.size = 0
        row.upload = app.core.uploads.start(server, channel, picked.file.path, picked.thumb?.path, app.store.settings.value.stripLocation) { news ->
            app.scope.launch { told(row, picked, news) }
        }
    }

    private fun told(row: StagedFile, picked: Picked, news: UploadNews) {
        if (row !in list) return
        when (news) {
            is UploadNews.Progress -> { row.sent = news.sent; row.size = news.size; return }
            is UploadNews.Failed -> row.error = if (news.values.isEmpty()) said(news.why) else t(news.why, *news.values.toTypedArray())
            is UploadNews.Done -> {
                // One upload backs one attachment: the same bytes twice would fail the whole message.
                if (list.any { it !== row && it.done?.h == news.hash }) {
                    app.nav.remark = t("chat.file.duplicate")
                    leave(row)
                } else {
                    val drawn = picked.width.takeIf { news.thumb != null }
                    row.done = MetaFile(news.hash, picked.name, news.size, picked.mime, drawn, picked.height.takeIf { drawn != null }, news.thumb)
                }
            }
        }
        settle()
    }

    private fun settle() {
        if (whole == null || underway) return
        val folders = list.filter { it.done != null }.groupBy { it.folder }
        for ((to, rows) in folders) whole(to, takeOut(rows))
    }

    /** Takes a file away; its upload stops. */
    fun remove(row: StagedFile) {
        row.job?.cancel()
        row.upload?.let(app.core.uploads::cancel)
        leave(row)
        settle()
    }

    private fun leave(row: StagedFile) {
        list -= row
        row.picked?.drop()
    }

    /** Those the server has, as a message's meta names them. */
    override fun done(): List<JsonObject> = list.mapNotNull { row -> row.signed()?.let { WireJson.encodeToJsonElement(it).jsonObject } }

    /** Everything goes: sent, or given up. */
    override fun clear() {
        for (row in list.toList()) remove(row)
    }

    private fun takeOut(rows: List<StagedFile>): List<MetaFile> {
        rows.forEach(::leave)
        return rows.mapNotNull { it.signed() }
    }
}

/**
 * Files attached and not sent yet, by server and channel (client/src/lib/staged.ts). They wait in
 * their channel while the person looks elsewhere, as drafts do, and their uploads go on.
 */
class Staged(private val app: AppState) {
    private val folder = PickedFolder(app.context)
    /** One for each channel looked at; only those that hold files count. */
    private val all = HashMap<Pair<String, String>, StagedFiles>()
    private val loose = HashMap<Pair<String, String>, StagedFiles>()

    init {
        // Whatever waited when the app ended waits no more.
        folder.clear()
        File(app.context.cacheDir, "camera").deleteRecursively()
        app.scope.launch {
            app.core.servers.collect { servers ->
                val gone = all.keys.filter { (server, _) -> servers.none { it.address == server } }
                for (key in gone) all.remove(key)?.clear()
                for (key in loose.keys.filter { (server, _) -> servers.none { it.address == server } }) loose.remove(key)?.clear()
            }
        }
    }

    /** The files of a channel, always the same object. */
    fun of(server: String, channel: String): StagedFiles = all.getOrPut(server to channel) { StagedFiles(app, folder, server, channel) }

    /**
     * Files that go to a channel without a composer, as many as one likes (the file browser). Once
     * they are there a message carries them, also when nobody looks any more: that is what makes them
     * files of the channel.
     */
    fun loose(server: String, channel: String): StagedFiles = loose.getOrPut(server to channel) {
        StagedFiles(app, folder, server, channel) { to, files ->
            val most = app.core.server(server)?.info?.limits?.filesPerMsg?.takeIf { it > 0 } ?: 10
            for (batch in files.chunked(most)) app.scope.launch {
                val meta = buildJsonObject {
                    put("files", WireJson.parseToJsonElement(filesPart(batch)))
                    if (to != "/") put("dir", to)
                }
                refused(server) { app.core.chat.say(server, channel, "", meta.toString()) }?.let { app.nav.remark = it }
            }
        }
    }

    /** What the server says against a message, if it does within ten seconds. */
    private suspend fun refused(server: String, say: () -> String): String? {
        var id = ""
        return withTimeoutOrNull(10_000) {
            app.core.frames.onSubscription { id = say() }
                .first { it.server == server && it.t == "error" && it.frame.text("ref") == id }.frame.text("message") ?: "files.sendFailed"
        }
    }

    internal fun inUse(): Int = all.values.count { it.files.isNotEmpty() }

    companion object {
        /** Channels, on all servers together, that files may wait in at a time. */
        const val CHANNELS = 20
    }
}

/** The files over the composer: how far each is, whether it is covered, and a way to take it out again. */
@Composable
fun StagedRow(staged: StagedFiles) {
    if (staged.files.isEmpty()) return
    LazyRow(Modifier.fillMaxWidth(), contentPadding = PaddingValues(horizontal = S2, vertical = S1), horizontalArrangement = Arrangement.spacedBy(S2)) {
        items(staged.files, key = { it.key }) { file -> StagedCard(staged, file) }
    }
}

@Composable
private fun StagedCard(staged: StagedFiles, file: StagedFile) {
    Column(Modifier.width(248.dp).clip(RoundedCornerShape(Radius)).background(look.surface).padding(start = S2, top = S1)) {
        Row(verticalAlignment = Alignment.CenterVertically) {
            val small by produceState<ImageBitmap?>(null, file.picked) {
                value = file.picked?.thumb?.let { withContext(Dispatchers.IO) { decode(it, IntSize(160, 160)) } }?.bitmap?.asImageBitmap()
            }
            Box(Modifier.size(40.dp).clip(RoundedCornerShape(RadiusXs)).background(look.fill), Alignment.Center) {
                small?.let { Image(it, null, Modifier.fillMaxSize(), contentScale = ContentScale.Crop) } ?: Icon("file")
            }
            Column(Modifier.weight(1f).padding(start = S2)) {
                Say(file.name, style = SmallStrong, lines = 1)
                val error = file.error
                when {
                    error != null -> Say(error, style = Small, color = look.danger, lines = 2)
                    file.done == null -> Progress(if (file.size > 0) file.sent.toFloat() / file.size else 0f, file.name)
                    else -> Say(formatBytes(file.done?.s ?: 0), style = Small, color = look.text3, lines = 1)
                }
            }
            IconButton("x", t("chat.file.remove", "name" to file.name), { staged.remove(file) }, size = 16.dp)
        }
        if (file.error != null) Button(t("core.view.again"), { staged.begin(file) }, Modifier.fillMaxWidth().padding(end = S2, bottom = S2), Kind.QUIET)
        else Toggle(t("chat.spoiler"), file.spoiler, { file.spoiler = it }, Modifier.padding(end = S2))
    }
}

/** How much of something is there, from 0 to 1. [of] says of what to who cannot see it. */
@Composable
internal fun Progress(part: Float, of: String, modifier: Modifier = Modifier) {
    val at = part.coerceIn(0f, 1f)
    Box(
        modifier.padding(vertical = S2).fillMaxWidth().height(S1).clip(CircleShape).background(look.fillHover)
            .semantics { progressBarRangeInfo = ProgressBarRangeInfo(at, 0f..1f); contentDescription = of },
    ) { Box(Modifier.fillMaxHeight().fillMaxWidth(at).background(look.accent)) }
}

/** Where a file to send comes from: the phone's photos, its camera, or anything else on it. */
@Composable
fun BoxScope.AttachSheet(server: String, channel: String) {
    val staged = app.staged.of(server, channel)
    Sheet(app.nav::down, t("chat.attach")) {
        Column(Modifier.padding(bottom = S4)) { AttachFrom(staged, app.nav::down) }
    }
}

/** The lines of a sheet that add files to [staged]; [onDone] once something was chosen. */
@Composable
fun AttachFrom(staged: StagedFiles, onDone: () -> Unit) {
    val app = app
    val context = app.context
    fun chosen(uris: List<Uri>) {
        if (uris.isEmpty()) return
        staged.choose(uris)
        onDone()
    }
    val photos = rememberLauncherForActivityResult(ActivityResultContracts.PickMultipleVisualMedia(), ::chosen)
    val files = rememberLauncherForActivityResult(ActivityResultContracts.OpenMultipleDocuments(), ::chosen)
    var photo by remember { mutableStateOf<File?>(null) }
    val camera = rememberLauncherForActivityResult(ActivityResultContracts.TakePicture()) { taken ->
        val file = photo
        photo = null
        if (taken && file != null) {
            staged.addPhoto(file)
            onDone()
        }
    }

    fun begin(what: () -> Unit) = try {
        what()
    } catch (_: ActivityNotFoundException) {
        app.nav.remark = "android.file.noApp"
    }

    fun shoot() = begin {
        val file = File(context.cacheDir, "camera/${UUID.randomUUID()}.jpg").also { it.parentFile?.mkdirs(); photo = it }
        camera.launch(addressOf(context, file))
    }
    val mayShoot = rememberLauncherForActivityResult(ActivityResultContracts.RequestPermission()) { yes -> if (yes) shoot() }

    MenuItem(t("android.attach.photos"), { begin { photos.launch(PickVisualMediaRequest(ActivityResultContracts.PickVisualMedia.ImageAndVideo)) } }, "eye")
    MenuItem(t("android.attach.camera"), {
        // The camera's app needs no permission of this one's, unless this one asks for it elsewhere: then it has to be given.
        val asked = context.packageManager.getPackageInfo(context.packageName, PackageManager.GET_PERMISSIONS).requestedPermissions.orEmpty()
        val given = ContextCompat.checkSelfPermission(context, Manifest.permission.CAMERA) == PackageManager.PERMISSION_GRANTED
        if (Manifest.permission.CAMERA in asked && !given) mayShoot.launch(Manifest.permission.CAMERA) else shoot()
    }, "plus")
    MenuItem(t("android.attach.files"), { begin { files.launch(arrayOf("*/*")) } }, "file")
}
