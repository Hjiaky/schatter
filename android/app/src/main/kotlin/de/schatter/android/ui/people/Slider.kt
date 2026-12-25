package de.schatter.android.ui.people

import androidx.compose.foundation.background
import androidx.compose.foundation.gestures.Orientation
import androidx.compose.foundation.gestures.detectTapGestures
import androidx.compose.foundation.gestures.draggable
import androidx.compose.foundation.gestures.rememberDraggableState
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.BoxWithConstraints
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.offset
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableFloatStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberUpdatedState
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.input.pointer.pointerInput
import androidx.compose.ui.platform.LocalDensity
import androidx.compose.ui.semantics.ProgressBarRangeInfo
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.progressBarRangeInfo
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.semantics.setProgress
import androidx.compose.ui.unit.dp
import de.schatter.android.ui.theme.*
import kotlin.math.roundToInt

/** Twice as loud as they are (`MAX_VOLUME` in client/src/lib/settings.svelte.ts). */
const val LOUDEST = 2f

private val THUMB = 20.dp

/** A number from 0 to [most] in steps of [step], set with the finger. [onDone]: it was let go. */
@Composable
internal fun Slider(value: Float, most: Float, step: Float, label: String, onChange: (Float) -> Unit, onDone: () -> Unit) =
    BoxWithConstraints(Modifier.fillMaxWidth().height(Touch), Alignment.CenterStart) {
        val room = maxWidth - THUMB
        val span = with(LocalDensity.current) { room.toPx() }
        val half = with(LocalDensity.current) { THUMB.toPx() / 2 }
        var at by remember { mutableFloatStateOf(0f) }
        val change by rememberUpdatedState(onChange)
        val done by rememberUpdatedState(onDone)
        fun set(x: Float) {
            at = x
            change((((x - half) / span).coerceIn(0f, 1f) * most / step).roundToInt() * step)
        }
        Box(
            Modifier.fillMaxWidth().height(Touch)
                .semantics {
                    contentDescription = label
                    progressBarRangeInfo = ProgressBarRangeInfo(value, 0f..most, (most / step).roundToInt() - 1)
                    setProgress { change((it.coerceIn(0f, most) / step).roundToInt() * step); done(); true }
                }
                .pointerInput(span) { detectTapGestures { set(it.x); done() } }
                .draggable(rememberDraggableState { set(at + it) }, Orientation.Horizontal, onDragStarted = { set(it.x) }, onDragStopped = { done() }),
            Alignment.CenterStart,
        ) {
            val share = (value / most).coerceIn(0f, 1f)
            Box(Modifier.fillMaxWidth().height(4.dp).clip(CircleShape).background(look.fillHover))
            Box(Modifier.width(room * share + THUMB / 2).height(4.dp).clip(CircleShape).background(look.accent))
            Box(Modifier.offset(x = room * share).size(THUMB).clip(CircleShape).background(look.accent))
        }
    }
