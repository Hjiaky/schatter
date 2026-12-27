package de.schatter.android.ui.cards

import android.graphics.BlurMaskFilter
import android.media.AudioAttributes
import android.media.AudioFormat
import android.media.AudioTrack
import android.os.Build
import android.util.Log
import androidx.compose.animation.core.CubicBezierEasing
import androidx.compose.animation.core.EaseOut
import androidx.compose.foundation.background
import androidx.compose.foundation.border
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.ColumnScope
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.aspectRatio
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.widthIn
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.runtime.Composable
import androidx.compose.runtime.Stable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableFloatStateOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.setValue
import androidx.compose.runtime.withFrameNanos
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.draw.drawWithCache
import androidx.compose.ui.geometry.CornerRadius
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.geometry.Rect
import androidx.compose.ui.geometry.RoundRect
import androidx.compose.ui.geometry.Size
import androidx.compose.ui.graphics.BlendMode
import androidx.compose.ui.graphics.Brush
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.CompositingStrategy
import androidx.compose.ui.graphics.Paint
import androidx.compose.ui.graphics.Path
import androidx.compose.ui.graphics.TransformOrigin
import androidx.compose.ui.graphics.drawscope.clipPath
import androidx.compose.ui.graphics.drawscope.drawIntoCanvas
import androidx.compose.ui.graphics.drawscope.translate
import androidx.compose.ui.graphics.graphicsLayer
import androidx.compose.ui.graphics.Shadow
import androidx.compose.ui.hapticfeedback.HapticFeedback
import androidx.compose.ui.hapticfeedback.HapticFeedbackType
import androidx.compose.ui.semantics.clearAndSetSemantics
import androidx.compose.ui.text.drawText
import androidx.compose.ui.text.rememberTextMeasurer
import androidx.compose.ui.unit.Density
import androidx.compose.ui.unit.IntOffset
import androidx.compose.ui.unit.IntSize
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.em
import de.schatter.android.core.NativeDoor
import de.schatter.android.core.WireJson
import de.schatter.android.ui.parts.Say
import de.schatter.android.ui.theme.*
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.coroutineScope
import kotlinx.coroutines.delay
import kotlinx.coroutines.launch
import kotlinx.coroutines.withContext
import kotlinx.serialization.Serializable
import kotlin.math.floor
import kotlin.math.pow
import kotlin.random.Random

// Opening a case (client/src/components/CaseOpening.svelte): the latch, the strip running past the
// mark, the held breath, and what was in it. It shows a result and decides none: it is handed the
// item the server said was in the case, and nothing moves before that. The other tiles are thrown
// by the published odds and mean nothing. When what happens, and how it sounds, is worked out in
// Rust by the native client's unbox.rs.

/** A strip thrown before the answer is there, so that its pictures can be made meanwhile (android/rust/src/skin.rs, `throw`). */
@Serializable
class Reel(val lead: List<Art>, val tiles: List<Art>, val travel: Double) {
    companion object {
        fun thrown(): Reel = WireJson.decodeFromString(NativeDoor.ask("reel") ?: error("no reel"))
    }

    fun plan(won: Art): Plan =
        WireJson.decodeFromString(NativeDoor.ask("plan", WireJson.encodeToString(this), WireJson.encodeToString(won)) ?: error("no plan"))
}

/** When a tile's edge passes the mark, in seconds from the start of the roll, and that tile's tier. */
@Serializable
class Tick(val at: Double, val tier: Int)

/** The course of an opening; times in seconds, [travel] in widths of a tile. */
@Serializable
class Plan(val tiles: List<Art>, val won: Int, val travel: Double, val ticks: List<Tick>, val jolt: Double, val roll: Double, val hold: Double) {
    /** How far along the strip is, in tiles, [t] seconds into the roll: fast, then long in coming to rest. */
    fun along(t: Double): Double = travel * (1 - (1 - (t / roll).coerceIn(0.0, 1.0)).pow(4))
}

enum class Phase { IDLE, OPENING, ROLLING, REVEAL }

