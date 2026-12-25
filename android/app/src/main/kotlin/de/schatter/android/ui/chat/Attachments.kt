package de.schatter.android.ui.chat

import androidx.compose.foundation.Image
import androidx.compose.foundation.background
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.aspectRatio
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.widthIn
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.key
import androidx.compose.runtime.mutableStateMapOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.layout.ContentScale
import androidx.compose.ui.text.style.TextAlign
import androidx.compose.ui.unit.Dp
import androidx.compose.ui.unit.dp
import de.schatter.android.core.FileRef
import de.schatter.android.core.Message
import de.schatter.android.core.Said
import de.schatter.android.core.Server
import de.schatter.android.core.ShownFile
import de.schatter.android.core.filesOf
import de.schatter.android.core.metaFiles
import de.schatter.android.core.safeFileName
import de.schatter.android.ui.Place
import de.schatter.android.ui.app
import de.schatter.android.ui.files.Player
import de.schatter.android.ui.files.fetch
import de.schatter.android.ui.files.openFile
import de.schatter.android.ui.files.opensAs
import de.schatter.android.ui.files.rememberSave
import de.schatter.android.ui.files.sizeText
import de.schatter.android.ui.files.smallPicture
import de.schatter.android.ui.parts.Icon
import de.schatter.android.ui.parts.IconButton
import de.schatter.android.ui.parts.Say
import de.schatter.android.ui.parts.press
import de.schatter.android.ui.said
import de.schatter.android.ui.t
import de.schatter.android.ui.theme.*
import de.schatter.android.ui.tn
import kotlinx.coroutines.launch
import java.io.File
import kotlin.math.min

/** Covered files a reader has uncovered, by message and hash; until the app ends. */
private val revealed = mutableStateMapOf<String, Boolean>()

private val WIDE = 320.dp

/** A message's files as one line, where its text would stand and it has none: "📎 holiday.jpg", "📎 3 files". */
fun filesLabel(meta: String?): String {
    val files = metaFiles(meta)
    return when (files.size) {
        0 -> ""
        1 -> "📎 ${safeFileName(files[0].n)}"
        else -> "📎 ${tn("files.count", files.size)}"
    }
}

/** What came with a message (client/src/components/Attachments.svelte): pictures side by side, sound and film played in place, the rest by name. */
@Composable
fun Attachments(server: Server, message: Message) {
    val files = remember(message.meta, message.files, message.seq) { filesOf(message, pending = message.seq <= 0) }
    if (files.isEmpty()) return
    val menu = { app: de.schatter.android.AppState -> app.nav.up(Place.MessageMenu(server.address, message)) }
    val (pictures, others) = files.filter { !it.gone }.partition { it.file.isPicture }
    Column(Modifier.padding(top = S1), Arrangement.spacedBy(S1)) {
        if (pictures.size == 1) key(pictures[0].file.h) { Alone(server, message, pictures[0], menu) }
        else for (pair in pictures.chunked(2)) {
            Row(Modifier.widthIn(max = WIDE).fillMaxWidth(), Arrangement.spacedBy(S1)) {
                // One left over is as wide as two.
                for (f in pair) key(f.file.h) { Picture(server, message, f, Modifier.weight(1f).height(132.dp), menu) }
            }
        }
        for (f in others) key(f.file.h) { Covered(message, f, Modifier.widthIn(max = 360.dp).fillMaxWidth().height(60.dp)) { FileTile(server, f) { menu(it) } } }
        repeat(files.count { it.gone }) { Say(t("chat.file.removed"), style = Small, color = look.text3) }
    }
}

/** A picture by itself: as large as it is, within a box, in its own shape unless that is a mere strip. */
@Composable
private fun Alone(server: Server, message: Message, f: ShownFile, menu: (de.schatter.android.AppState) -> Unit) {
    val w = f.file.w ?: 4
    val h = f.file.ht ?: 3
    val shape = (w.toFloat() / h).coerceIn(0.5f, 3f)
    val most: Dp = minOf(WIDE, 300.dp * shape)
    val width = if (f.file.w == null) most else min(most.value, w.toFloat()).coerceAtLeast(96f).dp
    Picture(server, message, f, Modifier.widthIn(max = width).fillMaxWidth().aspectRatio(shape), menu)
}

