package de.schatter.android.ui.files

import kotlin.math.max
import kotlin.math.min

// The arithmetic of the picture viewer, the web client's (client/src/lib/zoom.ts) name for name:
// how large a picture is shown and where. A pixel of a picture is a dp here, as it is a CSS pixel there.

/** Drawn [scale] times its size with its top left corner at ([x], [y]) of the stage. */
data class View(val scale: Float, val x: Float, val y: Float)

/** The most a picture is enlarged: eight times its own pixels. */
const val MAX_SCALE = 8f
/** One step of zooming without fingers. */
const val STEP = 1.25f

private fun Float.or(other: Float) = if (isFinite()) this else other

/** A picture of [w] by [h] in a stage of [sw] by [sh]. */
data class Frame(val w: Float, val h: Float, val sw: Float, val sh: Float) {
    private val usable get() = listOf(w, h, sw, sh).all { it.isFinite() && it > 0 }

    /** The scale at which the whole picture fits; a small picture is not blown up. */
    val fitScale: Float get() = if (usable) min(1f, min(sw / w, sh / h)) else 1f

    fun clampScale(scale: Float) = scale.or(fitScale).coerceIn(fitScale, MAX_SCALE)

    /** A side smaller than the stage is centred, a larger one covers it edge to edge. */
    fun clamp(v: View): View {
        val scale = clampScale(v.scale)
        fun axis(at: Float, size: Float, stage: Float): Float {
            val drawn = size * scale
            return when {
                !drawn.isFinite() || !stage.isFinite() -> 0f
                drawn <= stage -> (stage - drawn) / 2
                else -> min(0f, max(stage - drawn, at.or(0f)))
            }
        }
        return View(scale, axis(v.x, w, sw), axis(v.y, h, sh))
    }

    /** The whole picture, centred. */
    fun fit() = clamp(View(fitScale, 0f, 0f))

    /** Scaled to [scale], the point ([px], [py]) of the stage staying over the same spot of the picture. */
    fun zoomTo(v: View, scale: Float, px: Float, py: Float): View {
        val next = clampScale(scale)
        val k = next / if (v.scale > 0) v.scale else next
        return clamp(View(next, px - (px - v.x) * k, py - (py - v.y) * k))
    }

    fun zoomBy(v: View, factor: Float, px: Float, py: Float) = zoomTo(v, v.scale * factor.or(1f), px, py)

    fun panBy(v: View, dx: Float, dy: Float) = clamp(View(v.scale, v.x + dx.or(0f), v.y + dy.or(0f)))

    /** Whether it is larger than its fit, so that it can be moved. */
    fun zoomedIn(v: View) = v.scale > fitScale * 1.001f

    /** Two taps: from the fit to the picture's own pixels, or twice that, around the point; from anything larger back. */
    fun toggleAt(v: View, px: Float, py: Float) =
        if (zoomedIn(v)) fit() else zoomTo(v, if (fitScale < 0.999f) 1f else fitScale * 2, px, py)
}
