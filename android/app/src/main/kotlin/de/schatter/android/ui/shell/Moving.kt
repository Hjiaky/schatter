package de.schatter.android.ui.shell

import androidx.compose.animation.core.animate
import androidx.compose.animation.core.tween
import androidx.compose.foundation.gestures.detectDragGesturesAfterLongPress
import androidx.compose.foundation.gestures.scrollBy
import androidx.compose.foundation.lazy.LazyListState
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.Stable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableFloatStateOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.rememberUpdatedState
import androidx.compose.runtime.setValue
import androidx.compose.runtime.snapshotFlow
import androidx.compose.runtime.withFrameNanos
import androidx.compose.ui.Modifier
import androidx.compose.ui.graphics.graphicsLayer
import androidx.compose.ui.hapticfeedback.HapticFeedback
import androidx.compose.ui.hapticfeedback.HapticFeedbackType
import androidx.compose.ui.input.pointer.pointerInput
import androidx.compose.ui.platform.LocalHapticFeedback
import androidx.compose.ui.semantics.onLongClick
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.zIndex
import de.schatter.android.AppState
import de.schatter.android.core.Channel
import de.schatter.android.core.Role
import de.schatter.android.core.Server
import de.schatter.android.ui.app
import de.schatter.android.ui.theme.*
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Job
import kotlinx.coroutines.delay
import kotlinx.coroutines.flow.collectLatest
import kotlinx.coroutines.launch
import kotlinx.serialization.json.put
import kotlin.math.abs
import kotlin.math.sign

/** Whether one may put the channels into another order: `require(me, Role::Admin)` on the server. */
internal fun mayMove(s: Server) = s.ready && s.has("act") && s.atLeast(Role.ADMIN)

/**
 * The position to ask for so that [same], the channels of one kind in their order, become [order],
 * in which only [id] stands elsewhere: the place of the one it comes before when it goes up, one
 * past the one it comes after when it goes down, as the web client's `moveChannel`. Null where
 * nothing moved.
 */
internal fun placeFor(same: List<Channel>, order: List<String>, id: String): Long? {
    val from = same.indexOfFirst { it.id == id }
    val to = order.indexOf(id)
    if (from < 0 || to < 0 || from == to) return null
    val beside = order.getOrNull(if (to < from) to + 1 else to - 1)
    val other = same.firstOrNull { it.id == beside } ?: return null
    return if (to < from) other.position else other.position + 1
}

/** Asks the server to put a channel where [order] has it. False where it did not; what it says against it is shown. */
internal suspend fun move(app: AppState, server: String, same: List<Channel>, order: List<String>, id: String): Boolean {
    val position = placeFor(same, order, id) ?: return false
    val wrong = app.core.act(server, "channel_update") { put("id", id); put("position", position) } ?: return true
    app.nav.remark = wrong
    return false
}

/**
 * A channel lifted by a long press and carried to another place among those of its kind. While it
 * is carried, and until the server has answered, [order] is how they stand.
 */
@Stable
internal class Moving(private val list: LazyListState, private val scope: CoroutineScope, private val haptics: HapticFeedback) {
    /** The channel that is carried. */
    var id by mutableStateOf<String?>(null)
        private set
    var order by mutableStateOf<List<String>?>(null)
        private set

    /** Where the carried row's upper edge is in the list, whatever place it has there. */
    private var top by mutableFloatStateOf(0f)
    private var home: Job? = null
    var carried by mutableStateOf(false)
        private set
    private var way = 0f

    /** How far the row is drawn from its place. */
    fun shift(): Float {
        val place = list.layoutInfo.visibleItemsInfo.firstOrNull { it.key == id } ?: return 0f
        return top - place.offset
    }

    fun lift(id: String, same: List<String>) {
        val place = list.layoutInfo.visibleItemsInfo.firstOrNull { it.key == id } ?: return
        home?.cancel()
        haptics.performHapticFeedback(HapticFeedbackType.LongPress)
        top = place.offset.toFloat()
        way = 0f
        carried = false
        order = same
        this.id = id
    }

    fun carry(dy: Float, slop: Float) {
        way += dy
        if (!carried && abs(way) < slop) return
        // From here on it follows the finger, with what the finger went until now.
        top += if (carried) dy else way
        carried = true
        look()
    }

