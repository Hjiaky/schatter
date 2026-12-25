package de.schatter.android.ui.parts

import androidx.compose.foundation.Canvas
import androidx.compose.foundation.gestures.Orientation
import androidx.compose.foundation.gestures.detectTapGestures
import androidx.compose.foundation.gestures.draggable
import androidx.compose.foundation.gestures.rememberDraggableState
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableFloatStateOf
import androidx.compose.runtime.mutableIntStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberUpdatedState
import androidx.compose.runtime.setValue
import androidx.compose.ui.Modifier
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.graphics.StrokeCap
import androidx.compose.ui.hapticfeedback.HapticFeedbackType
import androidx.compose.ui.input.pointer.pointerInput
import androidx.compose.ui.layout.onSizeChanged
import androidx.compose.ui.platform.LocalDensity
import androidx.compose.ui.platform.LocalHapticFeedback
import androidx.compose.ui.semantics.ProgressBarRangeInfo
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.progressBarRangeInfo
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.semantics.setProgress
import androidx.compose.ui.unit.dp
import de.schatter.android.ui.theme.*
import kotlin.math.abs
import kotlin.math.roundToInt

/**
 * How much of something, set with a thumb: a slide to the side, or a tap where it should be.
 * [label] says what it is and how much, to whoever cannot see it. [notch] is a value one wants to
 * find again (as it was): there is a mark at it, the phone ticks when it is passed, and while the
 * value is there it is drawn quietly, since nothing was changed.
 */
@Composable
fun Slider(
    value: Float,
    onChange: (Float) -> Unit,
    label: String,
    modifier: Modifier = Modifier,
    range: ClosedFloatingPointRange<Float> = 0f..1f,
    step: Float = 0.05f,
    notch: Float? = null,
) {
    val l = look
    val haptics = LocalHapticFeedback.current
    val knob = with(LocalDensity.current) { 10.dp.toPx() }
    var width by remember { mutableIntStateOf(0) }
    var finger by remember { mutableFloatStateOf(0f) }
    val now by rememberUpdatedState(value.coerceIn(range))
    val change by rememberUpdatedState(onChange)

    fun set(to: Float) {
        // Counted in steps, so that the same place is always the same number.
        val next = (range.start + ((to - range.start) / step).roundToInt() * step).coerceIn(range)
        if (abs(next - now) < step / 2) return
        if (notch != null && abs(next - notch) < step / 2) haptics.performHapticFeedback(HapticFeedbackType.SegmentTick)
        change(next)
    }
    fun at(x: Float) {
        val room = width - 2 * knob
        if (room > 0) set(range.start + ((x - knob) / room).coerceIn(0f, 1f) * (range.endInclusive - range.start))
    }

    Box(
        modifier.fillMaxWidth().height(Touch).onSizeChanged { width = it.width }
            .pointerInput(Unit) { detectTapGestures { at(it.x) } }
            .draggable(
                rememberDraggableState { finger += it; at(finger) }, Orientation.Horizontal,
                onDragStarted = { finger = it.x; at(it.x) },
            )
            .semantics {
                contentDescription = label
                progressBarRangeInfo = ProgressBarRangeInfo(now, range, ((range.endInclusive - range.start) / step).roundToInt() - 1)
                setProgress { set(it); true }
            },
    ) {
        Canvas(Modifier.fillMaxSize()) {
            val middle = size.height / 2
            fun x(v: Float) = knob + (v - range.start) / (range.endInclusive - range.start) * (size.width - 2 * knob)
            val stroke = 4.dp.toPx()
            val still = notch != null && abs(now - notch) < step / 2
            val ink = if (still) l.text3 else l.accent
            drawLine(l.fillHover, Offset(knob, middle), Offset(size.width - knob, middle), stroke, StrokeCap.Round)
            if (notch != null) drawCircle(l.text3, 3.dp.toPx(), Offset(x(notch), middle))
            drawLine(ink, Offset(knob, middle), Offset(x(now), middle), stroke, StrokeCap.Round)
            drawCircle(ink, knob, Offset(x(now), middle))
        }
    }
}
