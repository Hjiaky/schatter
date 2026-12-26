package de.schatter.android.ui.files

import android.app.Activity
import android.os.Build
import androidx.activity.compose.rememberLauncherForActivityResult
import androidx.activity.result.contract.ActivityResultContracts
import androidx.compose.animation.core.Animatable
import androidx.compose.animation.core.animate
import androidx.compose.animation.core.tween
import androidx.compose.foundation.background
import androidx.compose.foundation.gestures.awaitEachGesture
import androidx.compose.foundation.gestures.awaitFirstDown
import androidx.compose.foundation.gestures.calculateCentroid
import androidx.compose.foundation.gestures.calculatePan
import androidx.compose.foundation.gestures.calculateZoom
import androidx.compose.foundation.gestures.detectTapGestures
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.BoxWithConstraints
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.WindowInsets
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.requiredSize
import androidx.compose.foundation.layout.safeDrawing
import androidx.compose.foundation.layout.windowInsetsPadding
import androidx.compose.foundation.pager.HorizontalPager
import androidx.compose.foundation.pager.rememberPagerState
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.runtime.Composable
import androidx.compose.runtime.DisposableEffect
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableFloatStateOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.rememberUpdatedState
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.draw.clipToBounds
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.graphics.TransformOrigin
import androidx.compose.ui.graphics.graphicsLayer
import androidx.compose.ui.input.pointer.pointerInput
import androidx.compose.ui.input.pointer.positionChange
import androidx.compose.ui.input.pointer.util.VelocityTracker
import androidx.compose.ui.layout.ContentScale
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.platform.LocalDensity
import androidx.compose.ui.platform.LocalView
import androidx.compose.ui.platform.testTag
import androidx.compose.ui.semantics.CustomAccessibilityAction
import androidx.compose.ui.semantics.LiveRegionMode
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.customActions
import androidx.compose.ui.semantics.liveRegion
import androidx.compose.ui.semantics.paneTitle
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.semantics.stateDescription
import androidx.compose.ui.unit.dp
import androidx.compose.ui.util.lerp
import androidx.core.view.WindowCompat
import androidx.lifecycle.compose.collectAsStateWithLifecycle
import de.schatter.android.core.FileRef
import de.schatter.android.core.Message
import de.schatter.android.core.Said
import de.schatter.android.core.Server
import de.schatter.android.core.long
import de.schatter.android.core.text
import de.schatter.android.ui.Words
import de.schatter.android.ui.app
import de.schatter.android.ui.parts.Icon
import de.schatter.android.ui.parts.IconButton
import de.schatter.android.ui.parts.Picture
import de.schatter.android.ui.parts.PictureState
import de.schatter.android.ui.parts.Say
import de.schatter.android.ui.parts.filePicture
import de.schatter.android.ui.parts.headOf
import de.schatter.android.ui.parts.pictureType
import de.schatter.android.ui.said
import de.schatter.android.ui.t
import de.schatter.android.ui.theme.*
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.Job
import kotlinx.coroutines.launch
import kotlinx.coroutines.withContext
import kotlinx.serialization.json.JsonArray
import kotlinx.serialization.json.JsonObject
import java.io.File
import java.text.DateFormat
import java.util.Date
import kotlin.math.abs
import kotlin.math.max
import kotlin.math.min
import kotlin.math.roundToInt

/** A picture the viewer can show, and the message it came with. */
internal data class Slide(val message: Message, val file: ShownFile) {
    val key get() = spoilerKey(message, file)
}

/**
 * What one can go through from a picture: those of its message, and of the messages around it that
 * the phone has. A covered one is not among them, as in the web client, unless it is the one opened.
 */
internal fun slidesOf(server: Server?, message: Message, file: String): List<Slide> {
    val log = server?.logs?.get(message.channel)?.messages.orEmpty()
    val around = if (log.any { it.id == message.id }) log else listOf(message)
    return around.flatMap { m -> filesOf(m).map { Slide(m, it) } }.filter { s ->
        val opened = s.message.id == message.id && (s.file.hash == file || s.file.id == file)
        s.file.isPicture && s.file.id != null && (opened || !s.file.spoiler || s.key in uncovered)
    }
}

/** What is left of [slides] after a server said [frame]: a deleted message takes its pictures along. */
internal fun without(slides: List<Slide>, frame: JsonObject, conversation: (String) -> Boolean): List<Slide> = when (frame.text("t")) {
    "deleted" -> slides.filter { it.message.id != frame.text("id") }
    "purged" -> slides.filter {
        it.message.author != frame.text("user") || it.message.seq <= (frame.long("since_seq") ?: 0) || conversation(it.message.channel)
    }
    "file_changed" -> {
        val left = (frame["files"] as? JsonArray).orEmpty().mapNotNull { (it as? JsonObject)?.text("h") }
        slides.filter { it.message.id != frame.text("msg") || it.file.hash in left }
    }
    else -> slides
}