    /** Takes the place of the one it is held over. */
    private fun look() {
        val id = id ?: return
        val now = order ?: return
        val seen = list.layoutInfo.visibleItemsInfo
        val own = seen.firstOrNull { it.key == id } ?: return
        val middle = top + own.size / 2f
        val over = seen.firstOrNull { it.key != id && it.key in now && middle >= it.offset && middle < it.offset + it.size } ?: return
        val to = now.indexOf(over.key)
        // The list holds on to the row it shows first, and would run along if that is one of the two.
        if (list.firstVisibleItemIndex in setOf(own.index, over.index)) list.requestScrollToItem(list.firstVisibleItemIndex, list.firstVisibleItemScrollOffset)
        order = now.toMutableList().apply { remove(id); add(to, id) }
        haptics.performHapticFeedback(HapticFeedbackType.SegmentTick)
    }

    /** Held past an end of the list, it scrolls on: pixels a frame. */
    private fun pace(): Float {
        val info = list.layoutInfo
        val size = info.visibleItemsInfo.firstOrNull { it.key == id }?.size ?: return 0f
        return when {
            !carried -> 0f
            top < info.viewportStartOffset -> -(size / 6f)
            top + size > info.viewportEndOffset -> size / 6f
            else -> 0f
        }
    }

    /** Scrolls while there is reason to, and asks for no frame while there is none. */
    suspend fun run() = snapshotFlow { sign(pace()) }.collectLatest { way ->
        while (way != 0f) {
            withFrameNanos { }
            if (list.scrollBy(pace()) == 0f) break
            look()
        }
    }

    /** Lets go. [ask] tells the server where it went, and returns whether it did that. */
    fun drop(calm: Boolean, ask: suspend (List<String>) -> Boolean) {
        val lifted = id ?: return
        val now = order
        home = scope.launch {
            if (!calm) animate(shift(), 0f, animationSpec = tween(DUR)) { v, _ ->
                list.layoutInfo.visibleItemsInfo.firstOrNull { it.key == lifted }?.let { top = it.offset + v }
            }
            id = null
        }
        scope.launch {
            // The answer comes a moment before the channels in their new order do ([agreed]).
            if (now != null && ask(now)) delay(2000)
            if (order === now) order = null
        }
    }

    /** The server has them in this order now. */
    fun agreed(same: List<String>) {
        if (id == null && same == order) order = null
    }

    fun cancel() {
        id = null
        order = null
    }
}

@Composable
internal fun rememberMoving(list: LazyListState, server: String): Moving {
    val scope = rememberCoroutineScope()
    val haptics = LocalHapticFeedback.current
    val moving = remember(server) { Moving(list, scope, haptics) }
    if (moving.id != null) LaunchedEffect(moving) { moving.run() }
    return moving
}

/** How a row that is carried is drawn: over the others, where the finger has it. */
internal fun Modifier.carried(moving: Moving, id: String): Modifier =
    if (moving.id == id) zIndex(1f).graphicsLayer { translationY = moving.shift() } else this

/**
 * A long press lifts the row: carried, it goes elsewhere; let go where it was, its menu opens.
 * Stands inside what makes the row a button, so that letting go is not a tap as well.
 */
@Composable
internal fun Modifier.movable(moving: Moving, server: Server, same: List<Channel>, id: String, menu: String, onMenu: () -> Unit): Modifier {
    val app = app
    val calm = LocalCalm.current
    val now by rememberUpdatedState(same)
    val open by rememberUpdatedState(onMenu)
    return this
        .semantics { onLongClick(menu) { open(); true } }
        .pointerInput(moving, server.address, id) {
            detectDragGesturesAfterLongPress(
                onDragStart = { moving.lift(id, now.map(Channel::id)) },
                onDragEnd = {
                    if (moving.carried) moving.drop(calm) { order -> move(app, server.address, now, order, id) }
                    else { moving.cancel(); open() }
                },
                onDragCancel = moving::cancel,
            ) { change, by ->
                change.consume()
                moving.carry(by.y, viewConfiguration.touchSlop)
            }
        }
}
