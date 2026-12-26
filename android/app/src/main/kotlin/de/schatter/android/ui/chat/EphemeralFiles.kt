package de.schatter.android.ui.chat

import android.content.ActivityNotFoundException
import android.content.Context
import android.content.Intent
import android.graphics.BitmapFactory
import android.graphics.ImageDecoder
import android.net.Uri
import android.os.Build
import android.provider.DocumentsContract
import androidx.activity.compose.rememberLauncherForActivityResult
import androidx.activity.result.contract.ActivityResultContracts
import androidx.compose.foundation.Image
import androidx.compose.foundation.background
import androidx.compose.foundation.gestures.detectTapGestures
import androidx.compose.foundation.gestures.rememberTransformableState
import androidx.compose.foundation.gestures.transformable
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxHeight
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.safeDrawingPadding
import androidx.compose.foundation.layout.widthIn
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableFloatStateOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.produceState
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.draw.clipToBounds
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.graphics.ImageBitmap
import androidx.compose.ui.graphics.asImageBitmap
import androidx.compose.ui.graphics.graphicsLayer
import androidx.compose.ui.input.pointer.pointerInput
import androidx.compose.ui.layout.ContentScale
import androidx.compose.ui.layout.onSizeChanged
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.semantics.ProgressBarRangeInfo
import androidx.compose.ui.semantics.progressBarRangeInfo
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.unit.IntSize
import androidx.compose.ui.unit.dp
import androidx.lifecycle.compose.collectAsStateWithLifecycle
import de.schatter.android.AppState
import de.schatter.android.core.EphFile
import de.schatter.android.core.EphItem
import de.schatter.android.core.Server
import de.schatter.android.platform.EphemeralProvider
import de.schatter.android.platform.Lent
import de.schatter.android.ui.Place
import de.schatter.android.ui.Words
import de.schatter.android.ui.app
import de.schatter.android.ui.parts.Bar
import de.schatter.android.ui.parts.Icon
import de.schatter.android.ui.parts.IconButton
import de.schatter.android.ui.parts.Say
import de.schatter.android.ui.parts.Secret
import de.schatter.android.ui.parts.press
import de.schatter.android.ui.t
import de.schatter.android.ui.theme.*
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.launch
import kotlinx.coroutines.withContext
import java.io.IOException
import java.nio.ByteBuffer
import java.text.NumberFormat

/** The largest picture that is decoded, a side, as in the native client. */
private const val SIDE = 8192
/** Pixels a side a picture is held at: in the chat, and large. */
private const val SMALL = 800
private const val LARGE = 2560

/** A file of an ephemeral message: arriving, failed, or here and to be seen, opened and saved. */
@Composable
internal fun EphemeralFile(server: Server, item: EphItem, at: Int) {
    val app = app
    val context = LocalContext.current
    val file = item.files.getOrNull(at) ?: return
    var covered by remember(item.id, at) { mutableStateOf(file.spoiler) }
    if (covered && file.whole) {
        return Box(
            Modifier.fillMaxWidth().press({ covered = false }, ground = look.surface).heightIn(min = 56.dp).padding(horizontal = S3),
            Alignment.CenterStart,
        ) { Say(t("chat.spoiler.press"), style = Small) }
    }
    val large = { app.nav.to(Place.EphemeralPicture(server.address, item.id, at)) }
    val picture = if (file.whole && file.picture) ephemeralPicture(server.address, item.id, at, SMALL) else null
    Column(verticalArrangement = Arrangement.spacedBy(S1)) {
        if (picture != null) Image(
            picture, null,
            Modifier.widthIn(max = 320.dp).heightIn(max = 140.dp).press(large, label = t("chat.file.open", "name" to file.name)),
            contentScale = ContentScale.Fit,
        )
        Row(
            Modifier.widthIn(max = 400.dp).fillMaxWidth().clip(RoundedCornerShape(RadiusS)).background(look.surface),
            verticalAlignment = Alignment.CenterVertically,
        ) {
            val open = { if (picture != null) large() else ask(app, context, server.address, item.id, at, file) }
            Row(
                Modifier.weight(1f).then(if (file.whole) Modifier.press(open, label = t("chat.file.open", "name" to file.name)) else Modifier)
                    .heightIn(min = Touch).padding(start = S3, end = S2, top = S1, bottom = S1),
                Arrangement.spacedBy(S2), Alignment.CenterVertically,
            ) {
                Icon("file")
                Column(Modifier.weight(1f)) {
                    Say(file.name, style = Small, lines = 1)
                    when {
                        file.why != null -> Say(t(file.why), style = Small, color = look.danger)
                        !file.whole || (item.mine && item.sending) -> Progress(file.got, file.size, Modifier.padding(vertical = S2))
                        else -> Say(ephAmount(file.size), style = Small, color = look.text3, lines = 1)
                    }
                }
            }
            if (file.whole) SaveButton(server.address, item.id, at, file)
        }
    }
}