/**
 * A picture of a message large (client/src/components/Lightbox.svelte): two fingers or two taps
 * make it larger, a swipe goes to the next, a pull down or a tap beside it closes. [file] is the
 * hash of the file, or the server's id for it.
 */
@Composable
fun PicturePage(server: String, message: Message, file: String) {
    val app = app
    val servers by app.core.servers.collectAsStateWithLifecycle()
    val at = servers.firstOrNull { it.address == server }
    // As it was when it was opened: what is written meanwhile does not move the pictures under the finger.
    var slides by remember { mutableStateOf(slidesOf(at, message, file)) }
    val start = remember { slides.indexOfFirst { it.message.id == message.id && (it.file.hash == file || it.file.id == file) } }
    val pager = rememberPagerState(start.coerceAtLeast(0)) { slides.size }
    val now = slides.getOrNull(pager.currentPage).takeIf { start >= 0 }

    val shown by rememberUpdatedState(now)
    LaunchedEffect(server) {
        app.core.frames.collect { f ->
            if (f.server != server) return@collect
            val left = without(slides, f.frame) { channel -> app.core.server(server)?.dm(channel) != null }
            if (left.size == slides.size) return@collect
            val gone = shown?.let { it !in left } == true
            slides = left
            if (gone) app.nav.back()
        }
    }

    LightBars()
    // Black under every theme: what stands on it is drawn in a dark one's colours.
    SchatterTheme("moss-dark", calm = LocalCalm.current) {
        Column(
            Modifier.fillMaxSize().background(Media).windowInsetsPadding(WindowInsets.safeDrawing)
                .semantics { paneTitle = now?.file?.name ?: "" },
        ) {
            Head(at, server, now)
            if (now == null) {
                Box(Modifier.fillMaxSize(), Alignment.Center) { Say(t("chat.file.removed"), color = OnMedia) }
            } else {
                HorizontalPager(pager, Modifier.weight(1f).clipToBounds().testTag("viewer"), key = { slides.getOrNull(it)?.key ?: it }, pageSpacing = S4) { page ->
                    slides.getOrNull(page)?.let { Stage(at, it, app.nav::back) }
                }
            }
        }
    }
}

/** The name, who sent it and when, and what can be done with it. */
@Composable
private fun Head(at: Server?, server: String, slide: Slide?) = Row(
    Modifier.fillMaxWidth().padding(S1), verticalAlignment = Alignment.Top,
) {
    val app = app
    IconButton("x", t("common.close"), app.nav::back, color = OnMedia)
    if (slide == null) return@Row
    val (message, file) = slide
    val soft = OnMedia.copy(alpha = 0.72f)
    Column(Modifier.weight(1f).padding(horizontal = S2, vertical = S1)) {
        Say(file.name, style = BodyStrong, color = OnMedia, lines = 1)
        val sent = DateFormat.getDateTimeInstance(DateFormat.MEDIUM, DateFormat.SHORT, Words.locale).format(Date(message.at))
        Say("${at?.nameOf(message.author) ?: message.author.take(8)} · $sent", style = Small, color = soft, lines = 1)
        // Its place among those of its message, as the web client counts them.
        val siblings = remember(message) { filesOf(message).filter { it.isPicture && it.id != null } }
        val place = if (siblings.size < 2) "" else
            " · " + t("chat.viewer.position", "index" to siblings.indexOfFirst { it.hash == file.hash } + 1, "count" to siblings.size)
        Say(formatBytes(file.size) + place, style = Small, color = soft, lines = 1)
        if (!message.verified) Row(horizontalArrangement = Arrangement.spacedBy(S1), verticalAlignment = Alignment.CenterVertically) {
            Icon("warning", size = 14.dp, color = look.danger)
            Say(t("chat.signature.bad"), style = Small, color = look.danger)
        }
    }

    val context = LocalContext.current
    // Not of this page alone: closing it does not break off what is being saved.
    val scope = app.scope
    var busy by remember { mutableStateOf(false) }
    /** Has the file on the phone, checked, and does something with it; says so when that fails. */
    fun onPhone(run: suspend (File, String) -> Boolean) {
        if (busy) return
        busy = true
        scope.launch {
            try {
                app.pictures.file(server, file.hash, file.size).fold(
                    { got ->
                        // Its kind is what it is, not what anyone says it is.
                        val type = withContext(Dispatchers.IO) { runCatching { pictureType(headOf(got)) }.getOrNull() } ?: "application/octet-stream"
                        if (!run(got, type)) app.nav.remark = "android.file.notSaved"
                    },
                    { app.nav.remark = (it as? Said)?.key ?: "core.file.notLoaded" },
                )
            } finally {
                busy = false
            }
        }
    }
    var toPut by remember { mutableStateOf<File?>(null) }
    val place = rememberLauncherForActivityResult(ActivityResultContracts.CreateDocument("image/*")) { uri ->
        val put = toPut
        toPut = null
        if (uri != null && put != null) scope.launch {
            app.nav.remark = if (writeTo(context, put, uri)) "android.file.saved" else "android.file.notSaved"
        }
    }
    IconButton("download", t("chat.file.download", "name" to file.name), {
        onPhone { got, type ->
            // The gallery takes nothing it does not know for a picture: that goes where the person says.
            if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.Q && type.startsWith("image/")) {
                savePicture(context, got, file.name, type).also { if (it) app.nav.remark = "android.file.saved" }
            } else {
                toPut = got
                runCatching { place.launch(safeFileName(file.name)) }.isSuccess
            }
        }
    }, color = OnMedia, enabled = !busy)
    IconButton("external", t("android.file.share"), {
        onPhone { got, type ->
            shareFile(context, got, file.name, type)?.let { choice -> runCatching { context.startActivity(choice) }.isSuccess } ?: false
        }
    }, color = OnMedia, enabled = !busy)
}

