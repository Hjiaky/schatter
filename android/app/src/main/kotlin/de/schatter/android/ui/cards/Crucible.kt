package de.schatter.android.ui.cards

import androidx.compose.animation.core.CubicBezierEasing
import androidx.compose.animation.core.Easing
import androidx.compose.animation.core.FastOutSlowInEasing
import androidx.compose.animation.core.LinearEasing
import androidx.compose.animation.core.animate
import androidx.compose.animation.core.tween
import androidx.compose.foundation.background
import androidx.compose.foundation.gestures.detectTapGestures
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.BoxWithConstraints
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.ColumnScope
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.offset
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.runtime.Composable
import androidx.compose.runtime.CompositionLocalProvider
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.Stable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.key
import androidx.compose.runtime.mutableFloatStateOf
import androidx.compose.runtime.mutableIntStateOf
import androidx.compose.runtime.mutableStateListOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.runtime.withFrameNanos
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.draw.drawBehind
import androidx.compose.ui.draw.drawWithCache
import androidx.compose.ui.focus.FocusRequester
import androidx.compose.ui.focus.focusRequester
import androidx.compose.ui.focus.onFocusChanged
import androidx.compose.ui.geometry.CornerRadius
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.geometry.Rect
import androidx.compose.ui.geometry.RoundRect
import androidx.compose.ui.geometry.Size
import androidx.compose.ui.geometry.lerp
import androidx.compose.ui.graphics.Brush
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.Path
import androidx.compose.ui.graphics.StrokeCap
import androidx.compose.ui.graphics.drawscope.DrawScope
import androidx.compose.ui.graphics.drawscope.Stroke
import androidx.compose.ui.graphics.drawscope.clipPath
import androidx.compose.ui.graphics.drawscope.scale
import androidx.compose.ui.graphics.drawscope.translate
import androidx.compose.ui.graphics.drawscope.withTransform
import androidx.compose.ui.graphics.graphicsLayer
import androidx.compose.ui.graphics.lerp
import androidx.compose.ui.hapticfeedback.HapticFeedback
import androidx.compose.ui.hapticfeedback.HapticFeedbackType
import androidx.compose.ui.input.pointer.pointerInput
import androidx.compose.ui.layout.boundsInRoot
import androidx.compose.ui.layout.onGloballyPositioned
import androidx.compose.ui.platform.LocalDensity
import androidx.compose.ui.platform.testTag
import androidx.compose.ui.semantics.clearAndSetSemantics
import androidx.compose.ui.text.drawText
import androidx.compose.ui.text.rememberTextMeasurer
import androidx.compose.ui.text.style.TextAlign
import androidx.compose.ui.unit.Density
import androidx.compose.ui.unit.Dp
import androidx.compose.ui.unit.IntOffset
import androidx.compose.ui.unit.IntSize
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.em
import de.schatter.android.ui.parts.press
import de.schatter.android.ui.t
import de.schatter.android.ui.theme.*
import de.schatter.android.ui.voice.firePicture
import kotlin.math.PI
import kotlin.math.abs
import kotlin.math.atan2
import kotlin.math.cos
import kotlin.math.hypot
import kotlin.math.pow
import kotlin.math.roundToInt
import kotlin.math.sin
import kotlinx.coroutines.coroutineScope
import kotlinx.coroutines.delay
import kotlinx.coroutines.launch

// Fusing ten items of a tier into one of the next (client/src/components/Crucible.svelte): the
// crucible with a place for each piece, how they run together, a moment of nothing, and what came
// of them. It shows a result and decides none: the pieces lean in while the server is waited for,
// and only what it answered takes them to the end. When what happens and how it sounds is worked
// out in Rust by the native client's unbox.rs; where things lie is client/src/lib/fuse.ts.

/** How far in the pieces lean while the server is waited for: a share of the way to the middle. */
private const val LEAN = 0.13f
private const val FLIGHT = 300
private const val DROP = 108f
/** How long the light over the crucible takes to go out, and to come back (`DIM` in fuse.ts), in milliseconds; and what it is dark like (`--night`). */
private const val DIM = 350
/** From here on (a share of the way) the middle grows white: before it, all that is seen is colours (`HOT` in fuse.ts). */
private const val HOT = 0.74f
private val NIGHT = Color(0xFF0C0D12)

private val SETTLE: Easing = CubicBezierEasing(0.2f, 0.7f, 0.3f, 1f)
private val AT_ONCE: Easing = CubicBezierEasing(0.16f, 1f, 0.3f, 1f)
private val BREATH: Easing = CubicBezierEasing(0.3f, 0f, 0.6f, 1f)
private val BURST: Easing = CubicBezierEasing(0.1f, 0.7f, 0.3f, 1f)
private val FLUNG: Easing = CubicBezierEasing(0.12f, 0.6f, 0.35f, 1f)
private val FADES: Easing = CubicBezierEasing(0.2f, 0.5f, 0.4f, 1f)