@Composable
private fun Progress(done: Long, of: Long, modifier: Modifier = Modifier) {
    val part = if (of <= 0) 0f else (done.toFloat() / of).coerceIn(0f, 1f)
    Box(
        modifier.fillMaxWidth().height(4.dp).clip(CircleShape).background(look.fillHover)
            .semantics { progressBarRangeInfo = ProgressBarRangeInfo(part, 0f..1f) },
    ) { Box(Modifier.fillMaxWidth(part).fillMaxHeight().background(look.accent)) }
}

/** Saves a file where the person says: the only way anything of an ephemeral message reaches the disk. */
@Composable
private fun SaveButton(server: String, id: String, at: Int, file: EphFile) {
    val app = app
    val context = LocalContext.current
    val contract = remember(file.kind) { ActivityResultContracts.CreateDocument(file.kind.ifEmpty { "application/octet-stream" }) }
    val launcher = rememberLauncherForActivityResult(contract) { to ->
        if (to != null) app.scope.launch {
            val saved = withContext(Dispatchers.IO) { ephSave(context, to, app.core.ephemeral.read(server, id, at, 0, file.size.toInt())) }
            if (!saved) app.nav.remark = "core.file.notLoaded"
        }
    }
    IconButton("download", t("chat.file.download", "name" to file.name), {
        try {
            launcher.launch(file.name)
        } catch (_: ActivityNotFoundException) {
            app.nav.remark = "android.eph.noApp"
        }
    }, size = 18.dp)
}

/** False where there is nothing to save any more, or no room: then nothing is left behind either. */
internal fun ephSave(context: Context, to: Uri, data: ByteArray?): Boolean {
    try {
        if (data != null) {
            (context.contentResolver.openOutputStream(to) ?: throw IOException()).use { it.write(data) }
            return true
        }
    } catch (_: Exception) {
        // Said below.
    }
    try {
        DocumentsContract.deleteDocument(context.contentResolver, to)
    } catch (_: Exception) {
        // An empty file then.
    }
    return false
}

/** Another app gets to read it and could keep it: asked before that, since it is not what was promised here. */
private fun ask(app: AppState, context: Context, server: String, id: String, at: Int, file: EphFile) =
    app.nav.up(Place.Confirm(t("chat.file.open", "name" to file.name), t("android.eph.elsewhere"), t("android.eph.open"), danger = false) {
        val lent = Lent(file.name, file.kind, file.size) { from, length -> app.core.ephemeral.read(server, id, at, from, length) }
        val view = Intent(Intent.ACTION_VIEW).setDataAndType(EphemeralProvider.lend(context, lent), file.kind)
            .addFlags(Intent.FLAG_GRANT_READ_URI_PERMISSION or Intent.FLAG_ACTIVITY_NEW_TASK)
        try {
            context.startActivity(view)
        } catch (_: ActivityNotFoundException) {
            app.nav.remark = "android.eph.noApp"
        }
    })