/** A letter that rises from what was won and goes; a shower of them for the rarest. */
internal class Spark(val x: Float, val sign: String, val rise: Float, val wait: Float)

/** A tile and the gap after it. */
private val TILE_W = 150.dp
private val TILE_H = 52.dp
private val PITCH = TILE_W + S2
private val SPARKS = listOf(0, 6, 12, 22, 36)
/** From here on the strip is slow enough for a tile to be looked at: before it, small pictures do. */
private const val LOOKED_AT = 10

/** An opening as it runs; [Scene] draws it. */
@Stable
class Opening {
    var phase by mutableStateOf(Phase.IDLE)
        private set
    /** What was in the case opened last, from the reveal on. */
    var won by mutableStateOf<Art?>(null)
        private set
    /** Whether the case shakes, the strip runs or the breath is held. */
    val runs: Boolean get() = phase == Phase.OPENING || phase == Phase.ROLLING

    internal var strip: List<Art> = emptyList()
        private set
    internal var lead = 0
        private set
    /** How far the latch is, 0 to 1. */
    internal var latch by mutableFloatStateOf(0f)
        private set
    /** How far the strip has come, in tiles, and seconds since the last one passed the mark. */
    internal var along by mutableFloatStateOf(0f)
        private set
    internal var passed by mutableFloatStateOf(1f)
        private set
    /** Milliseconds since what was in it is shown. */
    internal var shown by mutableFloatStateOf(0f)
        private set
    internal var sparks: List<Spark> = emptyList()
        private set

    fun reset() {
        phase = Phase.IDLE
        won = null
        strip = emptyList()
        sparks = emptyList()
    }

    /** Makes the pictures of [reel], while the server answers and the case shakes: small ones of all, large ones of the last. */
    suspend fun prepare(reel: Reel, density: Density) = coroutineScope {
        val tiles = reel.lead + reel.tiles
        for (w in tiles.mapNotNull { flying(it, density) } + tiles.takeLast(LOOKED_AT + 5).mapNotNull { large(it, density) }) launch { Skins.paint(w) }
    }

    /**
     * Shows the opening of a case that held [item], with [reel] around it. Done when all of it has
     * been seen. With [calm] what was in it is there at once, and nothing moves.
     */
    suspend fun run(item: Art, reel: Reel, calm: Boolean, density: Density, volume: Float, haptic: HapticFeedback) = coroutineScope {
        reset()
        val rank = item.tier
        if (volume > 0) launch { Sound.play(reel, item, !calm, volume) }
        if (calm) {
            won = item
            phase = Phase.REVEAL
            haptic.reveal(rank)
            return@coroutineScope
        }
        val plan = reel.plan(item)
        launch { large(item, density)?.let { Skins.paint(it) } }
        lead = reel.lead.size
        strip = reel.lead + plan.tiles
        latch = 0f
        along = 0f
        passed = 1f
        phase = Phase.OPENING

        val start = withFrameNanos { it }
        var last = 0
        var felt = -1.0
        var tick = -1.0
        while (true) {
            val t = withFrameNanos { (it - start) / 1e9 }
            val rolled = t - plan.jolt
            if (rolled < 0) {
                latch = (t / plan.jolt).toFloat()
                continue
            }
            if (rolled >= plan.roll + plan.hold) break
            phase = Phase.ROLLING
            along = plan.along(rolled).toFloat()
            val edge = floor(along).toInt()
            if (edge > last) {
                last = edge
                tick = rolled
                // At first they come faster than a finger can tell apart, or a phone can knock.
                if (rolled - felt >= 0.045) {
                    haptic.performHapticFeedback(if (rolled - felt < 0.15) HapticFeedbackType.SegmentFrequentTick else HapticFeedbackType.SegmentTick)
                    felt = rolled
                }
            }
            passed = if (tick < 0) 1f else (rolled - tick).toFloat()
        }

        sparks = thrownSparks(rank)
        shown = 0f
        won = item
        phase = Phase.REVEAL
        haptic.reveal(rank)
        val since = withFrameNanos { it }
        val long = settles(rank, sparks)
        while (shown < long) shown = withFrameNanos { (it - since) / 1e6f }
    }
}