/** The crucible at a width, in dp from its middle: its height, where the pieces lie, and the mould. */
class Rim(width: Float, n: Int) {
    val height: Float
    val tile: Size
    val mould: Size
    val seats: List<Offset>
    private val most: Offset

    init {
        val k = ((width - 280) / 240).coerceIn(0f, 1f)
        fun mix(narrow: Float, wide: Float) = (narrow + (wide - narrow) * k).roundToInt().toFloat()
        // More than ten pieces lie closer, so they are smaller.
        val w = (mix(52f, 90f) * (10f / n.coerceAtLeast(1)).coerceAtMost(1f)).roundToInt().toFloat()
        tile = Size(w, (w * 0.32f).roundToInt() + 4f)
        val rx = (width / 2 - w / 2 - 6).coerceAtMost(226f)
        val ry = mix(96f, 100f)
        height = 2 * ry + tile.height + 28
        mould = Size(mix(122f, 224f), mix(90f, 98f))
        seats = List(n) {
            val a = (it + 0.5f) / n * 2 * PI.toFloat() - PI.toFloat() / 2
            Offset((rx * cos(a)).roundToInt().toFloat(), (ry * sin(a)).roundToInt().toFloat())
        }
        most = Offset(seats.maxOfOrNull { abs(it.x) }?.coerceAtLeast(1f) ?: 1f, seats.maxOfOrNull { abs(it.y) }?.coerceAtLeast(1f) ?: 1f)
    }

    /** Where a piece from [seat] is at [u] (0 to 1) of running together: round the middle and into it, slowly at first. */
    fun drawn(seat: Offset, u: Float, from: Float): Offset {
        val turn = 2.3f * u.pow(1.7f)
        val left = from * (1 - u.pow(2.4f))
        val (x, y) = Offset(seat.x / most.x, seat.y / most.y)
        return Offset(most.x * left * (x * cos(turn) - y * sin(turn)), most.y * left * (x * sin(turn) + y * cos(turn)))
    }

    /**
     * The [c]th of the three drops of colour that the piece [i] melts to, at [v] of its way, each a
     * little behind the one before it (`drop` in fuse.ts). They do not become one point, but one
     * drop that has all of them in it.
     */
    fun drop(i: Int, c: Int, v: Float, from: Float): Drop {
        val lag = c * 0.1f
        val edge = (i * 3 + c) / (seats.size * 3f) * 2 * PI.toFloat()
        fun way(v: Float) = ((v - lag) / (1 - lag)).coerceAtLeast(0f)
        fun at(w: Float): Offset {
            val out = 13 * w * w * w
            return drawn(seats[i], w, from) + Offset(out * cos(edge + w * 3), 0.7f * out * sin(edge + w * 3))
        }
        val w = way(v)
        val going = at(way((v + 0.01f).coerceAtMost(1f))) - at(way((v - 0.01f).coerceAtLeast(0f)))
        return Drop(
            at(w), atan2(going.y, going.x),
            // In a narrow crucible they are smaller, as all in it is.
            (0.42f + 0.5f * sin(PI.toFloat() * (w * 0.86f).coerceAtMost(1f))) * (1 - c * 0.1f) * (0.5f + 0.5f * mould.width / 224),
            // Their colours stay full until they meet; there each gives way to what all of them become.
            0.95f * ((w - 0.08f) / 0.3f).coerceIn(0f, 1f) * (1 - 0.5f * w.pow(8)),
            sin(PI.toFloat() * w.pow(1.4f)).coerceAtLeast(0f),
        )
    }
}

/** A drop of colour on its way, in dp from the middle: where it is and where it goes (radians), its size, how much of it is seen, and how much of a tail it draws. */
class Drop(val at: Offset, val angle: Float, val size: Float, val seen: Float, val tail: Float)

/**
 * How hard it is struck, by the rank of what came of it (`strike` in fuse.ts): how much the
 * crucible is lit in its colour and for how long (milliseconds), its rings and its sparks. Every
 * tier has the whole of it, and each more than the one before it.
 */
class Strike(val light: Float, val long: Float, val rings: Int, val sparks: Int)

private val STRIKES = listOf(Strike(0.66f, 900f, 1, 18), Strike(0.74f, 1150f, 2, 26), Strike(0.84f, 1500f, 3, 36), Strike(0.96f, 2000f, 4, 52))

fun strike(rank: Int): Strike = STRIKES[rank.coerceIn(1, 4) - 1]

/** A piece in the crucible; [size] is a little more than 1 for a moment after it landed, 0 while it flies there. */
@Stable
class Piece(val id: String, val art: Art) {
    internal var size by mutableFloatStateOf(0f)
    internal val melted: List<Color> by lazy { factsOf(art).melted }
}

/** A piece between the shelf and the crucible. */
@Stable
internal class Flight(val art: Art, val from: Rect, val to: Rect, val lands: Boolean) {
    var u by mutableFloatStateOf(0f)
}

/** Being filled, the server asked, running together, struck; and what came of it, seen by now and there to be read and acted on. */
enum class Heat { CHOOSE, ASKING, MELTING, STRUCK, REVEAL }

