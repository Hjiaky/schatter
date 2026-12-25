package de.schatter.android.ui.shell

import androidx.activity.compose.PredictiveBackHandler
import androidx.compose.animation.core.animate
import androidx.compose.animation.core.spring
import androidx.compose.animation.core.tween
import androidx.compose.foundation.background
import androidx.compose.foundation.gestures.Orientation
import androidx.compose.foundation.gestures.detectTapGestures
import androidx.compose.foundation.gestures.draggable
import androidx.compose.foundation.gestures.rememberDraggableState
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.BoxScope
import androidx.compose.foundation.layout.fillMaxHeight
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.width
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.SideEffect
import androidx.compose.runtime.Stable
import androidx.compose.runtime.derivedStateOf
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableFloatStateOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.setValue
import androidx.compose.ui.AbsoluteAlignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.drawBehind
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.input.nestedscroll.NestedScrollConnection
import androidx.compose.ui.input.nestedscroll.NestedScrollSource
import androidx.compose.ui.input.nestedscroll.nestedScroll
import androidx.compose.ui.input.pointer.pointerInput
import androidx.compose.ui.layout.layout
import androidx.compose.ui.platform.LocalDensity
import androidx.compose.ui.platform.LocalFocusManager
import androidx.compose.ui.semantics.clearAndSetSemantics
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.onClick
import androidx.compose.ui.semantics.paneTitle
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.unit.Dp
import androidx.compose.ui.unit.Velocity
import androidx.compose.ui.unit.dp
import de.schatter.android.ui.Nav.Drawer
import de.schatter.android.ui.app
import de.schatter.android.ui.t
import de.schatter.android.ui.theme.*
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Job
import kotlinx.coroutines.launch
import kotlin.coroutines.cancellation.CancellationException
import kotlin.math.abs
import kotlin.math.roundToInt
import kotlin.math.sign

/** How long a drawer takes that was opened by a tap: it goes a long way, so more than [DUR]. */
private const val SLIDE = 200

/**
 * Where the two drawers stand. [at] is 1 with the one on the left open, -1 with the one on the
 * right, 0 with neither; a finger moves it, and when it lets go the nearer one, or the one it was
 * thrown towards, is where it settles.
 */
@Stable
class Drawers(private val scope: CoroutineScope, private val onSettle: (Drawer) -> Unit) {
    var at by mutableFloatStateOf(0f)
        private set

    /** How wide each is, in pixels; 0 while there is none to pull out. */
    var left = 0f
    var right = 0f
    var calm = false
    /** Pixels a second that count as thrown. */
    var thrown = 0f

    /** Which one the finger holds: 1 left, -1 right, 0 not known yet. One pull moves one of them. */
    private var side = 0f
    private var moving: Job? = null
    private var target = 0f

    /** Nothing slides by itself. While something does, a finger that comes down catches it. */
    var still by mutableStateOf(true)
        private set

    private fun halt() {
        moving?.cancel()
        still = true
    }

    private fun width(side: Float) = if (side > 0) left else right

    /** Whether a pull by [dx] would move anything. */
    fun gives(dx: Float): Boolean = when {
        at > 0 -> left > 0
        at < 0 -> right > 0
        else -> width(sign(dx)) > 0
    }

    fun hold() {
        halt()
        side = sign(at)
    }

    fun pull(dx: Float) {
        // On a side without a drawer a pull does nothing, and may still turn round.
        if (side == 0f && width(sign(dx)) > 0) side = sign(dx)
        val width = width(side)
        if (side == 0f || width <= 0) return
        at = (at + dx / width).coerceIn(minOf(side, 0f), maxOf(side, 0f))
    }

    fun letGo(speed: Float) {
        val width = width(side)
        val to = when {
            side == 0f || width <= 0 -> 0f
            abs(speed) > thrown -> if (sign(speed) == side) side else 0f
            abs(at) > 0.5f -> side
            else -> 0f
        }
        side = 0f
        go(to, if (width > 0) speed / width else 0f)
        onSettle(if (to > 0) Drawer.NAV else if (to < 0) Drawer.MEMBERS else Drawer.NONE)
    }

    /** To where [drawer] is open, unless that is where it goes already. */
    fun show(drawer: Drawer) {
        val to = when (drawer) { Drawer.NAV -> 1f; Drawer.MEMBERS -> -1f; Drawer.NONE -> 0f }
        if (to != target || (still && at != to)) go(to, null)
    }

    /** The back gesture is under way: the drawer gives a little, to show what back will do. */
    fun peek(progress: Float) {
        halt()
        at = target * (1 - 0.15f * progress)
    }

    /** The back gesture was not meant. */
    fun stay() = go(target, null)

    /** [speed] in widths a second, or null for one that nobody threw. */
    private fun go(to: Float, speed: Float?) {
        target = to
        halt()
        if (calm) { at = to; return }
        still = false
        moving = scope.launch {
            if (speed == null) animate(at, to, animationSpec = tween(SLIDE)) { v, _ -> at = v }
            // Never past where it belongs: nothing in this app bounces.
            else animate(at, to, speed, spring(stiffness = 700f, visibilityThreshold = 0.001f)) { v, _ -> at = v.coerceIn(minOf(to, at), maxOf(to, at)) }
            at = to
            still = true
        }
    }