/** None for the commonest, a shower for the rarest. */
internal fun thrownSparks(rank: Int): List<Spark> = List(SPARKS[rank]) {
    Spark(Random.nextFloat(), "'.*+"[Random.nextInt(4)].toString(), 50 + Random.nextFloat() * 110, Random.nextFloat() * (300 + rank * 250))
}

/** Milliseconds from the reveal until the picture and its sparks stand still. */
internal fun settles(rank: Int, sparks: List<Spark>): Float = maxOf(420f + rank * 60, sparks.maxOfOrNull { it.wait + RISE } ?: 0f)

/** What was in it is felt too, and the rarer the heavier. */
internal fun HapticFeedback.reveal(rank: Int) = performHapticFeedback(if (rank >= 2) HapticFeedbackType.LongPress else HapticFeedbackType.Confirm)

private const val RISE = 1400f

private fun large(art: Art, density: Density) = with(density) { Skins.wanted(art, IntSize(TILE_W.roundToPx(), TILE_H.roundToPx()), foil = true, small = true) }
private fun flying(art: Art, density: Density) = with(density) { Skins.wanted(art, IntSize(TILE_W.roundToPx() / 4, TILE_H.roundToPx() / 4), foil = true, small = true) }

private val CLOSED = listOf("  ___________ ", " /__________/|", " |          ||", " |    ??    ||", " |__________|/").joinToString("\n")
private val OPEN = listOf(" \\__________\\ ", "  ___________ ", " /  .    .  /|", " |    ..    ||", " |__________|/").joinToString("\n")

/** A value along keyframes at [offsets], [u] from 0 to 1. */
internal fun keyed(u: Float, offsets: FloatArray, values: FloatArray): Float {
    for (i in 1 until offsets.size) if (u <= offsets[i]) {
        return values[i - 1] + (values[i] - values[i - 1]) * (u - offsets[i - 1]) / (offsets[i] - offsets[i - 1])
    }
    return values.last()
}
private val JOLT_AT = floatArrayOf(0f, 0.1f, 0.22f, 0.36f, 0.5f, 0.72f, 0.86f, 1f)
private val JOLT_X = floatArrayOf(0f, -3f, 3f, -2f, 0f, 0f, 0f, 0f)
private val JOLT_Y = floatArrayOf(0f, 0f, 0f, 0f, 0f, 4f, -8f, 0f)
private val JOLT_TURN = floatArrayOf(0f, -2f, 2f, -1f, 0f, 0f, 0f, 0f)
private val JOLT_WIDE = floatArrayOf(1f, 1f, 1f, 1f, 1f, 1.04f, 0.98f, 1f)
private val JOLT_TALL = floatArrayOf(1f, 1f, 1f, 1f, 1f, 0.94f, 1.05f, 1f)

/** The stage an [opening] runs on; [about] is what is written under what was in the case. */
@Composable
fun Scene(opening: Opening, modifier: Modifier = Modifier, about: @Composable ColumnScope.(Art) -> Unit) {
    val won = opening.won
    Box(
        modifier.fillMaxWidth().clip(RoundedCornerShape(RadiusS)).background(look.surfaceRail).heightIn(min = 200.dp),
        Alignment.Center,
    ) {
        when {
            opening.phase == Phase.ROLLING -> Strip(opening)
            won != null -> Column(
                Modifier.fillMaxWidth().padding(horizontal = S5, vertical = S5),
                Arrangement.spacedBy(S2), Alignment.CenterHorizontally,
            ) {
                Prize(won, { opening.shown }, opening.sparks)
                Spacer(Modifier.height(S2))
                about(won)
            }
            // Letters that stand under one another: their lines are closer than those of a text.
            else -> Say(
                if (opening.phase == Phase.OPENING) OPEN else CLOSED,
                Modifier.clearAndSetSemantics { }.graphicsLayer {
                    if (opening.phase != Phase.OPENING) return@graphicsLayer
                    val u = EaseOut.transform(opening.latch.coerceIn(0f, 1f))
                    translationX = keyed(u, JOLT_AT, JOLT_X) * density
                    translationY = keyed(u, JOLT_AT, JOLT_Y) * density
                    rotationZ = keyed(u, JOLT_AT, JOLT_TURN)
                    scaleX = keyed(u, JOLT_AT, JOLT_WIDE)
                    scaleY = keyed(u, JOLT_AT, JOLT_TALL)
                },
                Mono.copy(lineHeight = 1.15.em), look.text2,
            )
        }
    }
}

