package de.schatter.android.ui.parts

import android.view.Window
import android.view.WindowManager.LayoutParams.FLAG_SECURE
import androidx.activity.compose.LocalActivity
import androidx.compose.runtime.Composable
import androidx.compose.runtime.DisposableEffect
import java.util.WeakHashMap

private val holding = WeakHashMap<Window, Int>()

/**
 * While this is drawn the system keeps no picture of the window. The one it takes for the list of
 * recent apps is written to disk and outlasts what it shows; and what an assistant or a screenshot
 * keeps would too.
 */
@Composable
fun Secret() {
    val window = LocalActivity.current?.window ?: return
    DisposableEffect(window) {
        if (holding.merge(window, 1, Int::plus) == 1) window.addFlags(FLAG_SECURE)
        onDispose {
            if (holding.merge(window, -1, Int::plus) == 0) {
                holding.remove(window)
                window.clearFlags(FLAG_SECURE)
            }
        }
    }
}
