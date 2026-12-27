package de.schatter.android.ui.voice

import android.app.PictureInPictureParams
import android.content.pm.ActivityInfo
import android.content.pm.PackageManager
import android.content.res.Configuration
import android.os.Build
import android.util.Rational
import android.view.accessibility.AccessibilityManager
import androidx.activity.ComponentActivity
import androidx.activity.compose.BackHandler
import androidx.activity.compose.LocalActivity
import androidx.compose.animation.core.RepeatMode
import androidx.compose.animation.core.animateFloat
import androidx.compose.animation.core.animateFloatAsState
import androidx.compose.animation.core.infiniteRepeatable
import androidx.compose.animation.core.rememberInfiniteTransition
import androidx.compose.animation.core.tween
import androidx.compose.foundation.AndroidEmbeddedExternalSurface
import androidx.compose.foundation.Canvas
import androidx.compose.foundation.background
import androidx.compose.foundation.gestures.awaitEachGesture
import androidx.compose.foundation.gestures.awaitFirstDown
import androidx.compose.foundation.gestures.detectTapGestures
import androidx.compose.foundation.gestures.detectTransformGestures
import androidx.compose.foundation.gestures.horizontalDrag
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.BoxScope
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.WindowInsets
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.requiredSize
import androidx.compose.foundation.layout.safeDrawing
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.widthIn
import androidx.compose.foundation.layout.windowInsetsPadding
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.LazyRow
import androidx.compose.foundation.lazy.items
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.runtime.Composable
import androidx.compose.runtime.DisposableEffect
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableIntStateOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberUpdatedState
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.setValue
import androidx.compose.runtime.staticCompositionLocalOf
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.alpha
import androidx.compose.ui.draw.clip
import androidx.compose.ui.draw.clipToBounds
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.geometry.Size
import androidx.compose.ui.graphics.Brush
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.StrokeCap
import androidx.compose.ui.graphics.graphicsLayer
import androidx.compose.ui.input.pointer.pointerInput
import androidx.compose.ui.layout.onSizeChanged
import androidx.compose.ui.platform.LocalConfiguration
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.platform.LocalDensity
import androidx.compose.ui.platform.LocalView
import androidx.compose.ui.semantics.ProgressBarRangeInfo
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.onClick
import androidx.compose.ui.semantics.progressBarRangeInfo
import androidx.compose.ui.semantics.selected
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.semantics.setProgress
import androidx.compose.ui.text.style.TextAlign
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.toSize
import androidx.core.util.Consumer
import androidx.core.app.PictureInPictureModeChangedInfo
import androidx.core.view.WindowCompat
import androidx.core.view.WindowInsetsCompat
import androidx.core.view.WindowInsetsControllerCompat
import androidx.lifecycle.Lifecycle
import androidx.lifecycle.compose.LocalLifecycleOwner
import androidx.lifecycle.compose.collectAsStateWithLifecycle
import androidx.lifecycle.repeatOnLifecycle
import de.schatter.android.core.CAMERA
import de.schatter.android.core.CallState
import de.schatter.android.core.CallStatus
import de.schatter.android.core.Server
import de.schatter.android.core.VoiceState
import de.schatter.android.platform.CorePictures
import de.schatter.android.platform.PhoneMachines
import de.schatter.android.platform.Pictures
import de.schatter.android.platform.ScreenDecoder
import de.schatter.android.ui.Place
import de.schatter.android.ui.app
import de.schatter.android.ui.parts.Avatar
import de.schatter.android.ui.parts.Button
import de.schatter.android.ui.parts.Icon
import de.schatter.android.ui.parts.Say
import de.schatter.android.ui.parts.press
import de.schatter.android.ui.t
import de.schatter.android.ui.theme.*
import kotlinx.coroutines.awaitCancellation
import kotlinx.coroutines.delay
import kotlin.math.max
import kotlin.math.min
import kotlin.math.roundToInt

