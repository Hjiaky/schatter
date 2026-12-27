package de.schatter.android.ui.cards

import android.os.Build
import androidx.compose.animation.core.EaseInOut
import androidx.compose.animation.core.animateFloatAsState
import androidx.compose.animation.core.tween
import androidx.compose.animation.core.withInfiniteAnimationFrameMillis
import androidx.compose.foundation.Image
import androidx.compose.foundation.gestures.awaitEachGesture
import androidx.compose.foundation.gestures.awaitFirstDown
import androidx.compose.foundation.layout.Spacer
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableLongStateOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clipToBounds
import androidx.compose.ui.draw.drawWithCache
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.geometry.Size
import androidx.compose.ui.graphics.BlendMode
import androidx.compose.ui.graphics.Brush
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.FilterQuality
import androidx.compose.ui.graphics.TileMode
import androidx.compose.ui.graphics.drawscope.translate
import androidx.compose.ui.input.pointer.pointerInput
import androidx.compose.ui.layout.ContentScale
import androidx.compose.ui.layout.onSizeChanged
import androidx.compose.ui.text.drawText
import androidx.compose.ui.text.rememberTextMeasurer
import androidx.compose.ui.unit.IntSize
import de.schatter.android.core.Server
import de.schatter.android.ui.parts.picture
import de.schatter.android.ui.theme.DUR
import de.schatter.android.ui.theme.LocalCalm
import de.schatter.android.ui.theme.Mono
import de.schatter.android.ui.theme.look
import kotlin.math.abs
import kotlin.math.cos
import kotlin.math.hypot
import kotlin.math.max
import kotlin.math.sin

/**
 * What stands behind the card of [user] (client/src/components/UserCard.svelte): the picture they
 * chose for it, else the item they wear, else what their key works out to. It fills [modifier],
 * which gives it its size; a card is 300 wide to 96 high.
 */
@Composable
fun SkinBand(server: Server, user: String, modifier: Modifier = Modifier) {
    val member = server.members[user] ?: server.me?.takeIf { it.id == user }
    val chosen = picture(server, "card", member?.card)
    if (chosen != null) Image(chosen, null, modifier, contentScale = ContentScale.Crop)
    else SkinBand(cardArt(user, member?.skin), modifier)
}

/** What blends as a stylesheet does; before Android 10 a canvas cannot, and the foil lies still in the picture. */
private val BLENDS = Build.VERSION.SDK_INT >= Build.VERSION_CODES.Q

/** `FOIL` in client/src/lib/skin.ts: a tenth of the way apart, and from seven tenths over again. */
private val FOIL = listOf(0xFFFF5F6D, 0xFFFFC371, 0xFFF9F871, 0xFF6FF7B4, 0xFF5ECBFF, 0xFF9D7BFF, 0xFFFF7BD5, 0xFFFF5F6D).map(::Color)

/** Where the foil is in its drift, [ms] after it began: from 0 % 40 % to 100 % 60 % in nine seconds, and back. */
internal fun drift(ms: Long): Offset {
    val u = (ms % 18_000) / 9000f
    val k = EaseInOut.transform(if (u <= 1) u else 2 - u)
    return Offset(k, 0.4f + 0.2f * k)
}

/** How much of a star shows [ms] after its band came, with [delay] of its own: lit until then, after it from 0.15 to 1 and back in 2.6 seconds. */
internal fun twinkle(ms: Long, delay: Float): Float {
    val since = ms - delay
    if (since < 0) return 1f
    val u = (since % 2600) / 2600
    return 0.15f + 0.85f * EaseInOut.transform(if (u <= 0.5f) u * 2 else 2 - u * 2)
}

/** Whether its foil lies still in the picture of [art] itself, since nothing drifts over it. */
private fun foilLies(art: Art, metal: Boolean, calm: Boolean) = art.tier >= 3 && !metal && (calm || !BLENDS)

/**
 * The picture of a [SkinBand] that is about to stand here, made while nothing of it is seen, so
 * that it is there in the frame it is shown in. [modifier] gives it the size that one will have.
 */
@Composable
internal fun BandAhead(art: Art, modifier: Modifier) {
    var size by remember { mutableStateOf(IntSize.Zero) }
    val metal = remember(art) { factsOf(art).metal }
    skin(Skins.wanted(art, size, foil = foilLies(art, metal, LocalCalm.current)))
    Spacer(modifier.onSizeChanged { size = it })
}

/**
 * A picture out of a case with what its tier lays over it (client/src/components/SkinBand.svelte):
 * firelight, which is in the picture; foil that drifts, and stars, for the rarest; a gloss that
 * follows the finger where a pointer would lead it. [still]: one small picture among many, with
 * nothing that moves.
 *
 * Foil, gloss and stars are laid over it by the graphics card in the drawing alone: nothing is
 * composed or painted again while they move.
 */
