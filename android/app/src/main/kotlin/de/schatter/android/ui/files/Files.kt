package de.schatter.android.ui.files

import androidx.activity.compose.BackHandler
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.BoxScope
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.safeDrawingPadding
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.items
import androidx.compose.foundation.text.KeyboardActions
import androidx.compose.foundation.text.KeyboardOptions
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateMapOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.text.input.ImeAction
import androidx.compose.ui.unit.Dp
import androidx.compose.ui.unit.dp
import androidx.lifecycle.compose.collectAsStateWithLifecycle
import de.schatter.android.core.FileRef
import de.schatter.android.core.Said
import de.schatter.android.core.Server
import de.schatter.android.core.validFileName
import de.schatter.android.core.validFolder
import de.schatter.android.ui.app
import de.schatter.android.ui.chat.AttachFrom
import de.schatter.android.ui.chat.Progress
import de.schatter.android.ui.chat.mayAttach
import de.schatter.android.ui.parts.Bar
import de.schatter.android.ui.parts.Button
import de.schatter.android.ui.parts.Field
import de.schatter.android.ui.parts.Icon
import de.schatter.android.ui.parts.IconButton
import de.schatter.android.ui.parts.Kind
import de.schatter.android.ui.parts.MenuItem
import de.schatter.android.ui.parts.Say
import de.schatter.android.ui.parts.Sheet
import de.schatter.android.ui.parts.SheetBody
import de.schatter.android.ui.parts.press
import de.schatter.android.ui.t
import de.schatter.android.ui.theme.*
import kotlinx.coroutines.launch
import java.text.NumberFormat

/** What is asked from below. */
private sealed interface Ask {
    data object Where : Ask
    data object Sort : Ask
    data object Upload : Ask
    data class Menu(val f: FileEntry) : Ask
    data class Rename(val f: FileEntry) : Ask
    data class Move(val f: FileEntry) : Ask
    data class Delete(val f: FileEntry) : Ask
    /** With [f], it goes into the new one. */
    data class NewFolder(val f: FileEntry?) : Ask
}

/** Room as the web client writes it: whole gigabytes are a thousand megabytes here. */
private fun room(n: Long): String =
    if (n >= 1_000_000_000) "${NumberFormat.getInstance(de.schatter.android.ui.Words.locale).apply { maximumFractionDigits = 1 }.format(n / 1e9)} GB" else sizeText(n)

/** The files of a channel in their folders, or for admins those of all channels (client/src/components/FileBrowser.svelte). */
@Composable
fun FilesPage(server: String, channel: String?) {
    val app = app
    val servers by app.core.servers.collectAsStateWithLifecycle()
    val s = servers.firstOrNull { it.address == server }
    Box(Modifier.fillMaxSize()) {
        if (s != null) Browser(s, channel)
        else Column(Modifier.safeDrawingPadding()) { Bar { IconButton("left", t("android.back"), app.nav::back) } }
    }
}