// Watching someone's shared screen or their camera (client/src/components/ScreenTile.svelte, ScreenStage.svelte).
// A phone has room for one at a time: opening the page watches a screen, leaving it stops, and
// going to another one lets go of the one before. What one does not see costs nobody any data.

/** Where the pictures come from; a test puts its own in. */
val LocalPictures = staticCompositionLocalOf<Pictures> { CorePictures }

/** What the pictures are drawn on; a test has no decoder of a phone. */
internal val LocalPane = staticCompositionLocalOf<@Composable (ScreenDecoder, Modifier) -> Unit> { { decoder, modifier -> Pane(decoder, modifier) } }

/** The controls lie over the picture, so they go away when nobody touches them. */
private const val REST_MS = 3000L
/** Names read out or listed at most: a server says who watches. */
private const val NAMES = 200

/** Something one can watch: the screen of someone, or their camera. [key] is what it is watched by. */
internal class Share(val by: VoiceState, val camera: Boolean) {
    val key: String get() = if (camera) by.cameraKey else by.user
}

/** What one may watch in the call one is in: the screens, then the cameras. */
internal fun sharesIn(call: CallState, server: Server?): List<Share> {
    val others = server?.voice?.values?.filter { it.channel == call.channel && it.user != server.me?.id }.orEmpty()
    return others.filter { it.screen }.map { Share(it, false) } + others.filter { it.camera }.map { Share(it, true) }
}