/** A crucible for [takes] pieces of the tier [rank], as it runs; [CrucibleScene] draws it. [dark] is what the one before it left. */
@Stable
class Crucible(val takes: Int, val rank: Int, dark: Float = 0f) {
    var heat by mutableStateOf(Heat.CHOOSE)
        private set
    val slots = mutableStateListOf<Piece?>().apply { repeat(takes) { add(null) } }
    val pieces: List<Piece> get() = slots.filterNotNull()
    val full: Boolean get() = slots.none { it == null }
    /** What the server said comes of it, from the answer on: its picture is made while the pieces still run. */
    var coming by mutableStateOf<Art?>(null)
        private set

    /** What came of it, from the reveal on. */
    var made by mutableStateOf<Art?>(null)
        private set

    internal val flights = mutableStateListOf<Flight>()
    /** Where it is on the page, and on which density: what flies there has to know. */
    internal var bowl by mutableStateOf(Rect.Zero)
    internal var density = Density(1f)

    /** How far the pieces lean in, 1 where they lie; how far they have run together, and the drop is drawn together after. */
    internal var lean by mutableFloatStateOf(1f)
        private set
    internal var run by mutableFloatStateOf(0f)
        private set
    internal var hush by mutableFloatStateOf(0f)
        private set
    /** Milliseconds since what came of it is shown. */
    internal var shown by mutableFloatStateOf(0f)
        private set
    /** How dark it is over the crucible: while it burns the light is out in every theme, as only there colours add up to light. */
    internal var night by mutableFloatStateOf(dark)
        private set
    /** Somebody wanted to put one more into the full crucible: it shakes its head, by so many dp. */
    internal var shake by mutableFloatStateOf(0f)
        private set
    /** How much is seen of it all: with less motion one picture goes and the other comes. */
    internal var seen by mutableFloatStateOf(1f)
        private set
    /** The mould's jump when a piece lands, and when all are there. */
    internal var jump by mutableFloatStateOf(1f)
        private set
    internal var flicker by mutableIntStateOf(0)
        private set
    internal var sparks: List<Spark> = emptyList()
        private set
    private var skipped = false
    private var still = true

    fun holds(id: String) = slots.any { it?.id == id }

    /** Where the place [i] is on the page. */
    private fun seat(i: Int): Rect = with(density) {
        val rim = Rim(bowl.width / this.density, takes)
        val c = bowl.center + Offset(rim.seats[i].x.dp.toPx(), rim.seats[i].y.dp.toPx())
        val (w, h) = rim.tile.width.dp.toPx() to rim.tile.height.dp.toPx()
        Rect(c.x - w / 2, c.y - h / 2, c.x + w / 2, c.y + h / 2)
    }

    /** Puts a piece into the next free place: at once for whoever counts, and in the picture once it has flown there [from] the shelf. */
    suspend fun put(id: String, art: Art, from: Rect?, calm: Boolean, haptic: HapticFeedback) {
        val i = slots.indexOf(null)
        if (heat != Heat.CHOOSE || i < 0 || holds(id)) return
        val piece = Piece(id, art)
        slots[i] = piece
        haptic.performHapticFeedback(HapticFeedbackType.SegmentTick)
        if (calm) {
            piece.size = 1f
            return
        }
        fly(Flight(art, from ?: below(), seat(i), true))
        if (full) haptic.performHapticFeedback(HapticFeedbackType.Confirm)
        coroutineScope {
            launch { animate(1.12f, 1f, animationSpec = tween(160)) { v, _ -> piece.size = v } }
            if (full && pieces.count { it.size == 0f } == 0) {
                animate(1f, 1.09f, animationSpec = tween(150)) { v, _ -> jump = v }
                animate(1.09f, 1f, animationSpec = tween(370)) { v, _ -> jump = v }
            } else animate(1.03f, 1f, animationSpec = tween(200)) { v, _ -> jump = v }
        }
    }

    /** Takes the piece out of the place [i]; it goes back [to] the shelf. */
    suspend fun take(i: Int, to: Rect?, calm: Boolean, haptic: HapticFeedback) {
        val piece = slots.getOrNull(i)?.takeIf { heat == Heat.CHOOSE } ?: return
        slots[i] = null
        haptic.performHapticFeedback(HapticFeedbackType.SegmentTick)
        if (!calm) fly(Flight(piece.art, seat(i), to ?: below(), false))
    }

    /** Pieces that are no longer ours, or are on the card now, are not to be given up from here. */
    fun keep(there: Set<String>) {
        if (heat == Heat.CHOOSE) for (i in slots.indices) if (slots[i]?.let { it.id !in there } == true) slots[i] = null
    }

    /** From under what is in view: where the shelf goes on. */
    private fun below() = with(density) { Rect(bowl.center.x - 66.dp.toPx(), bowl.bottom + 420.dp.toPx(), bowl.center.x + 66.dp.toPx(), bowl.bottom + 466.dp.toPx()) }