    /**
     * What a scrolling part inside does not use: a wide block of code at its end, or one that fits,
     * hands the pull on. One that moved keeps the finger until it is lifted.
     */
    val nested = object : NestedScrollConnection {
        private var ours = false
        private var theirs = false

        override fun onPreScroll(available: Offset, source: NestedScrollSource): Offset {
            if (!ours || source != NestedScrollSource.UserInput) return Offset.Zero
            pull(available.x)
            return Offset(available.x, 0f)
        }

        override fun onPostScroll(consumed: Offset, available: Offset, source: NestedScrollSource): Offset {
            if (source != NestedScrollSource.UserInput) return Offset.Zero
            if (consumed.x != 0f) theirs = true
            if (ours || theirs || available.x == 0f || !gives(available.x)) return Offset.Zero
            ours = true
            hold()
            pull(available.x)
            return Offset(available.x, 0f)
        }

        override suspend fun onPreFling(available: Velocity): Velocity {
            theirs = false
            if (!ours) return Velocity.Zero
            ours = false
            letGo(available.x)
            return Velocity(available.x, 0f)
        }
    }
}

@Composable
fun rememberDrawers(): Drawers {
    val nav = app.nav
    val scope = rememberCoroutineScope()
    val focus = LocalFocusManager.current
    val drawers = remember(nav, scope) { Drawers(scope) { nav.drawer = it } }
    val calm = LocalCalm.current
    val thrown = with(LocalDensity.current) { 400.dp.toPx() }
    SideEffect { drawers.calm = calm; drawers.thrown = thrown }
    LaunchedEffect(nav.drawer) {
        // The keyboard would stand over the list.
        if (nav.drawer != Drawer.NONE) focus.clearFocus()
        drawers.show(nav.drawer)
    }
    return drawers
}

/**
 * The finger moves the drawers from anywhere in here. Whatever inside wants the finger for itself
 * comes first: a list that scrolls, a block of code, a slider, a message pulled aside.
 */
@Composable
fun Modifier.pullsDrawers(drawers: Drawers, enabled: Boolean): Modifier = this
    .nestedScroll(drawers.nested)
    .draggable(
        rememberDraggableState(drawers::pull), Orientation.Horizontal, enabled,
        startDragImmediately = !drawers.still,
        onDragStarted = { drawers.hold() },
        onDragStopped = { drawers.letGo(it) },
    )

/** Over the chat: the veil, and the drawers there are. */
@Composable
fun BoxScope.DrawerLayer(drawers: Drawers, leftWidth: Dp, rightWidth: Dp, left: (@Composable () -> Unit)?, right: (@Composable () -> Unit)?) {
    val nav = app.nav
    val density = LocalDensity.current
    SideEffect {
        drawers.left = if (left != null) with(density) { leftWidth.toPx() } else 0f
        drawers.right = if (right != null) with(density) { rightWidth.toPx() } else 0f
    }
    PredictiveBackHandler(nav.drawer != Drawer.NONE) { progress ->
        try {
            progress.collect { drawers.peek(it.progress) }
            nav.drawer = Drawer.NONE
        } catch (e: CancellationException) {
            drawers.stay()
            throw e
        }
    }
    val veiled by remember(drawers) { derivedStateOf { drawers.at != 0f } }
    if (veiled) {
        val veil = look.veil
        val close = t("sidebar.app.closePanel")
        Box(
            Modifier.fillMaxSize().drawBehind { drawRect(veil, alpha = abs(drawers.at)) }
                .pointerInput(nav) { detectTapGestures { nav.drawer = Drawer.NONE } }
                .semantics { contentDescription = close; onClick(close) { nav.drawer = Drawer.NONE; true } },
        )
    }
    if (left != null) Panel(drawers, 1, leftWidth, t("sidebar.rail.servers"), left)
    if (right != null) Panel(drawers, -1, rightWidth, t("chat.members"), right)
}

/** Drawn before it is wanted, so that the first pull does not wait for it; not there while it is shut. */
@Composable
private fun BoxScope.Panel(drawers: Drawers, side: Int, width: Dp, title: String, content: @Composable () -> Unit) {
    // A screen reader is told nothing of a list nobody has opened.
    val shut by remember(drawers, side) { derivedStateOf { drawers.at * side <= 0f } }
    Box(
        Modifier.align(if (side > 0) AbsoluteAlignment.CenterLeft else AbsoluteAlignment.CenterRight)
            .layout { measurable, constraints ->
                val placeable = measurable.measure(constraints)
                layout(placeable.width, placeable.height) {
                    val out = (drawers.at * side).coerceAtLeast(0f)
                    if (out > 0f) placeable.placeWithLayer((-(1 - out) * side * placeable.width).roundToInt(), 0)
                }
            }
            .width(width).fillMaxHeight().background(look.surfaceSide)
            .pointerInput(Unit) { detectTapGestures { } }
            .then(if (shut) Modifier.clearAndSetSemantics { } else Modifier.semantics { paneTitle = title }),
    ) { content() }
}