/** [what]: whose screen, by their id, or whose camera ([VoiceState.cameraKey]). */
@Composable
fun ScreenPage(what: String) {
    val app = app
    val voice = app.core.voice
    val call by app.core.call.collectAsStateWithLifecycle()
    val servers by app.core.servers.collectAsStateWithLifecycle()
    val settings by app.store.settings.collectAsStateWithLifecycle()
    val server = servers.firstOrNull { it.address == call.server }
    val shares = sharesIn(call, server)

    /** What it is now: another one is a tap away. */
    var watched by rememberSaveable { mutableStateOf(what) }
    val camera = watched.startsWith(CAMERA)
    val whose = watched.removePrefix(CAMERA)
    val connected = call.status == CallStatus.CONNECTED
    val there = watched in call.watching

    fun close(stop: Boolean) {
        if (stop) voice.watch(watched, false)
        app.nav.close(Place.Screen(what))
    }

    // It ends with the share and with the call. While the call is being made again nobody can tell.
    val over = !call.on || connected && shares.none { it.key == watched }
    LaunchedEffect(over) { if (over) close(stop = false) }
    LaunchedEffect(watched, connected) {
        if (!connected || over) return@LaunchedEffect
        for (other in call.watching) if (other != watched) voice.watch(other, false)
        if (!there) voice.watch(watched, true)
    }
    // Stopped from elsewhere; after a loss the core takes a moment to watch again by itself.
    var seen by remember(watched) { mutableStateOf(false) }
    LaunchedEffect(watched, there, connected) {
        if (there) seen = true
        else if (seen && connected) { delay(1500); close(stop = false) }
    }

    var muted by rememberSaveable(watched) { mutableStateOf(false) }
    val volume = settings.screenVolumes[watched]?.takeIf(Float::isFinite)?.coerceIn(0f, MAX_VOLUME) ?: 1f
    LaunchedEffect(watched, there, muted, volume) { if (there && !camera) voice.volume(watched, if (muted) 0f else volume, screen = true) }

    val pictures = LocalPictures.current
    val decoder = remember { ScreenDecoder(pictures, voice::keyframe).apply { watch(what) } }
    DisposableEffect(decoder) { decoder.start(); onDispose(decoder::end) }
    LaunchedEffect(watched) { decoder.watch(watched) }
    val shown by decoder.shown.collectAsStateWithLifecycle()

    // The shape of the last picture holds while the next one is waited for.
    var shape by remember { mutableStateOf(Size(16f, 9f)) }
    if (shown.picture) shape = Size(shown.width.toFloat(), shown.height.toFloat())

    var full by rememberSaveable { mutableStateOf(false) }
    BackHandler { if (full) full = false else close(stop = true) }
    val small = pictureInPicture(shown.picture, shape) { close(stop = true) }
    val lying = LocalConfiguration.current.orientation == Configuration.ORIENTATION_LANDSCAPE
    TheWholeScreen(turned = full && shape.width >= shape.height, bare = full || lying || small)
    val view = LocalView.current
    DisposableEffect(shown.picture) { view.keepScreenOn = shown.picture; onDispose { view.keepScreenOn = false } }

    val sizes by app.core.sizes.collectAsStateWithLifecycle()
    val size = sizes[watched]
    // As large as it is drawn, small in the small window beside other apps.
    var drawn by remember { mutableIntStateOf(0) }
    LaunchedEffect(watched, there, drawn) { if (there && drawn > 0) voice.placed(watched, drawn.toFloat()) }

    val name = server?.nameOf(whose) ?: whose.take(8)
    val state = server?.voice?.get(whose)
    // The title is apart from the sentence around it, whichever way it is written.
    val caption = state?.title?.takeIf { !camera }?.let { t("voice.title.showing", "name" to name, "title" to "\u2068$it\u2069") } ?: name

    val names = state?.viewers.orEmpty().take(NAMES).map { server?.nameOf(it) ?: it.take(8) }

    var controls by remember { mutableStateOf(true) }
    var who by remember { mutableStateOf(false) }
    var choosing by remember { mutableStateOf(false) }
    var held by remember { mutableStateOf(false) }
    var touched by remember { mutableIntStateOf(0) }
    val stay = who || choosing || held || !shown.picture || readAloud()
    LaunchedEffect(controls, touched, stay) { if (controls && !stay) { delay(REST_MS); controls = false } }

    var lens by remember(watched) { mutableStateOf(Lens()) }
    Box(Modifier.fillMaxSize().background(Media).clipToBounds()) {
        Picture(
            decoder, shape, if (small) Lens() else lens, { lens = it }, caption,
            onTap = { controls = !controls || stay; who = false; choosing = false; touched++ }, onDrawn = { drawn = it },
        )
        // What a surface showed last stays on it: it is not what is there now.
        if (!shown.picture) Box(Modifier.matchParentSize().background(Media))
        if (small) return@Box
        when {
            shown.broken -> Column(Modifier.align(Alignment.Center).padding(S5), Arrangement.spacedBy(S4), Alignment.CenterHorizontally) {
                Say(t("android.screen.broken"), color = OnMedia, align = TextAlign.Center)
                Button(t("core.view.again"), decoder::again)
            }
            call.status == CallStatus.RECONNECTING -> Say(
                t("android.voice.reconnecting"),
                Modifier.align(Alignment.Center).clip(RoundedCornerShape(RadiusS)).background(MediaScrim).padding(horizontal = S3, vertical = S2),
                color = OnMedia,
            )
            !shown.picture -> Waiting(Modifier.align(Alignment.Center))
        }
        size?.why?.let { SizeNote(it, name) }
        val calm = LocalCalm.current
        val seenBy by animateFloatAsState(if (controls || stay) 1f else 0f, tween(if (calm) 0 else DUR), label = "controls")
        if (seenBy > 0f) Box(Modifier.matchParentSize().alpha(seenBy)) {
            Head(caption, t(if (camera) "voice.camera.stop" else "voice.tile.stopWatchingLabel", "name" to name), { close(stop = true) }) {
                // Who watches a camera is for the one in front of it.
                if (!camera) Viewers(state?.viewers.orEmpty().size, names) { who = !who }
            }
            if (who && names.isNotEmpty()) Names(names)
            Foot {
                if (choosing && size?.several == true) SizeChoice(size.choice, t("voice.size.label", "name" to name)) { choice ->
                    choosing = false
                    touched++
                    voice.size(watched, choice)
                }
                if (shares.size > 1) Shares(shares, server, watched, settings.faces) { next ->
                    touched++
                    watched = next
                }
                Row(Modifier.fillMaxWidth(), verticalAlignment = Alignment.CenterVertically) {
                    val percent = (volume * 100).roundToInt()
                    // A camera has no sound of its own: how loud someone speaks is theirs.
                    if (camera) Spacer(Modifier.weight(1f)) else Over(
                        if (muted || call.deafened) "speaker-off" else "speaker",
                        t(if (muted) "voice.tile.unmuteLabel" else "voice.tile.muteLabel", "name" to name),
                    ) { muted = !muted; touched++ }
                    if (!camera) Row(Modifier.weight(1f), verticalAlignment = Alignment.CenterVertically) {
                        Level(
                            volume, t("voice.tile.volume", "name" to name, "percent" to percent), Modifier.weight(1f, fill = false).widthIn(max = 280.dp).fillMaxWidth(),
                            onHold = { held = it },
                        ) { next ->
                            muted = false
                            if (next != volume) app.store.set { it.copy(screenVolumes = it.screenVolumes + (watched to next)) }
                        }
                        Say(t("voice.tile.percent", "percent" to percent), Modifier.widthIn(min = 56.dp).padding(start = S2), Small, OnMedia, lines = 1)
                    }
                    if (size?.several == true) Over("sliders", t("voice.size.label", "name" to name)) { choosing = !choosing; touched++ }
                    Box(
                        Modifier.press({ lens = Lens(fill = !lens.fill); touched++ }, pressed = OnMedia.copy(alpha = 0.2f))
                            .heightIn(min = Touch).padding(horizontal = S3),
                        Alignment.Center,
                    ) { Say(t(if (lens.fill) "android.screen.fit" else "android.screen.fill"), style = SmallStrong, color = OnMedia, lines = 1) }
                    Over("expand", t(if (full) "voice.tile.leaveFull" else "voice.tile.fullScreen")) { full = !full; touched++ }
                }
            }
        }
    }
}