    private suspend fun fly(f: Flight) {
        flights.add(f)
        try {
            animate(0f, 1f, animationSpec = tween(FLIGHT, easing = LinearEasing)) { v, _ -> f.u = v }
        } finally {
            flights.remove(f)
        }
    }

    /** The light goes out, or comes back. */
    suspend fun dim(to: Float, calm: Boolean = false) {
        if (calm) night = to
        else if (night != to) animate(night, to, animationSpec = tween((DIM * abs(to - night)).roundToInt(), easing = SETTLE)) { v, _ -> night = v }
    }

    /** It is full, and somebody wants to put one more in: it says so. */
    suspend fun nudge(calm: Boolean, haptic: HapticFeedback) {
        haptic.performHapticFeedback(HapticFeedbackType.Reject)
        if (calm) return
        for ((to, ms) in listOf(-5f to 65, 4f to 90, 0f to 105)) animate(shake, to, animationSpec = tween(ms)) { v, _ -> shake = v }
    }

    /** The server has been asked: the pieces lean in, and the fire waits with them. Runs until [run] or [back] take its place. */
    suspend fun ask(calm: Boolean) {
        heat = Heat.ASKING
        still = calm
        if (calm) return
        coroutineScope {
            launch { while (true) { delay(180); flicker++ } }
            launch { dim(1f) }
            animate(1f, 1f - LEAN, animationSpec = tween(1400, easing = AT_ONCE)) { v, _ -> lean = v }
        }
    }

    /** It was refused, or nobody answered: every piece goes back to its place. */
    suspend fun back() {
        heat = Heat.CHOOSE
        coroutineScope {
            launch { dim(0f) }
            if (lean < 1f) animate(lean, 1f, animationSpec = tween(240, easing = SETTLE)) { v, _ -> lean = v }
        }
    }

    /** The server's answer: the pieces run together, and [item] is what comes of them. Done when all of it has been seen. */
    suspend fun run(item: Art, calm: Boolean, volume: Float, haptic: HapticFeedback) = coroutineScope {
        still = calm
        skipped = false
        coming = item
        val tier = item.rank
        var sound = launch { if (volume > 0) Sound.play("""{"fused":"run","of":$takes}""", item, !calm, volume) }
        heat = Heat.MELTING
        if (calm) {
            animate(1f, 0f, animationSpec = tween(260)) { v, _ -> seen = v }
            night = 1f
            made = item
            heat = Heat.STRUCK
            haptic.reveal(item.tier)
            launch { delay(260); heat = Heat.REVEAL }
            animate(0f, 1f, animationSpec = tween(520)) { v, _ -> seen = v }
            return@coroutineScope
        }
        // What the answer cut short while it was waited for.
        launch { dim(1f) }
        val start = withFrameNanos { it }
        var felt = 0
        while (!skipped) {
            val t = withFrameNanos { (it - start) / 1e9 }
            if (t >= tier.melt + tier.hush) break
            run = (t / tier.melt).toFloat().coerceAtMost(1f)
            hush = ((t - tier.melt) / tier.hush).toFloat().coerceIn(0f, 1f)
            // Each piece is felt as it goes in, closer and closer (the times `fuse_sound` gives them).
            while (felt < takes && t >= 0.06 + (tier.melt - 0.2) * (felt / takes.toDouble()).pow(0.72)) {
                felt++
                haptic.performHapticFeedback(HapticFeedbackType.SegmentFrequentTick)
            }
        }
        if (skipped) {
            sound.cancel()
            sound = launch { if (volume > 0) Sound.play("""{"fused":"run","of":$takes}""", item, false, volume) }
        }
        sparks = thrownSparks(item.tier)
        shown = 0f
        made = item
        heat = Heat.STRUCK
        haptic.reveal(item.tier)
        val since = withFrameNanos { it }
        val hard = strike(item.tier)
        val long = maxOf(settles(item.tier, sparks), 820f + hard.rings * 250, 760f + item.tier * 130, maxOf(hard.long, stand(item.tier) + 340))
        while (shown < long) {
            shown = withFrameNanos { (it - since) / 1e6f }
            if (shown >= stand(item.tier)) heat = Heat.REVEAL
        }
    }

    /** Straight to what came of it. Not in the first moment: the second tap of a double one means nothing. */
    fun skip() {
        if (heat == Heat.MELTING && run * Tiers[rank + 1].melt > 0.4) skipped = true
        // Struck already: only what is said round it is still waited for.
        if (heat == Heat.STRUCK && shown > 400) heat = Heat.REVEAL
    }

    internal val calm: Boolean get() = still
}

/** How long what was struck stands where the drop was, before it makes room for its words, in milliseconds. */
private fun stand(rank: Int) = 560f + rank * 90

/** A value over the whole of [long] milliseconds, from [late] on. */
private fun part(ms: Float, long: Float, late: Float = 0f) = ((ms - late) / long).coerceIn(0f, 1f)