@Composable
private fun BoxScope.Browser(server: Server, asked: String?) {
    val app = app
    val scope = rememberCoroutineScope()
    val save = rememberSave()
    val listing = remember(server.address) { Listing(app.core, server.address) }
    val managed = managedChannels(server)
    var chosen by remember { mutableStateOf<String?>(null) }
    val all = allFiles(server) && (chosen ?: asked).isNullOrEmpty()
    // The channel asked for, else the first one may manage. One that is gone is no longer looked at.
    val channel = if (all) null else listOf(chosen, asked).firstOrNull { id -> managed.any { it.id == id } } ?: managed.firstOrNull()?.id
    val view = if (all) "" else channel
    var folder by remember(view) { mutableStateOf("/") }
    /** Folders made here that hold no file yet; they live only as long as this page. */
    val made = remember { mutableStateMapOf<String, List<String>>() }
    // One channel by name, all of them by date with the newest first, until the person says otherwise.
    var sort by remember(view) { mutableStateOf((if (all) SortBy.DATE else SortBy.NAME) to !all) }
    var filter by remember(view) { mutableStateOf("") }
    var ask by remember { mutableStateOf<Ask?>(null) }
    val sending = remember(channel) { channel?.let { app.staged.loose(server.address, it) } }

    LaunchedEffect(listing, view, server.ready) { if (view != null && server.ready) listing.keep(view) }

    val listed = view?.let(listing::of)
    val entries = listed.orEmpty()
    val shown = if (all) entries.filter { it.shown.contains(filter.trim(), ignoreCase = true) } else entries.filter { it.at == folder }
    fun foldersOf(id: String?): List<String> =
        folderTree(entries.filter { !all || it.channel == id }.map { it.at } + made[id].orEmpty())
    val folders = if (all) emptyList() else foldersOf(channel).filter { it != "/" && parentOf(it) == folder }

    /** Opens a folder; a new one that is still empty is let go of, as the hint says. */
    fun go(to: String) {
        if (channel != null && entries.none { it.at == folder || it.at.startsWith("$folder/") } && !to.startsWith("$folder/")) {
            made[channel] = made[channel].orEmpty() - folder
        }
        folder = to
    }

    fun act(what: suspend () -> String?) {
        app.scope.launch { what()?.let { app.nav.remark = it } }
    }

    fun get(f: FileEntry, what: suspend (java.io.File) -> Unit) {
        scope.launch {
            app.nav.remark = "chat.file.checking"
            app.nav.remark = try {
                what(app.core.fetch(server.address, FileRef(f.id, f.hash, f.name)))
                null
            } catch (e: Said) {
                e.key
            }
        }
    }

    val download = { f: FileEntry -> get(f) { save(it, f.shown) } }
    val open = { f: FileEntry -> if (opensAs(f.shown) != null) get(f) { openFile(app.context, it, f.shown) } else download(f) }

    BackHandler(folder != "/") { go(parentOf(folder)) }
    Column(Modifier.fillMaxSize().safeDrawingPadding()) {
        Bar {
            IconButton("left", t("android.back"), { if (folder != "/") go(parentOf(folder)) else app.nav.back() })
            val used = server.storage
            Say(
                if (used != null) t("files.titleUsage", "used" to room(used.used), "quota" to room(used.quota)) else t("files.title"),
                Modifier.weight(1f), BodyStrong, lines = 1,
            )
            IconButton("sliders", t("android.files.sort"), { ask = Ask.Sort })
        }
        val here = managed.firstOrNull { it.id == channel }
        Row(
            Modifier.padding(horizontal = S2).fillMaxWidth().press({ ask = Ask.Where }).heightIn(min = HRow).padding(horizontal = S2),
            Arrangement.spacedBy(S3), Alignment.CenterVertically,
        ) {
            Icon(here?.let(::iconOf) ?: "file")
            Say(
                if (all) t("files.allChannels") else (here?.name ?: "") + if (folder == "/") "" else "  ${folder.split('/').drop(1).joinToString(" / ") { leafOf(it) }}",
                Modifier.weight(1f), lines = 1,
            )
            Icon("chevron", color = look.text3)
        }
        if (all) Field(filter, { filter = it.take(255) }, Modifier.padding(horizontal = S4, vertical = S1), placeholder = t("files.filter"))
        else if (channel != null) Row(Modifier.padding(horizontal = S4, vertical = S1), Arrangement.spacedBy(S2)) {
            if (mayAttach(server, channel)) Button(t("files.upload"), { ask = Ask.Upload }, Modifier.weight(1f), icon = "upload")
            Button(t("files.newFolder"), { ask = Ask.NewFolder(null) }, Modifier.weight(1f), icon = "plus")
        }
        LazyColumn(Modifier.weight(1f).fillMaxWidth()) {
            if (all && listing.more) item { Hint(t("files.onlyNewest", "count" to entries.size)) }
            items(folders, { "folder $it" }) { f ->
                Line("right", leafOf(f), null, { go(f) })
            }
            items(sending?.files.orEmpty(), { "up ${it.key}" }) { up ->
                Row(Modifier.fillMaxWidth().padding(start = S5, end = S2), verticalAlignment = Alignment.CenterVertically) {
                    Column(Modifier.weight(1f)) {
                        Say(up.name, lines = 1)
                        val error = up.error
                        if (error != null) Say(error, style = Small, color = look.danger)
                        else Progress(if (up.size > 0) up.sent.toFloat() / up.size else 0f, up.name)
                    }
                    if (up.error != null) Button(t("core.view.again"), { sending?.begin(up) }, kind = Kind.QUIET)
                    IconButton("x", t("chat.file.remove", "name" to up.name), { sending?.remove(up) })
                }
            }
            items(sorted(shown, server, sort.first, sort.second), { it.id }) { f ->
                val place = if (all) server.channel(f.channel ?: "")?.let { "#${it.name}" } else null
                Line(
                    "file", f.shown, listOfNotNull(place, sizeText(f.size), dayText(f.ts), server.nameOf(f.uploader)).joinToString(" · "),
                    { open(f) }, onLong = { ask = Ask.Menu(f) },
                ) { IconButton("more", t("files.actionsFor", "name" to f.shown), { ask = Ask.Menu(f) }) }
            }
            if (shown.isEmpty() && folders.isEmpty() && sending?.files.isNullOrEmpty()) item {
                Hint(t(if (listed == null && channel != null || listed == null && all) "chat.loading" else if (folder != "/") "files.emptyFolder" else "files.noneHere"))
            }
        }
    }

    val done = { ask = null }
    when (val a = ask) {
        null -> {}
        Ask.Where -> Sheet(done, t("files.treeLabel")) {
            LazyColumn(Modifier.weight(1f, fill = false).padding(bottom = S4)) {
                if (allFiles(server)) item { Node("file", t("files.allChannels"), all) { chosen = ""; done() } }
                for (c in managed) {
                    item(c.id) { Node(iconOf(c), c.name, c.id == channel && folder == "/") { if (c.id == channel) go("/") else chosen = c.id; done() } }
                    if (c.id == channel) items(foldersOf(c.id).drop(1), { "in $it" }) { f ->
                        Node(null, leafOf(f), f == folder, 24.dp * depthOf(f)) { go(f); done() }
                    }
                }
            }
        }
        Ask.Sort -> Sheet(done, t("android.files.sort")) {
            Column(Modifier.padding(bottom = S4)) {
                for (by in SortBy.entries) if (by != SortBy.CHANNEL || all) {
                    val on = sort.first == by
                    MenuItem(t(by.word), { sort = by to if (on) !sort.second else true }, trailing = { if (on) Say(if (sort.second) "▲" else "▼", color = look.accent) })
                }
            }
        }
        Ask.Upload -> Sheet(done, t("files.upload")) { Column(Modifier.padding(bottom = S4)) { if (sending != null) AttachFrom(sending.also { it.folderTo = folder }, done) } }
        is Ask.Menu -> Sheet(done, a.f.shown) {
            val mine = canActOnFile(server, a.f.uploader)
            Column(Modifier.padding(bottom = S4)) {
                if (opensAs(a.f.shown) != null) MenuItem(t("android.file.open"), { done(); open(a.f) }, "external")
                MenuItem(t("files.download"), { done(); download(a.f) }, "download")
                MenuItem(t("android.file.share"), { done(); get(a.f) { shareFile(app.context, it, a.f.shown) } }, "send")
                if (mine) MenuItem(t("common.rename"), { ask = Ask.Rename(a.f) }, "pencil")
                if (mine) MenuItem(t("files.moveTo"), { ask = Ask.Move(a.f) }, "right")
                MenuItem(t("files.showInChat"), {
                    done()
                    (a.f.channel ?: channel)?.let { at ->
                        app.nav.back()
                        app.open(server.address, at)
                        app.core.chat.around(server.address, at, a.f.msg)
                    }
                }, "chat")
                if (mine) MenuItem(t("common.delete"), { ask = Ask.Delete(a.f) }, "trash", danger = true)
            }
        }
        is Ask.Rename -> NameSheet(t("files.renameTitle"), t("common.name"), a.f.name, done) { name ->
            when {
                !validFileName(name) -> t("files.badName")
                else -> {
                    if (name != a.f.name) act { listing.move(a.f, a.f.folder, name) }
                    null
                }
            }
        }
        is Ask.NewFolder -> NameSheet(t("files.newFolder"), t("files.nameInside", "folder" to folder), "", done) { name ->
            val target = inside(folder, name)
            val of = a.f?.channel ?: channel
            when {
                !validFileName(name) || !validFolder(target) || of == null -> t("files.badFolder")
                a.f != null -> { act { listing.move(a.f, target, a.f.name) }; null }
                else -> { made[of] = made[of].orEmpty() - target + target; go(target); null }
            }
        }
        is Ask.Move -> Sheet(done, t("files.moveTitle", "name" to a.f.shown)) {
            LazyColumn(Modifier.weight(1f, fill = false).padding(bottom = S4)) {
                items(foldersOf(a.f.channel ?: channel)) { to ->
                    Node(null, if (to == "/") "/" else leafOf(to), to == a.f.folder, 24.dp * depthOf(to)) {
                        done()
                        if (to != a.f.folder) act { listing.move(a.f, to, a.f.name) }
                    }
                }
                item { MenuItem(t("files.newFolderMore"), { ask = Ask.NewFolder(a.f) }, "plus") }
            }
        }
        is Ask.Delete -> Sheet(done, t("files.deleteTitle", "name" to a.f.shown)) {
            SheetBody {
                Say(t("files.deleteHint"), color = look.text2)
                Row(Modifier.fillMaxWidth(), Arrangement.spacedBy(S3)) {
                    Button(t("common.cancel"), done, Modifier.weight(1f))
                    Button(t("common.delete"), { done(); act { listing.delete(a.f) } }, Modifier.weight(1f), Kind.DANGER)
                }
            }
        }
    }
}