// -------------------------------------------------------------------------------------- the picture

/**
 * How one looks at a picture: whole, or filling the screen; [zoom] times larger than that, and moved
 * by [x] and [y] pixels from the middle.
 */
internal data class Lens(val fill: Boolean = false, val zoom: Float = 1f, val x: Float = 0f, val y: Float = 0f) {
    /** How much larger than [fitted], the whole picture in [box]. */
    fun scale(box: Size, fitted: Size): Float = zoom * if (fill) max(box.width / fitted.width, box.height / fitted.height) else 1f

    /** Never beyond an edge of the picture, and in the middle where it is smaller than the screen. */
    fun held(box: Size, fitted: Size): Lens {
        val s = scale(box, fitted)
        val across = max(0f, (fitted.width * s - box.width) / 2)
        val down = max(0f, (fitted.height * s - box.height) / 2)
        return copy(x = x.coerceIn(-across, across), y = y.coerceIn(-down, down))
    }

    /** Two fingers around [centre], from the middle of the box: what lies between them stays there. */
    fun pinched(box: Size, fitted: Size, centre: Offset, moved: Offset, by: Float): Lens {
        val from = held(box, fitted)
        val next = (from.zoom * if (by.isFinite()) by else 1f).coerceIn(1f, MAX_ZOOM)
        val grown = next / from.zoom
        return from.copy(
            zoom = next,
            x = centre.x + (from.x - centre.x) * grown + moved.x,
            y = centre.y + (from.y - centre.y) * grown + moved.y,
        ).held(box, fitted)
    }