/** What lies in the crucible and what flies there, as the shelf has painted it. */
private fun DrawScope.tile(art: Art, at: Rect, alpha: Float = 1f) {
    if (alpha <= 0) return
    val foot = 4.dp.toPx().coerceAtMost(at.height / 2)
    val picture = Size(at.width, (at.height - foot).coerceAtLeast(1f))
    val made = small(art, this)?.let(Skins::get)
    clipPath(Path().apply { addRoundRect(RoundRect(at, CornerRadius(RadiusXs.toPx()))) }) {
        if (made != null) drawImage(made, dstOffset = IntOffset(at.left.roundToInt(), at.top.roundToInt()), dstSize = IntSize(picture.width.roundToInt(), picture.height.roundToInt() + 1), alpha = alpha)
        drawRect(art.rank.colour, Offset(at.left, at.top + picture.height), Size(at.width, foot), alpha)
    }
}

/** One size for every place and flight, so that one picture serves them all. */
private fun small(art: Art, density: Density) = with(density) { Skins.wanted(art, IntSize(90.dp.roundToPx(), 29.dp.roundToPx()), foil = true, small = true) }

/** The pieces between the shelf and the crucible: laid over the whole page, whose [origin] in the window is given. */
internal fun DrawScope.flights(crucible: Crucible, origin: Offset) {
    for (f in crucible.flights) {
        val k = if (f.u < 0.45f) 0.58f * BREATH.transform(f.u / 0.45f) else 0.58f + 0.42f * SETTLE.transform((f.u - 0.45f) / 0.55f)
        val lift = 14.dp.toPx() * sin(PI.toFloat() * f.u)
        val at = lerp(f.from, f.to, k).translate(-origin.x, -origin.y - lift)
        tile(f.art, at, if (f.lands) 1f else 1 - part(f.u, 0.4f, 0.6f))
    }
}

/** A drop of colour: soft at its edge, [size] times its own. */
private fun DrawScope.drop(colour: Color, core: Float, at: Offset, size: Float, alpha: Float) {
    val r = DROP / 2 * size * density
    if (r <= 0.5f || alpha <= 0) return
    drawCircle(Brush.radialGradient(0f to colour, core to colour, 1f to colour.copy(alpha = 0f), center = at, radius = r), r, at, alpha)
}

/**
 * A drop that glows, a small hot core and its light round it; and the tail behind the first of a
 * piece. They lie over one another and do not add up: added, ten times three colours are white
 * long before they meet, and it is the colours of one's own pieces that are to be seen.
 */
private fun DrawScope.glow(colour: Color, d: Drop, at: Offset, size: Float, tail: Boolean) {
    if (d.seen <= 0) return
    val r = DROP / 2 * size * density
    if (tail && d.tail > 0.02f) withTransform({
        translate(at.x, at.y)
        rotate(d.angle * 180 / PI.toFloat(), Offset.Zero)
        scale(96f / 18f * d.tail, 1f, Offset.Zero)
    }) {
        val h = 18 * size * density
        drawRect(
            Brush.radialGradient(0f to colour, 0.45f to colour.copy(alpha = 0.3f), 1f to colour.copy(alpha = 0f), center = Offset.Zero, radius = h.coerceAtLeast(0.5f)),
            Offset(-h, -h), Size(h, 2 * h), d.seen * d.tail,
        )
    }
    if (r > 0.5f) drawCircle(
        Brush.radialGradient(
            0f to lerp(colour, Color.White, 0.55f), 0.06f to lerp(colour, Color.White, 0.55f), 0.16f to colour,
            0.33f to colour.copy(alpha = 0.52f), 0.62f to colour.copy(alpha = 0.15f), 1f to colour.copy(alpha = 0f), center = at, radius = r,
        ),
        r, at, d.seen,
    )
}

/** Spark [i] of [n] that fly out of the strike (`spark` in fuse.ts), [u] of its way, from the middle [at] of a picture [wide] pixels wide. */
private fun DrawScope.spark(i: Int, n: Int, ms: Float, rank: Int, colour: Color, at: Offset, wide: Float) {
    val (a, b) = (i * 0.618034f) % 1 to (i * 0.754878f) % 1
    val u = part(ms, (760f + rank * 130) * (0.65f + 0.35f * a))
    if (u >= 1) return
    val angle = (i + 1.8f * a) / n * 2 * PI.toFloat()
    // From the edge of the picture, which is wider than high.
    val edge = 1 / hypot(cos(angle) / 164, sin(angle) / 62)
    val (near, far) = edge * (0.6f + 0.4f * a) to edge * (1.25f + 0.75f * b) + 40
    val k = FLUNG.transform(u)
    val from = near + (far - near) * k
    val long = 44 * (0.5f + 0.7f * b) * (0.6f - 0.3f * k)
    val seen = 1 - part(k, 0.5f, 0.5f)
    fun point(way: Float) = at + Offset(cos(angle), sin(angle)) * (way * wide / 300)
    drawLine(colour, point(from), point(from + long), 4.dp.toPx(), StrokeCap.Round, alpha = 0.8f * seen)
    drawLine(Color.White, point(from + 0.55f * long), point(from + long), 3.dp.toPx(), StrokeCap.Round, alpha = seen)
}

