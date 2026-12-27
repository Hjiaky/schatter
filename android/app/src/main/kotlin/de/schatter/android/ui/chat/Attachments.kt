package de.schatter.android.ui.chat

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
import de.schatter.android.core.validFileName
import de.schatter.android.ui.Place
import de.schatter.android.ui.app
import de.schatter.android.ui.files.Player
import de.schatter.android.ui.files.ShownFile
import de.schatter.android.ui.files.filesEnd
import de.schatter.android.ui.files.filesOf
import de.schatter.android.ui.files.formatBytes
import de.schatter.android.ui.files.openFile
import de.schatter.android.ui.files.opensAs
import de.schatter.android.ui.files.rememberSave
import de.schatter.android.ui.files.safeFileName
import de.schatter.android.ui.files.spoilerKey
import de.schatter.android.ui.files.uncovered
import de.schatter.android.ui.parts.Icon
import de.schatter.android.ui.parts.IconButton
import de.schatter.android.ui.parts.Picture
import de.schatter.android.ui.parts.PictureState
import de.schatter.android.ui.parts.Say
import de.schatter.android.ui.parts.filePicture
import de.schatter.android.ui.parts.press
import de.schatter.android.ui.said
import de.schatter.android.ui.t
import de.schatter.android.ui.theme.*
import de.schatter.android.ui.tn
import kotlinx.coroutines.launch
import java.io.File
import kotlin.math.min

/** The most room a picture takes, and those beside each other. */
private val WIDE = 320.dp
private val HIGH = 300.dp
private val LOW = 132.dp

/** What may be played, as its sender named it: a kind of sound or film, and whatever else it says it is only a file (`mediaType` in files.ts). */
private val MEDIA = Regex("(audio|video)/[a-z0-9.+-]{1,60}", RegexOption.IGNORE_CASE)

/** A message's files as one line, where its text would stand and it has none: "📎 holiday.jpg", "📎 3 files". */
fun filesLabel(message: Message): String {
    val files = filesOf(message)
    return when (files.size) {
        0 -> ""
        1 -> "📎 ${safeFileName(files[0].name)}"
        else -> "📎 ${tn("files.count", files.size)}"
    }
}

/** What came with a message (client/src/components/Attachments.svelte): pictures side by side, sound and film played in place, the rest by name. */
@Composable
fun Attachments(server: Server, message: Message) {
    val files = remember(message.meta, message.files) { filesOf(message) }
    if (files.isEmpty()) return
    val app = app
    val menu = { app.nav.up(Place.MessageMenu(server.address, message)) }
    val (there, gone) = files.partition { it.id != null }
    val (pictures, others) = there.partition { it.isPicture }
    Column(Modifier.padding(top = S1), Arrangement.spacedBy(S1)) {
        if (pictures.size == 1) key(pictures[0].hash) { Alone(server, message, pictures[0], menu) }
        else for (pair in pictures.chunked(2)) {
            Row(Modifier.widthIn(max = WIDE).fillMaxWidth(), Arrangement.spacedBy(S1)) {
                // One left over is as wide as two.
                for (f in pair) key(f.hash) { Thumb(server, message, f, Modifier.weight(1f).height(LOW), WIDE, LOW, menu) }
            }
        }
        for (f in others) key(f.hash) { Covered(message, f, Modifier.widthIn(max = 360.dp).fillMaxWidth().height(60.dp)) { FileTile(server, message, f, menu) } }
        // One that is on its way has no files at the server yet, so none of them is gone.
        val ends = remember(message.meta, message.at, message.seq) { filesEnd(message) }
        // Gone after their time, or taken away before.
        val how = if (ends != null && ends <= System.currentTimeMillis()) "chat.file.expired" else "chat.file.removed"
        if (message.seq > 0) repeat(gone.size) { Say(t(how), style = Small, color = look.text3) }
        // They go together: said once, under them.
        if (ends != null && there.isNotEmpty()) Row(horizontalArrangement = Arrangement.spacedBy(S1), verticalAlignment = Alignment.CenterVertically) {
            Icon("timer", size = 14.dp, color = look.text3)
            Say(t("chat.file.until", "date" to Times.full(ends)), style = Small, color = look.text3)
        }
    }
}

/** A picture by itself: as large as it is, within a box, in its own shape unless that is a mere strip. */
@Composable
private fun Alone(server: Server, message: Message, f: ShownFile, menu: () -> Unit) {
    val shape = ((f.width ?: 4).toFloat() / (f.height ?: 3)).coerceIn(0.5f, 3f)
    val most: Dp = minOf(WIDE, HIGH * shape)
    val width = if (f.width == null) most else min(most.value, f.width.toFloat()).coerceAtLeast(96f).dp
    Thumb(server, message, f, Modifier.widthIn(max = width).fillMaxWidth().aspectRatio(shape), WIDE, HIGH, menu)
}