    companion object {
        /** A screen of 4K on a phone held upright is at its own size at about four. */
        const val MAX_ZOOM = 8f
        const val CLOSER = 2.5f

        fun fitted(box: Size, shape: Size): Size = min(box.width / shape.width, box.height / shape.height).let { Size(shape.width * it, shape.height * it) }
    }
}

@Composable
private fun BoxScope.Picture(decoder: ScreenDecoder, shape: Size, lens: Lens, onLens: (Lens) -> Unit, says: String, onTap: () -> Unit, onDrawn: (Int) -> Unit) {
    var box by remember { mutableStateOf(Size.Zero) }
    val now by rememberUpdatedState(lens)
    val form by rememberUpdatedState(shape)
    val tap by rememberUpdatedState(onTap)
    val change by rememberUpdatedState(onLens)
    fun pinch(centre: Offset, moved: Offset, by: Float) {
        if (box.isEmpty()) return
        change(now.pinched(box, Lens.fitted(box, form), centre - Offset(box.width / 2, box.height / 2), moved, by))
    }
    Box(
        Modifier.matchParentSize().onSizeChanged { box = it.toSize() }
            .pointerInput(Unit) { detectTransformGestures { centre, moved, by, _ -> pinch(centre, moved, by) } }
            .pointerInput(Unit) {
                detectTapGestures(
                    onDoubleTap = { at -> if (now.zoom > 1f) change(Lens(now.fill)) else pinch(at, Offset.Zero, Lens.CLOSER) },
                    onTap = { tap() },
                )
            }
            .semantics { contentDescription = says; onClick { tap(); true } },
        Alignment.Center,
    ) {
        if (box.isEmpty()) return@Box
        val fitted = Lens.fitted(box, shape)
        LaunchedEffect(fitted.height) { onDrawn(fitted.height.roundToInt()) }
        val at = lens.held(box, fitted)
        val scale = at.scale(box, fitted)
        with(LocalDensity.current) {
            LocalPane.current(
                decoder,
                Modifier.requiredSize(fitted.width.toDp(), fitted.height.toDp()).graphicsLayer {
                    scaleX = scale; scaleY = scale; translationX = at.x; translationY = at.y
                },
            )
        }
    }
}

/** The surface the phone's decoder draws on: one that can be moved and made larger as the rest can. */
@Composable
private fun Pane(decoder: ScreenDecoder, modifier: Modifier) {
    val lifecycle = LocalLifecycleOwner.current.lifecycle
    AndroidEmbeddedExternalSurface(modifier) {
        onSurface { surface, _, _ ->
            surface.onDestroyed { decoder.detach() }
            // With the app out of sight nothing is decoded; its small window counts as in sight.
            lifecycle.repeatOnLifecycle(Lifecycle.State.STARTED) {
                decoder.attach(PhoneMachines(surface))
                try { awaitCancellation() } finally { decoder.detach() }
            }
        }
    }
}

@Composable
private fun Waiting(modifier: Modifier) {
    val says = t("voice.tile.waiting")
    val breath = if (LocalCalm.current) 0.7f else rememberInfiniteTransition(label = "waiting")
        .animateFloat(0.3f, 1f, infiniteRepeatable(tween(900), RepeatMode.Reverse), label = "breath").value
    Box(modifier.size(S3).alpha(breath).clip(CircleShape).background(OnMedia).semantics { contentDescription = says })
}

// ------------------------------------------------------------------------------------- the controls

@Composable
private fun BoxScope.Head(caption: String, stops: String, onStop: () -> Unit, more: @Composable () -> Unit) = Box(
    Modifier.align(Alignment.TopCenter).fillMaxWidth().background(Brush.verticalGradient(0.7f to MediaScrim, 1f to Color.Transparent))
        .windowInsetsPadding(WindowInsets.safeDrawing).padding(horizontal = S1).padding(bottom = S4),
) {
    Row(Modifier.fillMaxWidth(), Arrangement.spacedBy(S1)) {
        Over("x", stops, onClick = onStop)
        Say(caption, Modifier.weight(1f).align(Alignment.CenterVertically), Small, OnMedia, lines = 2)
        more()
    }
}