/** The strip running past the mark. All of it is drawn in one place, and nothing is composed while it runs. */
@Composable
private fun Strip(opening: Opening) {
    val ground = look.fill
    val mark = look.text
    Box(Modifier.fillMaxWidth().height(TILE_H + S1 + S2).clearAndSetSemantics { }) {
        Spacer(Modifier.fillMaxSize().graphicsLayer(compositingStrategy = CompositingStrategy.Offscreen).drawWithCache {
            val (w, h) = size
            val tile = Size(TILE_W.toPx(), (TILE_H + S1).toPx())
            val picture = IntSize(TILE_W.roundToPx(), TILE_H.roundToPx())
            val pitch = PITCH.toPx()
            val top = (h - tile.height) / 2
            val round = Path().apply { addRoundRect(RoundRect(Rect(Offset.Zero, tile), CornerRadius(RadiusXs.toPx()))) }
            // Both ends of it fade.
            val fade = Brush.horizontalGradient(0f to Color.Transparent, 0.14f to Color.Black, 0.86f to Color.Black, 1f to Color.Transparent)
            val pictures = opening.strip.map { large(it, this) to flying(it, this) }
            onDrawBehind {
                val from = w / 2 - (opening.along + opening.lead) * pitch
                for (i in opening.strip.indices) {
                    val x = from + i * pitch
                    if (x > w || x + tile.width < 0) continue
                    val (large, small) = pictures[i]
                    val made = large?.let(Skins::get) ?: small?.let(Skins::get)
                    translate(x, top) {
                        clipPath(round) {
                            drawRect(ground, size = tile)
                            if (made != null) drawImage(made, dstOffset = IntOffset.Zero, dstSize = picture)
                            drawRect(opening.strip[i].rank.colour, Offset(0f, picture.height.toFloat()), Size(tile.width, tile.height - picture.height))
                        }
                    }
                }
                drawRect(fade, blendMode = BlendMode.DstIn)
            }
        })
        Spacer(Modifier.align(Alignment.Center).drawWithCache {
            val thick = 2.dp.toPx()
            val high = (TILE_H + S1 + S2).toPx()
            onDrawBehind {
                // A quarter taller as a tile's edge passes, and back within 90 ms.
                val tall = high * (1.25f - 0.25f * EaseOut.transform((opening.passed / 0.09f).coerceIn(0f, 1f)))
                drawRoundRect(mark, Offset(-thick / 2, -tall / 2), Size(thick, tall), CornerRadius(thick / 2))
            }
        })
    }
}

private val COMES = CubicBezierEasing(0.2f, 0.9f, 0.3f, 1f)

/** The place of a [Prize], and the ring round its picture. */
internal val PrizeSize = Modifier.widthIn(max = 300.dp).fillMaxWidth().aspectRatio(300f / 96)
internal val PRIZE_RIM = 2.dp