private enum class Hand { UNDECIDED, PINCH, MOVE, PULL, PAGER }

/** One picture, and the fingers on it. */
@Composable
private fun Stage(server: Server?, slide: Slide, onClose: () -> Unit) = BoxWithConstraints(Modifier.fillMaxSize(), Alignment.Center) {
    val file = slide.file
    val density = LocalDensity.current.density
    val (sw, sh) = maxWidth to maxHeight
    val ref = FileRef(file.id ?: "", file.hash, file.name)
    // Sharp up to twice the screen, or its own pixels where it has fewer.
    val side = max(sw.value, sh.value).dp * 2
    val whole = filePicture(server, ref, null, side, side, file.size)
    val small = filePicture(server, ref, file.thumb, 480.dp, 480.dp)
    val there = whole as? PictureState.There ?: small as? PictureState.There

    // The size its sender gave holds until the real one is known, so that it does not jump.
    val natural = (whole as? PictureState.There)?.let { it.width to it.height }
        ?: file.width?.let { w -> file.height?.let { w to it } }
        ?: (small as? PictureState.There)?.let { it.width to it.height }
    val frame by rememberUpdatedState(natural?.let { (w, h) -> Frame(w.toFloat(), h.toFloat(), sw.value, sh.value) })

    /** Where the hand put it, and the width of the picture that was for: another one is kept as large on the screen. */
    var hand by remember { mutableStateOf<Pair<View, Float>?>(null) }
    var pulled by remember { mutableFloatStateOf(0f) }
    fun view(f: Frame): View = hand?.let { (v, w) -> f.clamp(v.copy(scale = v.scale * w / f.w)) } ?: f.fit()
    fun zoomed() = frame?.let { it.zoomedIn(view(it)) } == true

    val scope = rememberCoroutineScope()
    val calm = LocalCalm.current
    var gliding by remember { mutableStateOf<Job?>(null) }
    fun show(f: Frame, next: View) { hand = if (f.zoomedIn(next)) next to f.w else null }
    fun glide(f: Frame, next: View) {
        gliding?.cancel()
        if (calm) return show(f, next)
        val from = view(f)
        gliding = scope.launch {
            animate(0f, 1f, animationSpec = tween(DUR)) { k, _ ->
                hand = View(lerp(from.scale, next.scale, k), lerp(from.x, next.x, k), lerp(from.y, next.y, k)) to f.w
            }
            show(f, next)
        }
    }

    val close by rememberUpdatedState(onClose)
    val percent = frame?.let { (view(it).scale * 100).roundToInt() }
    Box(
        Modifier.fillMaxSize().testTag("stage")
            .semantics {
                contentDescription = file.name
                percent?.let { stateDescription = t("chat.viewer.scale", "percent" to it) }
                fun step(factor: Float) = frame?.let { glide(it, it.zoomBy(view(it), factor, it.sw / 2, it.sh / 2)) } != null
                customActions = listOf(
                    CustomAccessibilityAction(t("android.file.zoomIn")) { step(STEP) },
                    CustomAccessibilityAction(t("android.file.zoomOut")) { step(1 / STEP) },
                )
            }
            .pointerInput(slide.key) {
                detectTapGestures(
                    onDoubleTap = { p -> frame?.let { f -> glide(f, f.toggleAt(view(f), p.x / density, p.y / density)) } },
                    onTap = { p ->
                        val beside = frame?.let { f ->
                            val v = view(f)
                            val (x, y) = p.x / density to p.y / density
                            x < v.x || y < v.y || x > v.x + f.w * v.scale || y > v.y + f.h * v.scale
                        }
                        if (beside != false) close()
                    },
                )
            }
            .pointerInput(slide.key) {
                awaitEachGesture {
                    awaitFirstDown(requireUnconsumed = false)
                    gliding?.cancel()
                    var mode = Hand.UNDECIDED
                    var moved = Offset.Zero
                    val speed = VelocityTracker()
                    do {
                        val event = awaitPointerEvent()
                        val down = event.changes.filter { it.pressed && it.previousPressed }
                        val f = frame
                        // Before a finger went anywhere, and after two, a second one makes it a pinch.
                        if (down.size > 1 && mode != Hand.PAGER && mode != Hand.PULL && f != null) {
                            mode = Hand.PINCH
                            val on = event.calculateCentroid() / density
                            val by = event.calculatePan() / density
                            show(f, f.panBy(f.zoomBy(view(f), event.calculateZoom(), on.x, on.y), by.x, by.y))
                        } else if (down.size == 1) {
                            val by = down[0].positionChange()
                            moved += by
                            if (mode == Hand.UNDECIDED && moved.getDistance() > viewConfiguration.touchSlop) {
                                mode = when {
                                    zoomed() -> Hand.MOVE
                                    moved.y > abs(moved.x) -> Hand.PULL
                                    // Sideways the pager takes it.
                                    else -> Hand.PAGER
                                }
                            }
                            when (mode) {
                                Hand.MOVE, Hand.PINCH -> if (f != null) show(f, f.panBy(view(f), by.x / density, by.y / density))
                                Hand.PULL -> {
                                    pulled = max(0f, pulled + by.y)
                                    speed.addPosition(down[0].uptimeMillis, down[0].position)
                                }
                                else -> Unit
                            }
                        }
                        if (mode != Hand.UNDECIDED && mode != Hand.PAGER) event.changes.forEach { it.consume() }
                    } while (event.changes.any { it.pressed })
                    if (mode == Hand.PULL) {
                        val fast = speed.calculateVelocity().y
                        if (fast > -200 && (pulled > size.height / 5f || fast > 1500 && pulled > 0)) close() else scope.launch {
                            Animatable(pulled).animateTo(0f, tween(if (calm) 0 else DUR)) { pulled = value }
                        }
                    }
                }
            },
    ) {
        val f = frame
        if (there != null && f != null) {
            val fit = f.fit()
            Picture(
                there, null,
                Modifier.requiredSize((f.w * fit.scale).dp, (f.h * fit.scale).dp).testTag("picture").graphicsLayer {
                    val v = view(f)
                    // A little smaller the further it is pulled: it is about to go.
                    val shrink = 1 - min(0.3f, pulled / size.height.coerceAtLeast(1f) / 4)
                    transformOrigin = TransformOrigin(0f, 0f)
                    scaleX = v.scale / fit.scale * shrink
                    scaleY = scaleX
                    translationX = v.x * density + size.width * (1 - shrink) / 2
                    translationY = v.y * density + size.height * (1 - shrink) / 2 + pulled
                },
                ContentScale.Fit,
            )
        }
        val says = when (whole) {
            is PictureState.Failed -> said(whole.why)
            PictureState.Loading -> t("chat.loading")
            is PictureState.There -> null
        }
        if (says != null) Say(
            says,
            Modifier.align(Alignment.BottomCenter).padding(S5).clip(RoundedCornerShape(RadiusS)).background(Media.copy(alpha = 0.7f))
                .padding(horizontal = S3, vertical = S2).semantics { liveRegion = LiveRegionMode.Polite },
            Small, OnMedia,
        )
    }
}

/** The signs of the system's bars are light while something black is behind them. */
@Composable
private fun LightBars() {
    val view = LocalView.current
    DisposableEffect(view) {
        val bars = (view.context as? Activity)?.window?.let { WindowCompat.getInsetsController(it, view) }
        val before = bars?.let { it.isAppearanceLightStatusBars to it.isAppearanceLightNavigationBars }
        bars?.isAppearanceLightStatusBars = false
        bars?.isAppearanceLightNavigationBars = false
        onDispose {
            if (before != null) {
                bars.isAppearanceLightStatusBars = before.first
                bars.isAppearanceLightNavigationBars = before.second
            }
        }
    }
}