@Composable
private fun BoxScope.Foot(content: @Composable () -> Unit) = Box(
    Modifier.align(Alignment.BottomCenter).fillMaxWidth().background(Brush.verticalGradient(0f to Color.Transparent, 0.3f to MediaScrim))
        .windowInsetsPadding(WindowInsets.safeDrawing).padding(horizontal = S1).padding(top = S4, bottom = S1),
) { Column(verticalArrangement = Arrangement.spacedBy(S1)) { content() } }

/** An icon one can press, over a picture. */
@Composable
private fun Over(icon: String, label: String, onClick: () -> Unit) =
    Box(Modifier.size(Touch).press(onClick, pressed = OnMedia.copy(alpha = 0.2f), label = label), Alignment.Center) { Icon(icon, color = OnMedia) }

/** Who watches (Viewers.svelte): how many, and their names ([Names]) on a tap. */
@Composable
private fun Viewers(count: Int, names: List<String>, onOpen: () -> Unit) {
    val says = if (names.isEmpty()) t("people.viewers.none") else t("people.viewers.watching", "names" to names.joinToString(", "))
    Row(
        Modifier.press(onOpen, enabled = names.isNotEmpty(), pressed = OnMedia.copy(alpha = 0.2f), label = says).height(Touch).widthIn(min = Touch).padding(horizontal = S2),
        Arrangement.spacedBy(S1, Alignment.CenterHorizontally), Alignment.CenterVertically,
    ) {
        Icon("eye", size = 16.dp, color = OnMedia)
        Say("$count", style = Small, color = OnMedia, lines = 1)
    }
}

@Composable
private fun BoxScope.Names(names: List<String>) = LazyColumn(
    Modifier.align(Alignment.TopEnd).windowInsetsPadding(WindowInsets.safeDrawing).padding(top = Touch + S1, end = S2)
        .widthIn(max = 280.dp).heightIn(max = 240.dp).clip(RoundedCornerShape(RadiusS)).background(MediaScrim).padding(horizontal = S3, vertical = S2),
) { items(names) { Say(it, style = Small, color = OnMedia) } }

/** In which size it is to come (client/src/components/SizeChoice.svelte): one of three. */
@Composable
private fun SizeChoice(now: String, label: String, onPick: (String) -> Unit) = Column(
    Modifier.fillMaxWidth().padding(horizontal = S2).clip(RoundedCornerShape(RadiusS)).background(MediaScrim).semantics { contentDescription = label },
) {
    for ((choice, words) in listOf("auto" to "voice.size.auto", "large" to "voice.size.large", "small" to "voice.size.small")) Row(
        Modifier.fillMaxWidth().press({ onPick(choice) }, pressed = OnMedia.copy(alpha = 0.2f)).semantics { selected = choice == now }.heightIn(min = Touch).padding(horizontal = S3),
        Arrangement.spacedBy(S2), Alignment.CenterVertically,
    ) {
        Box(Modifier.size(18.dp)) { if (choice == now) Icon("check", size = 18.dp, color = OnMedia) }
        Say(t(words), style = Small, color = OnMedia)
    }
}

/** That it is not the picture that was wished for, and whose doing that is. */
@Composable
private fun BoxScope.SizeNote(why: String, name: String) {
    val (words, tip) = when (why) {
        "line" -> t("voice.size.line") to t("voice.size.lineTip")
        "large" -> t("voice.size.only") to t("voice.size.onlyTip", "name" to name)
        else -> t("voice.size.sender") to t("voice.size.senderTip", "name" to name)
    }
    Say(
        words,
        Modifier.align(Alignment.TopCenter).windowInsetsPadding(WindowInsets.safeDrawing).padding(top = Touch + S1)
            .clip(RoundedCornerShape(RadiusS)).background(MediaScrim).semantics { contentDescription = tip }.padding(horizontal = S3, vertical = S1),
        Small, OnMedia, lines = 1,
    )
}