/**
 * The crucible as it is now. A piece in it is taken out by a press ([onTake]); [said] is what is
 * said of one. [about] is what is written under what came of it.
 */
@Composable
fun CrucibleScene(crucible: Crucible, modifier: Modifier = Modifier, said: (Piece) -> String, onTake: (Int) -> Unit, onEmpty: FocusRequester? = null, about: @Composable ColumnScope.(Art) -> Unit) {
    val density = LocalDensity.current
    val l = look
    val shape = RoundedCornerShape(RadiusS)
    val made = crucible.made?.takeIf { crucible.heat == Heat.STRUCK || crucible.heat == Heat.REVEAL }
    LaunchedEffect(crucible.pieces.map { it.art }) { crucible.pieces.forEach { p -> small(p.art, density)?.let { Skins.paint(it) } } }
    BoxWithConstraints(
        modifier.testTag("crucible").fillMaxWidth().clip(shape).background(look.surfaceRail).drawBehind {
            val dark = crucible.night
            if (dark <= 0) return@drawBehind
            // Tinted a little by what will come of it.
            val to = Tiers[crucible.made?.tier ?: (crucible.rank + 1)].colour
            val r = size.height / 2
            drawRect(lerp(NIGHT, to, 0.07f), alpha = dark)
            scale(size.width / size.height, 1f, center) { drawCircle(Brush.radialGradient(listOf(lerp(NIGHT, to, 0.2f), lerp(NIGHT, to, 0.07f)), center, r), r, center, dark) }
        }
            .onGloballyPositioned { crucible.bowl = it.boundsInRoot(); crucible.density = density }
            // A tap on the picture goes past it, as the button under it does, which is the way for a screen reader.
            .pointerInput(crucible) { detectTapGestures { crucible.skip() } }
            .graphicsLayer { alpha = crucible.seen },
        Alignment.Center,
    ) {
        val rim = remember(maxWidth, crucible.takes) { Rim(maxWidth.value, crucible.takes) }
        if (made != null) {
            // What is written there is light, in every theme.
            val lit = remember(l) { Look(l.palette.copy(text = Color.White, text2 = Color.White.copy(alpha = 0.86f), text3 = Color.White.copy(alpha = 0.86f))) }
            CompositionLocalProvider(LocalLook provides lit) { Made(crucible, made, rim.height.dp, about) }
            return@BoxWithConstraints
        }
        crucible.coming?.let { BandAhead(it, Modifier.padding(horizontal = S4).then(PrizeSize).padding(PRIZE_RIM)) }
        Melting(crucible, rim, Modifier.fillMaxWidth().height(rim.height.dp))
        if (crucible.heat == Heat.CHOOSE) Box(Modifier.size(maxWidth, rim.height.dp)) {
            val keys = remember(crucible) { List(crucible.takes) { FocusRequester() } }
            var on by remember(crucible) { mutableIntStateOf(-1) }
            // Each by its place: one that goes does not hand the others' places, and the focus, on.
            crucible.slots.forEachIndexed { i, piece -> if (piece != null) key(i) {
                // Whoever took it out by the keys goes on from the next piece, and from the last to what [onEmpty] names.
                val take = {
                    if (on == i) (1 until crucible.takes).map { (i + it) % crucible.takes }.firstOrNull { crucible.slots[it] != null }
                        .let { next -> runCatching { (if (next != null) keys[next] else onEmpty)?.requestFocus() } }
                    onTake(i)
                }
                val (w, h) = (rim.tile.width + 4).dp to Touch
                Box(
                    Modifier.offset(this@BoxWithConstraints.maxWidth / 2 + rim.seats[i].x.dp - w / 2, rim.height.dp / 2 + rim.seats[i].y.dp - h / 2)
                        .size(w, h).focusRequester(keys[i]).onFocusChanged { if (it.isFocused) on = i else if (on == i) on = -1 }
                        .press(take, pressed = Color.Transparent, label = t("cases.fuse.takeOut", "item" to said(piece))),
                )
            } }
        }
    }
}