@Composable
fun SkinBand(art: Art, modifier: Modifier = Modifier, still: Boolean = false) {
    val ground = look.surfaceRail
    var size by remember { mutableStateOf(IntSize.Zero) }
    if (still) {
        val picture = skin(Skins.wanted(art, size, foil = true, small = true))
        Spacer(modifier.onSizeChanged { size = it }.drawWithCache {
            onDrawBehind {
                drawRect(ground)
                if (picture != null) drawImage(picture, dstSize = IntSize(this.size.width.toInt(), this.size.height.toInt()))
            }
        })
        return
    }

    val metal = remember(art) { factsOf(art).metal }
    val foiled = art.tier >= 3 && !metal
    val moves = foiled && !LocalCalm.current
    val drifts = moves && BLENDS
    val picture = skin(Skins.wanted(art, size, foil = foilLies(art, metal, LocalCalm.current)))
    val stars = remember(art) { if (art.tier >= 4 && !metal) starsOf(art) else emptyList() }
    val letters = rememberTextMeasurer(4)

    // Thirty times a second is enough for what takes seconds to change.
    var ms by remember(art) { mutableLongStateOf(0) }
    if (moves) LaunchedEffect(art) {
        val start = withInfiniteAnimationFrameMillis { it }
        while (true) withInfiniteAnimationFrameMillis { if (it - start - ms >= 32) ms = it - start }
    }
    var finger by remember { mutableStateOf<Offset?>(null) }
    var at by remember { mutableStateOf(Offset(0.3f, 0.5f)) }
    val gloss by animateFloatAsState(if (finger != null) 1f else 0f, tween(DUR), label = "gloss")
    val shines = art.tier >= 1 && BLENDS

    Spacer(
        modifier.clipToBounds().onSizeChanged { size = it }
            // Watched and not taken: what the finger does to the sheet or the page around stays theirs.
            .then(if (!shines) Modifier else Modifier.pointerInput(Unit) {
                fun follow(p: Offset?) {
                    finger = p
                    if (p != null && size != IntSize.Zero) at = Offset((p.x / size.width).coerceIn(0f, 1f), (p.y / size.height).coerceIn(0f, 1f))
                }
                try {
                    awaitEachGesture {
                        follow(awaitFirstDown(requireUnconsumed = false).position)
                        do {
                            val down = awaitPointerEvent().changes.firstOrNull { it.pressed }
                            follow(down?.position)
                        } while (down != null)
                    }
                } finally {
                    finger = null
                }
            })
            .drawWithCache {
                val (w, h) = this.size
                // `repeating-linear-gradient(115deg, …)` over a sheet three times the box each way.
                val turn = Math.toRadians(115.0)
                val way = Offset(sin(turn).toFloat(), -cos(turn).toFloat())
                val length = 3 * (w * abs(way.x) + h * abs(way.y))
                val from = Offset(1.5f * w, 1.5f * h) - way * (length / 2)
                val foil = Brush.linearGradient(FOIL, from, from + way * (length * 0.7f), TileMode.Repeated)
                val strength = if (art.tier >= 4) 0.1f else 0.2f
                val signs = stars.map { it.sign }.distinct().associateWith { letters.measure(it, Mono.copy(color = Color.White)) }
                onDrawBehind {
                    drawRect(ground)
                    if (picture == null) return@onDrawBehind
                    drawImage(picture, dstSize = IntSize(w.toInt(), h.toInt()), filterQuality = FilterQuality.Medium)
                    if (drifts) {
                        val (x, y) = if (finger != null) at else drift(ms)
                        translate(-2 * w * x, -2 * h * y) {
                            drawRect(foil, size = Size(3 * w, 3 * h), alpha = strength, blendMode = BlendMode.ColorDodge)
                        }
                    }
                    if (gloss > 0) {
                        val middle = Offset(at.x * w, at.y * h)
                        val far = hypot(max(middle.x, w - middle.x), max(middle.y, h - middle.y)) * 0.55f
                        val light = Brush.radialGradient(listOf(Color.White.copy(alpha = 0.55f), Color.White.copy(alpha = 0f)), middle, far)
                        drawRect(light, alpha = gloss, blendMode = BlendMode.Overlay)
                    }
                    for (s in stars) {
                        drawText(signs.getValue(s.sign), topLeft = Offset(s.x / 100 * w, s.y / 100 * h), alpha = if (moves) twinkle(ms, s.delay) else 1f)
                    }
                }
            },
    )
}
