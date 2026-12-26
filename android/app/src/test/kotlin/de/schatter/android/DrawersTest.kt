package de.schatter.android

import android.app.Application
import androidx.compose.foundation.ScrollState
import androidx.compose.foundation.gestures.Orientation
import androidx.compose.foundation.gestures.draggable
import androidx.compose.foundation.gestures.rememberDraggableState
import androidx.compose.foundation.horizontalScroll
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.width
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.ui.Modifier
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.test.junit4.v2.createComposeRule
import androidx.compose.ui.test.onRoot
import androidx.compose.ui.test.performTouchInput
import androidx.compose.ui.unit.dp
import de.schatter.android.ui.Nav.Drawer
import de.schatter.android.ui.shell.Drawers
import de.schatter.android.ui.shell.pullsDrawers
import org.junit.Assert.assertEquals
import org.junit.Assert.assertTrue
import org.junit.Rule
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.RobolectricTestRunner
import org.robolectric.annotation.Config

/** Whose the finger is: the drawers', or that of what lies under it. */
@RunWith(RobolectricTestRunner::class)
@Config(sdk = [36], qualifiers = "w411dp-h891dp-mdpi", application = Application::class)
class DrawersTest {
    @get:Rule val compose = createComposeRule()
    private lateinit var drawers: Drawers
    private var settled: Drawer? = null
    private val scroll = ScrollState(0)
    private var aside = 0f

    /** Above a block of code [wide] dp wide, below a message that can be pulled aside. */
    private fun start(wide: Int, members: Boolean = true) = compose.setContent {
        val scope = rememberCoroutineScope()
        drawers = androidx.compose.runtime.remember { Drawers(scope) { settled = it } }.apply { left = 300f; right = if (members) 300f else 0f; thrown = 400f }
        Box(Modifier.fillMaxSize().pullsDrawers(drawers, true)) {
            Box(Modifier.width(411.dp).height(200.dp).horizontalScroll(scroll)) { Box(Modifier.width(wide.dp).height(200.dp)) }
            Box(Modifier.width(411.dp).height(891.dp)) {
                Box(Modifier.align(androidx.compose.ui.Alignment.BottomStart).width(411.dp).height(200.dp).draggable(rememberDraggableState { aside += it }, Orientation.Horizontal))
            }
        }
    }

    private fun pull(y: Float, vararg by: Float, lift: Boolean = true) {
        compose.onRoot().performTouchInput {
            down(Offset(200f, y))
            for (b in by) repeat(20) { moveBy(Offset(b / 20, 0f), 16) }
            advanceEventTime(200)
            if (lift) up()
        }
        compose.waitForIdle()
    }

    private val drawn get() = compose.runOnIdle { drawers.at }

    @Test fun a_block_of_code_scrolls_and_keeps_the_finger_past_its_end() {
        start(600)
        pull(100f, -150f)
        assertTrue(scroll.value > 100)
        assertEquals(0f, drawn)
        // Back past its start in one pull: still the block's.
        pull(100f, 200f, 180f, lift = false)
        assertEquals(0, scroll.value)
        assertEquals(0f, drawn)
        assertEquals(null, settled)
    }

    @Test fun at_its_start_or_where_it_fits_the_pull_is_the_drawers() {
        start(600)
        pull(100f, 190f)
        assertEquals(Drawer.NAV, settled)
        assertEquals(1f, drawn)
    }

    @Test fun a_block_that_fits_hands_everything_on() {
        start(100)
        pull(100f, -190f)
        assertEquals(Drawer.MEMBERS, settled)
        assertEquals(-1f, drawn)
        assertEquals(0, scroll.value)
    }

    @Test fun a_message_pulled_aside_moves_no_drawer() {
        start(100)
        pull(800f, -190f)
        assertTrue(aside < -150f)
        assertEquals(0f, drawn)
    }

    @Test fun a_side_without_a_drawer_gives_nothing_and_may_still_turn_round() {
        start(100, members = false)
        pull(500f, -100f, lift = false)
        assertEquals(0f, drawn)
        compose.onRoot().performTouchInput { repeat(20) { moveBy(Offset(10f, 0f), 16) }; advanceEventTime(200); up() }
        compose.waitForIdle()
        assertEquals(Drawer.NAV, settled)
    }

    @Test fun it_can_be_caught_on_its_way_and_never_goes_too_far() {
        start(100)
        compose.mainClock.autoAdvance = false
        compose.runOnUiThread { drawers.show(Drawer.NAV) }
        compose.mainClock.advanceTimeBy(100)
        val at = drawers.at
        assertTrue("$at", at > 0f && at < 1f)
        compose.onRoot().performTouchInput { down(Offset(200f, 500f)) }
        val held = drawers.at
        compose.mainClock.advanceTimeBy(500)
        assertEquals("held", held, drawers.at, 0f)
        assertTrue(held < 1f)
        compose.onRoot().performTouchInput { repeat(20) { moveBy(Offset(30f, 0f), 16) } }
        assertEquals(1f, drawers.at)
        compose.onRoot().performTouchInput { up() }
        compose.mainClock.autoAdvance = true
        compose.waitForIdle()
        assertEquals(1f, drawn)
    }
}