/** The places, the mould and the pieces, all drawn in one place: nothing is composed while they move. */
@Composable
private fun Melting(crucible: Crucible, rim: Rim, modifier: Modifier) {
    val to = Tiers[crucible.rank + 1].colour
    val l = look
    val letters = rememberTextMeasurer(16)
    val words = t("cases.fuse.count", "count" to crucible.pieces.size, "n" to crucible.takes)
    // A picture and not writing: it is as large as its mould, whatever size the writing has.
    val size = with(LocalDensity.current) { 13.dp.toSp() }
    Spacer(modifier.clearAndSetSemantics { }.drawWithCache {
        val ink = Mono.copy(fontSize = size, lineHeight = 1.em)
        val count = letters.measure(words, Small.copy(color = if (crucible.full) l.text else l.text2, fontSize = size))
        val round = CornerRadius(RadiusS.toPx())
        fun at(p: Offset) = Offset(this.size.width / 2 + p.x.dp.toPx(), this.size.height / 2 + p.y.dp.toPx())
        fun box(p: Offset, k: Float): Rect {
            val (w, h) = rim.tile.width.dp.toPx() * k to rim.tile.height.dp.toPx() * k
            return Rect(at(p) - Offset(w / 2, h / 2), Size(w, h))
        }
        onDrawBehind {
            val filled = crucible.slots.count { it != null && it.size > 0 }
            val n = crucible.takes
            val warm = (filled / n.toFloat()).pow(1.4f)
            val melting = crucible.heat == Heat.MELTING && !crucible.calm
            val run = if (melting) crucible.run else 0f
            // The glow, wider than the mould, and the mould's edge: the clearer the more is in it.
            val mould = Size(rim.mould.width.dp.toPx(), rim.mould.height.dp.toPx())
            scale(1.56f * mould.width / (1.92f * mould.height), 1f, center) {
                val r = 0.96f * mould.height
                drawCircle(Brush.radialGradient(listOf(to.copy(alpha = 0.62f * (0.12f + 0.88f * warm)), to.copy(alpha = 0f)), center, r), r, center)
            }
            // What is written on it is light once it is dark.
            val dark = crucible.night > 0.4f
            translate(crucible.shake.dp.toPx()) { scale(crucible.jump * (1 - 0.06f * run * run), center) {
                val edge = 0.1f + 0.9f * warm
                val corner = center - Offset(mould.width / 2, mould.height / 2)
                drawRoundRect(to.copy(alpha = 0.22f * edge), corner, mould, round, Stroke(8.dp.toPx()))
                drawRoundRect(to.copy(alpha = edge), corner, mould, round, Stroke(2.dp.toPx()))
                if (!melting) {
                    val fire = letters.measure(firePicture(filled * 2 > n, filled, filled + crucible.flicker), ink.copy(color = if (dark) Color.White else if (filled > 0) l.text else l.text3))
                    val top = center.y - (fire.size.height + count.size.height) / 2
                    drawText(fire, topLeft = Offset(center.x - fire.size.width / 2, top))
                    drawText(count, if (dark) Color.White else Color.Unspecified, Offset(center.x - count.size.width / 2, top + fire.size.height))
                }
            } }
            if (crucible.heat == Heat.CHOOSE) for (seat in rim.seats) box(seat, 1f).let { drawRoundRect(l.fillHover, it.topLeft, it.size, CornerRadius(RadiusXs.toPx()), alpha = 0.8f) }
            if (!melting) {
                crucible.slots.forEachIndexed { i, p -> if (p != null && p.size > 0) tile(p.art, box(rim.seats[i] * crucible.lean, p.size)) }
                return@onDrawBehind
            }
            // Running together: each on its way, one after another by the clock, and what it melts to behind it.
            val pull = 1 - 0.28f * BREATH.transform(crucible.hush)
            for (after in listOf(false, true)) crucible.slots.forEachIndexed { i, p ->
                if (p == null) return@forEachIndexed
                val late = i / n.toFloat() * 0.2f
                val v = ((run - late) / (1 - late)).coerceIn(0f, 1f)
                if (!after) return@forEachIndexed tile(p.art, box(rim.drawn(rim.seats[i], v, crucible.lean), 1 - 0.55f * v), 1 - part(v, 0.35f, 0.4f))
                p.melted.forEachIndexed { c, colour ->
                    val d = rim.drop(i, c, v, crucible.lean)
                    glow(colour, d, at(d.at * pull), d.size * pull, tail = c == 0)
                }
            }
            // White hot where all of them meet.
            val core = part(run, 1 - HOT, HOT)
            glow(Color.White, Drop(Offset.Zero, 0f, 0f, core, 0f), center, (0.32f + 0.7f * core) * pull, tail = false)
        }
    })
}

