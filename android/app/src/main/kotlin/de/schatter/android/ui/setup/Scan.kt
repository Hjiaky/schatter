package de.schatter.android.ui.setup

import android.Manifest
import android.content.pm.PackageManager
import androidx.activity.compose.rememberLauncherForActivityResult
import androidx.activity.result.contract.ActivityResultContracts
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.aspectRatio
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.widthIn
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.runtime.Composable
import androidx.compose.runtime.DisposableEffect
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberUpdatedState
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.semantics.LiveRegionMode
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.liveRegion
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.unit.dp
import androidx.compose.ui.viewinterop.AndroidView
import androidx.lifecycle.compose.LifecycleStartEffect
import de.schatter.android.ui.app
import de.schatter.android.ui.parts.Button
import de.schatter.android.ui.parts.Say
import de.schatter.android.ui.t
import de.schatter.android.ui.theme.*

/**
 * Looks for a QR code with the camera, once it may. [onCode] gets the text of the first code for
 * which [fits] holds; another one is said to be none.
 */
@Composable
internal fun Scan(onCode: (String) -> Unit, fits: (String) -> Boolean, onStop: () -> Unit) {
    val context = app.context
    var allowed by remember { mutableStateOf(context.checkSelfPermission(Manifest.permission.CAMERA) == PackageManager.PERMISSION_GRANTED) }
    // Why there is no picture, or what is wrong with the code: a key of the words.
    var wrong by remember { mutableStateOf<String?>(null) }
    val ask = rememberLauncherForActivityResult(ActivityResultContracts.RequestPermission()) {
        allowed = it
        wrong = if (it) null else "android.scan.denied"
    }
    LaunchedEffect(Unit) { if (!allowed) ask.launch(Manifest.permission.CAMERA) }
    Column(Modifier.fillMaxWidth(), Arrangement.spacedBy(S4), Alignment.CenterHorizontally) {
        if (allowed && wrong != "android.scan.failed") {
            Camera({ text -> if (fits(text)) onCode(text) else wrong = "core.add.notAddress" }) { wrong = "android.scan.failed" }
        }
        Say(
            t(wrong ?: "android.scan.hint"), Modifier.fillMaxWidth().semantics { liveRegion = LiveRegionMode.Polite },
            Small, if (wrong == null) look.text2 else look.danger,
        )
        Button(t("common.cancel"), onStop, Modifier.fillMaxWidth())
    }
}

@Composable
private fun Camera(onCode: (String) -> Unit, onFail: () -> Unit) {
    val context = app.context
    val code by rememberUpdatedState(onCode)
    val fail by rememberUpdatedState(onFail)
    // Off while the app is not in front: another one may want the camera.
    var front by remember { mutableStateOf(false) }
    LifecycleStartEffect(Unit) {
        front = true
        onStopOrDispose { front = false }
    }
    if (!front) return
    val camera = remember { QrCamera(context, { code(it) }, { fail() }) }
    DisposableEffect(camera) { onDispose(camera::close) }
    val name = t("android.scan.picture")
    AndroidView(
        { camera.view() },
        Modifier.widthIn(max = 360.dp).fillMaxWidth().aspectRatio(1f).clip(RoundedCornerShape(Radius)).semantics { contentDescription = name },
    )
}