@Composable
private fun Picture(server: Server, message: Message, f: ShownFile, modifier: Modifier, menu: (de.schatter.android.AppState) -> Unit) = Covered(message, f, modifier) {
    val app = app
    val small by smallPicture(server, f.file.t ?: return@Covered)
    Box(
        modifier.press(
            { app.nav.to(Place.Picture(server.address, message, f.file.h)) }, ground = look.fill,
            label = t("chat.file.open", "name" to f.name), onLong = { menu(app) },
        ),
        Alignment.Center,
    ) {
        val picture = small.picture
        val why = small.why
        if (picture != null) Image(picture, null, Modifier.fillMaxSize(), contentScale = ContentScale.Crop)
        else Say(if (why != null) said(why) else t("chat.loading"), Modifier.padding(S2), Small, if (why != null) look.danger else look.text3, TextAlign.Center)
    }
}

/** What its sender covered is not there, for eyes or a screen reader, until one asks for it; [cover] is the room it takes until then. */
@Composable
private fun Covered(message: Message, f: ShownFile, cover: Modifier, content: @Composable () -> Unit) {
    val at = "${message.id}:${f.file.h}"
    if (!f.file.sp || revealed[at] == true) return content()
    Box(cover.press({ revealed[at] = true }, ground = look.fill), Alignment.Center) {
        Say(t("chat.spoiler.press"), Modifier.padding(S2), Small, align = TextAlign.Center)
    }
}

/** A file by name: played, opened by another app, or saved. What is played or opened was held against its hash first. */
@Composable
private fun FileTile(server: Server, f: ShownFile, menu: (de.schatter.android.AppState) -> Unit) {
    val app = app
    val scope = rememberCoroutineScope()
    val save = rememberSave()
    var busy by remember { mutableStateOf(false) }
    var error by remember { mutableStateOf<String?>(null) }
    var playing by remember { mutableStateOf<File?>(null) }
    var unplayable by remember { mutableStateOf(false) }

    /** Has the file fetched and checked, then does [with] it what was asked. */
    fun with(what: suspend (File) -> Unit) {
        val id = f.id
        if (busy || id == null) return
        busy = true
        error = null
        scope.launch {
            try {
                what(app.core.fetch(server.address, FileRef(id, f.file.h, f.file.n)))
            } catch (e: Said) {
                error = e.key
            } finally {
                busy = false
            }
        }
    }

    val play = { with { playing = it } }
    val keep = { with { save(it, f.name) } }
    val playable = (f.file.isSound || f.file.isFilm) && !unplayable
    val open = when {
        playable -> play
        opensAs(f.name) != null -> { -> with { openFile(app.context, it, f.name) } }
        else -> keep
    }
    Column(Modifier.widthIn(max = 360.dp).fillMaxWidth(), Arrangement.spacedBy(S1)) {
        playing?.let { file ->
            Player(file, f.name, f.file.isFilm) {
                playing = null
                unplayable = true
                error = "chat.file.cannotPlay"
            }
        }
        Row(
            Modifier.fillMaxWidth().clip(RoundedCornerShape(RadiusS)).background(look.fill)
                .press(open, enabled = f.id != null, label = null, onLong = { menu(app) }).padding(start = S3),
            Arrangement.spacedBy(S2), Alignment.CenterVertically,
        ) {
            Icon("file", size = 24.dp)
            Column(Modifier.weight(1f).padding(vertical = S2)) {
                Say(f.name, lines = 1)
                f.filed?.let { Say(t("chat.file.filedAs", "name" to it), style = Small, color = look.text3, lines = 1) }
                Say(if (busy) t("chat.file.checking") else sizeText(f.file.s), style = Small, color = look.text3, lines = 1)
            }
            if (playable && playing == null) IconButton("play", t("chat.file.play", "name" to f.name), play, enabled = !busy && f.id != null)
            IconButton("download", t("chat.file.download", "name" to f.name), keep, enabled = !busy && f.id != null)
        }
        error?.let { Say(said(it), style = Small, color = look.danger) }
    }
}
