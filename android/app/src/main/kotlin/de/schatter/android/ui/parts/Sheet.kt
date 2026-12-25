package de.schatter.android.ui.parts

import androidx.activity.compose.BackHandler
import androidx.compose.animation.core.animateFloatAsState
import androidx.compose.animation.core.tween
import androidx.compose.foundation.background
import androidx.compose.foundation.gestures.Orientation
import androidx.compose.foundation.gestures.draggable
import androidx.compose.foundation.gestures.rememberDraggableState
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.BoxScope
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.ColumnScope
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.WindowInsets
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.navigationBars
import androidx.compose.foundation.layout.ime
import androidx.compose.foundation.layout.offset
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.statusBars
import androidx.compose.foundation.layout.union
import androidx.compose.foundation.layout.widthIn
import androidx.compose.foundation.layout.windowInsetsPadding
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.foundation.verticalScroll
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableFloatStateOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.alpha
import androidx.compose.ui.draw.clip
import androidx.compose.ui.input.pointer.pointerInput
import androidx.compose.foundation.gestures.detectTapGestures
import androidx.compose.ui.layout.onSizeChanged
import androidx.compose.ui.semantics.paneTitle
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.unit.IntOffset
import androidx.compose.ui.unit.dp
import de.schatter.android.ui.theme.*
import kotlin.math.roundToInt

/**
 * What the web client shows as a menu or a dialog comes up from below here: under the thumb, with
 * a veil over the rest. Back, a tap beside it and a pull down close it. [title] names it.
 */
@Composable
fun BoxScope.Sheet(onClose: () -> Unit, title: String, heading: Boolean = true, content: @Composable ColumnScope.() -> Unit) {
    BackHandler(onBack = onClose)
    var up by remember { mutableStateOf(false) }
    LaunchedEffect(Unit) { up = true }
    val calm = LocalCalm.current
    val shown by animateFloatAsState(if (up) 1f else 0f, tween(if (calm) 0 else 220), label = "sheet")
    var height by remember { mutableFloatStateOf(0f) }
    var pulled by remember { mutableFloatStateOf(0f) }
    Box(Modifier.matchParentSize().alpha(shown).background(look.veil).pointerInput(Unit) { detectTapGestures { onClose() } })
    Column(
        Modifier.align(Alignment.BottomCenter).widthIn(max = 560.dp).fillMaxWidth()
            .windowInsetsPadding(WindowInsets.statusBars).padding(top = S5)
            .onSizeChanged { height = it.height.toFloat() }
            .offset { IntOffset(0, ((1 - shown) * height + pulled).roundToInt()) }
            .draggable(
                rememberDraggableState { pulled = (pulled + it).coerceAtLeast(0f) }, Orientation.Vertical,
                onDragStopped = { speed -> if (pulled > height / 3 || speed > 1500) onClose() else pulled = 0f },
            )
            .clip(RoundedCornerShape(topStart = RadiusL, topEnd = RadiusL)).background(look.surface)
            .pointerInput(Unit) { detectTapGestures { } }
            .semantics { paneTitle = title }
            .windowInsetsPadding(WindowInsets.navigationBars.union(WindowInsets.ime)),
    ) {
        Box(Modifier.align(Alignment.CenterHorizontally).padding(vertical = S2).size(36.dp, 4.dp).clip(CircleShape).background(look.fillHover))
        if (heading) Say(title, Modifier.padding(horizontal = S5).padding(top = S2, bottom = S3), Large)
        content()
    }
}

/** The inside of a [Sheet] that reads like a form: scrolls, with room around it. */
@Composable
fun ColumnScope.SheetBody(content: @Composable ColumnScope.() -> Unit) = Column(
    Modifier.weight(1f, fill = false).verticalScroll(rememberScrollState()).padding(horizontal = S5).padding(bottom = S5),
    Arrangement.spacedBy(S4), content = content,
)

/** A line of a menu in a [Sheet]. */
@Composable
fun MenuItem(text: String, onClick: () -> Unit, icon: String? = null, danger: Boolean = false, enabled: Boolean = true, trailing: @Composable (() -> Unit)? = null) {
    val ink = if (danger) look.danger else look.text
    Row(
        Modifier.fillMaxWidth().padding(horizontal = S3).press(onClick, enabled).heightIn(min = 48.dp).padding(horizontal = S3),
        Arrangement.spacedBy(S4), Alignment.CenterVertically,
    ) {
        if (icon != null) Icon(icon, color = if (danger) ink else look.text2)
        Say(text, Modifier.weight(1f), color = ink)
        trailing?.invoke()
    }
}