/** What came of it: struck in the middle, where the drop was, and then it makes room for what is said of it. */
@Composable
private fun Made(crucible: Crucible, made: Art, least: Dp, about: @Composable ColumnScope.(Art) -> Unit) {
    val colour = made.rank.colour
    val rank = made.tier
    val calm = crucible.calm
    fun up() = if (calm) 1f else SETTLE.transform(part(crucible.shown, 340f, stand(rank)))
    var words by remember { mutableIntStateOf(0) }
    Box(Modifier.fillMaxWidth().heightIn(min = least), Alignment.Center) {
        val hard = strike(rank)
        Box(
            // What came of it is what lights the crucible from then on, and it stands still: round
            // the piece, on the ground under it and on the walls. It is what the strike leaves.
            Modifier.matchParentSize().drawBehind {
                val seen = if (calm) 1f else part(crucible.shown, 700f)
                if (seen <= 0) return@drawBehind
                fun light(at: Offset, rx: Float, ry: Float, share: Float) = scale(rx / ry, 1f, at) {
                    drawCircle(Brush.radialGradient(listOf(colour.copy(alpha = share), colour.copy(alpha = 0f)), at, ry), ry, at, seen)
                }
                light(Offset(center.x, 0.3f * size.height), 0.64f * size.width, 0.66f * size.height, 0.32f)
                light(Offset(center.x, size.height), 0.58f * size.width, 0.2f * size.height, 0.46f)
                val (deep, wall) = 26.dp.toPx() to listOf(colour.copy(alpha = 0.22f), colour.copy(alpha = 0.07f), colour.copy(alpha = 0f))
                drawRect(Brush.verticalGradient(wall, 0f, deep), size = Size(size.width, deep), alpha = seen)
                drawRect(Brush.verticalGradient(wall, size.height, size.height - deep), Offset(0f, size.height - deep), Size(size.width, deep), seen)
                drawRect(Brush.horizontalGradient(wall, 0f, deep), size = Size(deep, size.height), alpha = seen)
                drawRect(Brush.horizontalGradient(wall, size.width, size.width - deep), Offset(size.width - deep, 0f), Size(deep, size.height), seen)
                drawRoundRect(colour, cornerRadius = CornerRadius(RadiusS.toPx()), style = Stroke(4.dp.toPx()), alpha = 0.34f * seen)
            },
        )
        if (!calm) Box(
            // The whole crucible is lit in the colour of what came of it: once, and it only fades from there.
            Modifier.matchParentSize().drawBehind {
                val ms = crucible.shown
                val seen = hard.light * if (ms < 70) ms / 70 else 1 - FADES.transform(part(ms, hard.long - 70, 70f))
                if (seen <= 0) return@drawBehind
                drawRect(colour, alpha = 0.78f * seen)
                val r = size.height / 2
                scale(size.width / size.height, 1f, center) {
                    drawCircle(Brush.radialGradient(0f to lerp(colour, Color.White, 0.3f), 0.45f to colour, 1f to colour.copy(alpha = 0f), center = center, radius = r), r, center, seen)
                }
            },
        )
        Column(Modifier.fillMaxWidth().padding(horizontal = S4, vertical = S4), horizontalAlignment = Alignment.CenterHorizontally) {
            Box(
                Modifier.graphicsLayer { translationY = (1 - up()) * words / 2f }.drawBehind {
                    if (calm) return@drawBehind
                    val ms = crucible.shown
                    val flash = part(ms, 520f + rank * 130)
                    if (flash < 1) {
                        val k = BURST.transform(flash)
                        val grown = 0.9f + (1.7f + 1.1f * rank) * k
                        scale(size.width / size.height * grown, grown, center) {
                            val r = size.height / 2
                            drawCircle(Brush.radialGradient(0f to Color.White, 0.32f to colour, 0.6f to colour.copy(alpha = 0.4f), 1f to colour.copy(alpha = 0f), center = center, radius = r), r, center, 1 - k)
                        }
                    }
                    for (i in 0 until hard.rings) {
                        val u = part(ms, 820f + i * 120, i * 130f)
                        if (u <= 0 || u >= 1) continue
                        val k = BURST.transform(u)
                        val grown = size * (0.75f + (1.35f + 0.2f * i) * k)
                        val seen = 1 - part(k, 0.7f, 0.3f)
                        for ((wide, share) in listOf(16.dp to 0.12f, 9.dp to 0.2f, 4.dp to 1f)) {
                            drawRoundRect(colour, center - Offset(grown.width / 2, grown.height / 2), grown, CornerRadius(RadiusS.toPx()), Stroke(wide.toPx()), share * seen)
                        }
                    }
                    for (i in 0 until hard.sparks) spark(i, hard.sparks, ms, rank, colour, center, size.width)
                },
                Alignment.Center,
            ) {
                Prize(made, { if (calm) 10_000f else crucible.shown }, crucible.sparks)
                // The drop itself, for the moment in which it is struck.
                if (!calm) Spacer(Modifier.matchParentSize().drawBehind {
                    val u = part(crucible.shown, 320f)
                    drop(Color.White, 0.22f, center, 0.5f + 1.9f * FastOutSlowInEasing.transform(u), if (u < 0.3f) 1 - u / 3 else 0.9f * (1 - u) / 0.7f)
                })
            }
            Column(
                Modifier.onGloballyPositioned { words = it.size.height }.padding(top = S3).graphicsLayer { alpha = up() }.drawBehind {
                    // What the piece shines on is dimmed where something is written.
                    val r = size.height / 2 + 6.dp.toPx()
                    scale((size.width / 2 + 24.dp.toPx()) / r, 1f, center) {
                        drawCircle(Brush.radialGradient(0f to NIGHT.copy(alpha = 0.62f), 0.55f to NIGHT.copy(alpha = 0.62f), 1f to NIGHT.copy(alpha = 0f), center = center, radius = r), r, center)
                    }
                },
                horizontalAlignment = Alignment.CenterHorizontally,
            ) { about(made) }
        }
    }
}