/** The other screens and cameras in the channel: one tap away. */
@Composable
private fun Shares(shares: List<Share>, server: Server?, watched: String, faces: Boolean, onPick: (String) -> Unit) = LazyRow(
    Modifier.fillMaxWidth().semantics { contentDescription = t("voice.stage.label") }.padding(horizontal = S2), horizontalArrangement = Arrangement.spacedBy(S2),
) {
    items(shares, key = { it.key }) { share ->
        val on = share.key == watched
        val user = share.by.user
        val name = server?.nameOf(user) ?: user.take(8)
        Row(
            Modifier.press(
                { if (!on) onPick(share.key) }, ground = if (on) OnMedia.copy(alpha = 0.25f) else MediaScrim, pressed = OnMedia.copy(alpha = 0.35f),
                label = t(if (share.camera) "voice.camera.watch" else "sidebar.screen.watch", "name" to name),
            ).semantics { selected = on }.height(Touch).padding(horizontal = S3),
            Arrangement.spacedBy(S2), Alignment.CenterVertically,
        ) {
            Avatar(server, user, 24.dp, faces = faces)
            Say(name, Modifier.widthIn(max = 160.dp), Small, OnMedia, lines = 1)
            Icon(if (share.camera) "camera" else "screen", size = 14.dp, color = OnMedia)
        }
    }
}

/** How loud: a line one draws along, in steps of five per cent. */
@Composable
private fun Level(value: Float, label: String, modifier: Modifier, onHold: (Boolean) -> Unit, onChange: (Float) -> Unit) {
    val change by rememberUpdatedState(onChange)
    val hold by rememberUpdatedState(onHold)
    fun step(v: Float) = (v * 20).roundToInt().coerceIn(0, (MAX_VOLUME * 20).toInt()) / 20f
    Canvas(
        modifier.height(Touch)
            .pointerInput(Unit) {
                val edge = 8.dp.toPx()
                fun at(x: Float) = change(step((x - edge) / (size.width - 2 * edge) * MAX_VOLUME))
                awaitEachGesture {
                    val down = awaitFirstDown()
                    down.consume()
                    hold(true)
                    try {
                        at(down.position.x)
                        horizontalDrag(down.id) { it.consume(); at(it.position.x) }
                    } finally { hold(false) }
                }
            }
            .semantics {
                contentDescription = label
                progressBarRangeInfo = ProgressBarRangeInfo(value, 0f..MAX_VOLUME, (MAX_VOLUME * 20).toInt() - 1)
                setProgress { change(step(it)); true }
            },
    ) {
        val edge = 8.dp.toPx()
        val y = size.height / 2
        val x = edge + (size.width - 2 * edge) * (value / MAX_VOLUME)
        drawLine(OnMedia.copy(alpha = 0.35f), Offset(edge, y), Offset(size.width - edge, y), 3.dp.toPx(), StrokeCap.Round)
        drawLine(OnMedia, Offset(edge, y), Offset(x, y), 3.dp.toPx(), StrokeCap.Round)
        drawCircle(OnMedia, edge, Offset(x, y))
    }
}

/** Whether a screen is read aloud: then what one can press does not go away by itself. */
@Composable
private fun readAloud(): Boolean {
    val context = LocalContext.current
    return remember { context.getSystemService(AccessibilityManager::class.java)?.isTouchExplorationEnabled == true }
}

// ------------------------------------------------------------------------------- the phone around it