/** A picture of an ephemeral message, large; two fingers bring it closer. It closes when the message goes. */
@Composable
fun EphemeralPicturePage(server: String, message: String, file: Int) {
    val app = app
    val all by app.core.ephemeral.all.collectAsStateWithLifecycle()
    val item = all[server]?.firstOrNull { it.id == message }
    val shown = item?.files?.getOrNull(file)
    val top = app.nav.pages.lastOrNull() == Place.EphemeralPicture(server, message, file)
    val now = ticking()
    val over = item == null || item.until <= now
    LaunchedEffect(over, top) { if (over && top) app.nav.back() }
    Secret()
    Column(Modifier.fillMaxSize().safeDrawingPadding()) {
        Bar {
            IconButton("left", t("android.back"), app.nav::back)
            Say(shown?.name ?: "", Modifier.weight(1f), BodyStrong, lines = 1)
            if (item != null && shown != null) {
                TimeLeft(item, now)
                SaveButton(server, message, file, shown)
            }
        }
        val picture = if (over) null else ephemeralPicture(server, message, file, LARGE)
        var size by remember { mutableStateOf(IntSize.Zero) }
        var zoom by remember { mutableFloatStateOf(1f) }
        var moved by remember { mutableStateOf(Offset.Zero) }
        fun held(at: Offset, by: Float) = Offset(
            at.x.coerceIn(-size.width * (by - 1) / 2, size.width * (by - 1) / 2),
            at.y.coerceIn(-size.height * (by - 1) / 2, size.height * (by - 1) / 2),
        )
        val fingers = rememberTransformableState { change, pan, _ ->
            zoom = (zoom * change).coerceIn(1f, 8f)
            moved = held(moved + pan, zoom)
        }
        Box(
            Modifier.weight(1f).fillMaxWidth().clipToBounds().onSizeChanged { size = it }
                .pointerInput(Unit) {
                    detectTapGestures(onDoubleTap = {
                        zoom = if (zoom > 1f) 1f else 2.5f
                        moved = Offset.Zero
                    })
                }
                .transformable(fingers, canPan = { zoom > 1f }),
            Alignment.Center,
        ) {
            if (picture != null) Image(
                picture, shown?.name,
                Modifier.fillMaxSize().graphicsLayer { scaleX = zoom; scaleY = zoom; translationX = moved.x; translationY = moved.y },
                contentScale = ContentScale.Fit,
            )
        }
    }
}

/** Decoded off this thread out of the core's memory, and let go of with whatever shows it. */
@Composable
private fun ephemeralPicture(server: String, id: String, file: Int, side: Int): ImageBitmap? {
    val app = app
    return produceState<ImageBitmap?>(null, server, id, file) {
        value = withContext(Dispatchers.Default) {
            val size = app.core.ephemeral.item(server, id)?.files?.getOrNull(file)?.size ?: return@withContext null
            app.core.ephemeral.read(server, id, file, 0, size.toInt())?.let { ephDecode(it, side) }
        }
    }.value
}

/** A picture at no more than about [side] pixels a side; null if it is none, or larger than any that is shown. */
internal fun ephDecode(data: ByteArray, side: Int): ImageBitmap? = try {
    fun sample(w: Int, h: Int): Int {
        if (w !in 1..SIDE || h !in 1..SIDE) throw IOException("too large")
        var by = 1
        while (maxOf(w, h) / by > side) by *= 2
        return by
    }
    if (Build.VERSION.SDK_INT >= 28) {
        ImageDecoder.decodeBitmap(ImageDecoder.createSource(ByteBuffer.wrap(data))) { decoder, info, _ ->
            decoder.setTargetSampleSize(sample(info.size.width, info.size.height))
        }.asImageBitmap()
    } else {
        val bounds = BitmapFactory.Options().apply { inJustDecodeBounds = true }
        BitmapFactory.decodeByteArray(data, 0, data.size, bounds)
        val options = BitmapFactory.Options().apply { inSampleSize = sample(bounds.outWidth, bounds.outHeight) }
        BitmapFactory.decodeByteArray(data, 0, data.size, options)?.asImageBitmap()
    }
} catch (_: Exception) {
    null
} catch (_: OutOfMemoryError) {
    null
}

/** An amount of data as the web client writes it (`formatBytes`, client/src/lib/util.ts). */
internal fun ephAmount(n: Long): String {
    val one = NumberFormat.getNumberInstance(Words.locale).apply { minimumFractionDigits = 1; maximumFractionDigits = 1 }
    return when {
        n < 1024 -> "$n B"
        n < 1024 * 1024 -> "${one.format(n / 1024.0)} KB"
        else -> "${one.format(n / 1024.0 / 1024.0)} MB"
    }
}