@Composable
private fun Hint(text: String) = Say(text, Modifier.padding(horizontal = S4, vertical = S3), Small, look.text3)

@Composable
private fun Line(icon: String, name: String, about: String?, onClick: () -> Unit, onLong: (() -> Unit)? = null, trailing: @Composable () -> Unit = {}) = Row(
    Modifier.padding(horizontal = S2).fillMaxWidth().press(onClick, onLong = onLong).heightIn(min = 52.dp).padding(start = S2),
    Arrangement.spacedBy(S3), Alignment.CenterVertically,
) {
    Icon(icon)
    Column(Modifier.weight(1f)) {
        Say(name, lines = 1)
        if (about != null) Say(about, style = Small, color = look.text3, lines = 1)
    }
    trailing()
}

/** A place in the tree; the one that is open stands out. */
@Composable
private fun Node(icon: String?, name: String, on: Boolean, indent: Dp = 0.dp, onClick: () -> Unit) = Row(
    Modifier.padding(horizontal = S3).fillMaxWidth().press(onClick, ground = if (on) look.fill else androidx.compose.ui.graphics.Color.Transparent)
        .heightIn(min = HRow).padding(start = S3 + indent, end = S3),
    Arrangement.spacedBy(S3), Alignment.CenterVertically,
) {
    if (icon != null) Icon(icon)
    Say(name, lines = 1)
}

/** Asks for a name; [take] does what it is for, or says what is wrong with it. */
@Composable
private fun BoxScope.NameSheet(title: String, label: String, before: String, onClose: () -> Unit, take: (String) -> String?) {
    var name by remember { mutableStateOf(before) }
    var problem by remember { mutableStateOf<String?>(null) }
    val submit = {
        if (name.isNotBlank()) {
            problem = take(name.trim())
            if (problem == null) onClose()
        }
    }
    Sheet(onClose, title) {
        SheetBody {
            Field(name, { name = it.take(255); problem = null }, label = label, keyboard = KeyboardOptions(imeAction = ImeAction.Done), actions = KeyboardActions { submit() })
            problem?.let { Say(it, style = Small, color = look.danger) }
            Row(Modifier.fillMaxWidth(), Arrangement.spacedBy(S3)) {
                Button(t("common.cancel"), onClose, Modifier.weight(1f))
                Button(t("files.ok"), submit, Modifier.weight(1f), Kind.PRIMARY, enabled = name.isNotBlank())
            }
        }
    }
}