/** What was in the case, with its tier's colour as a ring and a glow around it: the rarer, the wider. */
@Composable
internal fun Prize(won: Art, shown: () -> Float, sparks: List<Spark>) {
    val colour = won.rank.colour
    val shape = RoundedCornerShape(RadiusS)
    val calm = LocalCalm.current
    val ink = look.text
    val letters = rememberTextMeasurer(4)
    Box(
        PrizeSize
            .drawWithCache {
                val signs = sparks.map { it.sign }.distinct().associateWith {
                    letters.measure(it, Mono.copy(color = ink, shadow = Shadow(colour, blurRadius = 6.dp.toPx())))
                }
                onDrawWithContent {
                    drawContent()
                    for (s in sparks) {
                        val u = ((shown() - s.wait) / RISE)
                        if (u !in 0f..1f) continue
                        val k = EaseOut.transform(u)
                        val seen = if (k < 0.2f) k / 0.2f else 1 - (k - 0.2f) / 0.8f
                        drawText(signs.getValue(s.sign), topLeft = Offset(s.x * size.width, -s.rise.dp.toPx() * k), alpha = seen)
                    }
                }
            }
            .graphicsLayer {
                val rank = won.tier
                val u = if (calm) 1f else COMES.transform((shown() / (420f + rank * 60)).coerceIn(0f, 1f))
                val most = 1.08f + rank * 0.03f
                val k = keyed(u, floatArrayOf(0f, 0.55f, 1f), floatArrayOf(0.55f, most, 1f))
                scaleX = k
                scaleY = k
                alpha = (u / 0.55f).coerceIn(0f, 1f)
                transformOrigin = TransformOrigin.Center
            }
            .drawWithCache {
                // `box-shadow: 0 0 (24 + 14 · rank)px`, whose blur runs out; Compose's own shadow ends in an edge.
                val glow = Paint().apply {
                    color = colour
                    // Half the length is the deviation there, and Android asks for a radius of 1/√3 of one.
                    asFrameworkPaint().maskFilter = BlurMaskFilter((12 + won.tier * 7).dp.toPx() * 1.732f, BlurMaskFilter.Blur.NORMAL)
                }
                val round = RadiusS.toPx()
                onDrawBehind {
                    // A canvas before Android 9 would draw it as a block; there the ring says it alone.
                    if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.P) drawIntoCanvas { it.drawRoundRect(0f, 0f, size.width, size.height, round, round, glow) }
                }
            }
            .border(PRIZE_RIM, colour, shape).padding(PRIZE_RIM).clip(shape),
    ) { SkinBand(won, Modifier.fillMaxSize()) }
}

/** The sound of an opening, on the phone's loudspeaker and nowhere else; made in one piece before it is played. */
internal object Sound {
    private const val RATE = 48_000

    suspend fun play(reel: Reel, won: Art, motion: Boolean, volume: Float) = play(WireJson.encodeToString(reel), won, motion, volume)

    /** [what] is a [Reel], or what is heard at the crucible (`Fused` in android/rust/src/skin.rs). */
    suspend fun play(what: String, won: Art?, motion: Boolean, volume: Float) {
        val asked = System.nanoTime()
        val samples = withContext(Dispatchers.Default) { NativeDoor.unbox(what, won?.let { WireJson.encodeToString(it) }.orEmpty(), motion, volume) } ?: return
        // The picture did not wait for it: what is over already is left out.
        val late = if (motion) ((System.nanoTime() - asked) * RATE / 1_000_000_000).toInt() else 0
        if (late >= samples.size) return
        val track = try {
            AudioTrack.Builder()
                .setAudioAttributes(AudioAttributes.Builder().setUsage(AudioAttributes.USAGE_MEDIA).setContentType(AudioAttributes.CONTENT_TYPE_SONIFICATION).build())
                .setAudioFormat(AudioFormat.Builder().setEncoding(AudioFormat.ENCODING_PCM_16BIT).setSampleRate(RATE).setChannelMask(AudioFormat.CHANNEL_OUT_MONO).build())
                .setTransferMode(AudioTrack.MODE_STATIC).setBufferSizeInBytes((samples.size - late) * 2).build()
        } catch (e: Exception) {
            // The picture is the whole of it then.
            Log.w("schatter", "no sound for the case", e)
            return
        }
        try {
            track.write(samples, late, samples.size - late)
            track.play()
            delay((samples.size - late) * 1000L / RATE + 200)
        } catch (e: IllegalStateException) {
            Log.w("schatter", "no sound for the case", e)
        } finally {
            // Also when the page goes halfway through: nothing goes on sounding behind what comes next.
            track.release()
        }
    }
}