@Composable
private fun Thumb(server: Server, message: Message, f: ShownFile, modifier: Modifier, w: Dp, h: Dp, menu: () -> Unit) = Covered(message, f, modifier) {
    val app = app
    val state = filePicture(server, FileRef(f.id ?: "", f.hash, f.name), f.thumb, w, h)
    Box(
        modifier.press(
            { app.nav.to(Place.Picture(server.address, message, f.hash)) }, ground = look.fill,
            label = t("chat.file.open", "name" to safeFileName(f.name)), onLong = menu,
        ),
        Alignment.Center,
    ) {
        when (state) {
            is PictureState.There -> Picture(state, null, Modifier.fillMaxSize(), ContentScale.Crop)
            is PictureState.Failed -> Say(said(state.why), Modifier.padding(S2), Small, look.danger, TextAlign.Center)
            PictureState.Loading -> Say(t("chat.loading"), Modifier.padding(S2), Small, look.text3, TextAlign.Center)
        }
    }
}

/** What its sender covered is not there, for eyes or a screen reader, until one asks for it; [cover] is the room it takes until then. */
@Composable
private fun Covered(message: Message, f: ShownFile, cover: Modifier, content: @Composable () -> Unit) {
    val at = spoilerKey(message, f)
    if (!f.spoiler || at in uncovered) return content()
    Box(cover.press({ uncovered += at }, ground = look.fill), Alignment.Center) {
        Say(t("chat.spoiler.press"), Modifier.padding(S2), Small, align = TextAlign.Center)
    }
}

/** A file by name: played, opened by another app, or saved. What is played or opened was held against its hash first. */
@Composable
private fun FileTile(server: Server, message: Message, f: ShownFile, menu: () -> Unit) {
    val app = app
    val scope = rememberCoroutineScope()
    val save = rememberSave()
    var busy by remember { mutableStateOf(false) }
    var error by remember { mutableStateOf<String?>(null) }
    var playing by remember { mutableStateOf<File?>(null) }
    var unplayable by remember { mutableStateOf(false) }
    val name = safeFileName(f.name)
    /** The name the server has it under, where that is another: it was renamed, or so the server says. */
    val filed = message.files.firstOrNull { it.h == f.hash }?.n?.takeIf { it != f.name && validFileName(it) && safeFileName(it) == it }

    /** Has the file fetched and checked, then does [with] it what was asked. */
    fun with(what: suspend (File) -> Unit) {
        if (busy) return
        busy = true
        error = null
        scope.launch {
            try {
                what(app.pictures.file(server.address, f.hash, f.size).getOrThrow())
            } catch (e: Said) {
                error = e.key
            } finally {
                busy = false
            }
        }
    }

    val play = { with { playing = it } }
    val keep = { with { save(it, name) } }
    val playable = MEDIA.matches(f.type) && !unplayable
    val open = when {
        playable -> play
        opensAs(name) != null -> { -> with { openFile(app.context, it, name) } }
        else -> keep
    }
    Column(Modifier.widthIn(max = 360.dp).fillMaxWidth(), Arrangement.spacedBy(S1)) {
        playing?.let { file ->
            Player(file, name, film = f.type.startsWith("video/", ignoreCase = true)) {
                playing = null
                unplayable = true
                error = "chat.file.cannotPlay"
            }
        }
        Row(
            Modifier.fillMaxWidth().clip(RoundedCornerShape(RadiusS)).background(look.fill).press(open, onLong = menu).padding(start = S3),
            Arrangement.spacedBy(S2), Alignment.CenterVertically,
        ) {
            Icon("file", size = 24.dp)
            Column(Modifier.weight(1f).padding(vertical = S2)) {
                Say(name, lines = 1)
                if (filed != null) Say(t("chat.file.filedAs", "name" to filed), style = Small, color = look.text3, lines = 1)
                Say(if (busy) t("chat.file.checking") else formatBytes(f.size), style = Small, color = look.text3, lines = 1)
            }
            if (playable && playing == null) IconButton("play", t("chat.file.play", "name" to name), play, enabled = !busy)
            IconButton("download", t("chat.file.download", "name" to name), keep, enabled = !busy)
        }
        error?.let { Say(said(it), style = Small, color = look.danger) }
    }
}