/** Turns the phone's screen on its side, takes the system's bars away, and puts both back at the end. */
@Composable
private fun TheWholeScreen(turned: Boolean, bare: Boolean) {
    val activity = LocalActivity.current ?: return
    val view = LocalView.current
    val bars = remember(activity) { WindowCompat.getInsetsController(activity.window, view) }
    DisposableEffect(activity) {
        val dark = bars.isAppearanceLightStatusBars to bars.isAppearanceLightNavigationBars
        bars.isAppearanceLightStatusBars = false
        bars.isAppearanceLightNavigationBars = false
        bars.systemBarsBehavior = WindowInsetsControllerCompat.BEHAVIOR_SHOW_TRANSIENT_BARS_BY_SWIPE
        onDispose {
            bars.isAppearanceLightStatusBars = dark.first
            bars.isAppearanceLightNavigationBars = dark.second
            bars.show(WindowInsetsCompat.Type.systemBars())
            activity.requestedOrientation = ActivityInfo.SCREEN_ORIENTATION_UNSPECIFIED
        }
    }
    LaunchedEffect(activity, turned) {
        activity.requestedOrientation = if (turned) ActivityInfo.SCREEN_ORIENTATION_SENSOR_LANDSCAPE else ActivityInfo.SCREEN_ORIENTATION_UNSPECIFIED
    }
    LaunchedEffect(activity, bare) {
        if (bare) bars.hide(WindowInsetsCompat.Type.systemBars()) else bars.show(WindowInsetsCompat.Type.systemBars())
    }
}

/** The widest and the narrowest small window Android takes. */
private const val WIDEST = 2.39f

/**
 * Who leaves the app while there is a picture takes it along in a small window; closing that one is
 * [onClosed]. Says whether it is there now.
 */
@Composable
private fun pictureInPicture(picture: Boolean, shape: Size, onClosed: () -> Unit): Boolean {
    val activity = LocalActivity.current as? ComponentActivity ?: return false
    if (!remember(activity) { activity.packageManager.hasSystemFeature(PackageManager.FEATURE_PICTURE_IN_PICTURE) }) return false
    var small by remember(activity) { mutableStateOf(activity.isInPictureInPictureMode) }
    val closed by rememberUpdatedState(onClosed)
    fun params(auto: Boolean): PictureInPictureParams {
        val ratio = (shape.width / shape.height).coerceIn(1 / WIDEST, WIDEST)
        return PictureInPictureParams.Builder().setAspectRatio(Rational((ratio * 1000).roundToInt(), 1000))
            .apply { if (Build.VERSION.SDK_INT >= 31) setAutoEnterEnabled(auto) }.build()
    }
    DisposableEffect(activity) {
        val changed = Consumer<PictureInPictureModeChangedInfo> { info ->
            small = info.isInPictureInPictureMode
            // Back in the app it is started; closed, it is not.
            if (!small && !activity.lifecycle.currentState.isAtLeast(Lifecycle.State.STARTED)) closed()
        }
        activity.addOnPictureInPictureModeChangedListener(changed)
        onDispose {
            activity.removeOnPictureInPictureModeChangedListener(changed)
            // The share ended: a small window of the chat is not what was asked for.
            if (activity.isInPictureInPictureMode && !activity.isChangingConfigurations) activity.moveTaskToBack(true)
        }
    }
    DisposableEffect(activity, picture, shape) {
        val leaves = Runnable { quietly { activity.enterPictureInPictureMode(params(true)) } }
        if (Build.VERSION.SDK_INT >= 31) quietly { activity.setPictureInPictureParams(params(picture)) }
        else if (picture) activity.addOnUserLeaveHintListener(leaves)
        onDispose {
            if (Build.VERSION.SDK_INT >= 31) quietly { activity.setPictureInPictureParams(params(false)) }
            else activity.removeOnUserLeaveHintListener(leaves)
        }
    }
    return small
}

/** A phone may refuse a small window (a work profile, a setting): then there is none. */
private fun quietly(what: () -> Unit) {
    try { what() } catch (_: IllegalStateException) {} catch (_: IllegalArgumentException) {}
}
