package de.schatter.android.ui.settings

import android.Manifest
import android.content.ActivityNotFoundException
import android.content.Intent
import android.content.pm.PackageManager
import android.net.Uri
import android.provider.Settings.ACTION_APPLICATION_DETAILS_SETTINGS
import androidx.activity.compose.LocalActivity
import androidx.activity.compose.rememberLauncherForActivityResult
import androidx.activity.result.contract.ActivityResultContracts
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableFloatStateOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.geometry.CornerRadius
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.geometry.Size
import androidx.compose.ui.text.SpanStyle
import androidx.compose.ui.text.font.FontFamily
import androidx.compose.ui.unit.dp
import androidx.core.app.ActivityCompat
import androidx.core.content.ContextCompat
import androidx.lifecycle.Lifecycle
import androidx.lifecycle.compose.LifecycleResumeEffect
import androidx.lifecycle.compose.LocalLifecycleOwner
import androidx.lifecycle.compose.collectAsStateWithLifecycle
import androidx.lifecycle.repeatOnLifecycle
import de.schatter.android.platform.SILENT
import de.schatter.android.platform.Settings
import de.schatter.android.platform.Settings.Companion.GATE_MAX
import de.schatter.android.platform.Settings.Companion.GATE_MIN
import de.schatter.android.platform.Settings.Companion.HOLD_MAX
import de.schatter.android.platform.Settings.Companion.HOLD_MIN
import de.schatter.android.platform.micLevel
import de.schatter.android.ui.Words
import de.schatter.android.ui.app
import de.schatter.android.ui.parts.Button
import de.schatter.android.ui.parts.Label
import de.schatter.android.ui.parts.Say
import de.schatter.android.ui.parts.Toggle
import de.schatter.android.ui.t
import de.schatter.android.ui.theme.*
import kotlinx.coroutines.flow.Flow
import kotlin.math.roundToInt

/** The key of what a voice mode is called. */
internal fun modeName(mode: String): String = when (mode) {
    "open" -> "settings.voice.open"
    "ptt" -> "settings.voice.ptt"
    else -> "settings.voice.vad"
}

/** What others hear of one (the tab `voice` of SettingsDialog.svelte). [levels]: the microphone; a test brings its own. */
@Composable
internal fun VoicePage(levels: () -> Flow<Float> = ::micLevel) {
    val store = app.store
    val s by store.settings.collectAsStateWithLifecycle()
    SettingsFrame(t("settings.tab.voice")) {
        Section {
            Choice(t("settings.voice.othersHearMe"), listOf("vad", "open", "ptt").map { it to t(modeName(it)) }, s.mode) { mode -> store.set { it.copy(mode = mode) } }
            when (s.mode) {
                "ptt" -> Hint(t("android.settings.voice.pttHint"))
                "open" -> Hint(t("settings.voice.openHint"))
                else -> Gate(s, levels)
            }
            Toggle(t("settings.voice.joinMuted"), s.joinMuted, { on -> store.set { it.copy(joinMuted = on) } })
        }
        Section(t("settings.sound.title")) {
            Toggle(t("settings.sound.noise"), s.noiseSuppression, { on -> store.set { it.copy(noiseSuppression = on) } }, hint = t("settings.sound.noiseTip"))
            Toggle(t("settings.sound.echo"), s.echoCancellation, { on -> store.set { it.copy(echoCancellation = on) } }, hint = t("settings.sound.echoTip"))
            Toggle(t("settings.sound.gain"), s.autoGainControl, { on -> store.set { it.copy(autoGainControl = on) } }, hint = t("settings.sound.gainTip"))
        }
        Section(t("settings.tones.title")) {
            Toggle(t("settings.tones.toggle"), s.sounds, { on -> store.set { it.copy(sounds = on) } })
            if (s.sounds) Column {
                Label(t("settings.tones.volume"))
                Slider(
                    t("settings.tones.volume"), s.cueVolume, 0.05f..1f, 0.05f, "${(s.cueVolume * 100).roundToInt()} %",
                    // Package "soundboard and tones": `onDone` plays the tone of someone joining, at this volume.
                    { v -> store.set { it.copy(cueVolume = v) } },
                )
            }
            Hint(t("settings.tones.hint"))
        }
    }
}

/** From which level on one is heard, on a bar that shows how loud the microphone is. */
@Composable
private fun Gate(s: Settings, levels: () -> Flow<Float>) {
    val app = app
    val context = app.context
    val call by app.core.call.collectAsStateWithLifecycle()
    fun may() = ContextCompat.checkSelfPermission(context, Manifest.permission.RECORD_AUDIO) == PackageManager.PERMISSION_GRANTED
    var allowed by remember { mutableStateOf(may()) }
    // Allowed or taken away in the phone's settings meanwhile.
    LifecycleResumeEffect(Unit) { allowed = may(); onPauseOrDispose { } }
    var level by remember { mutableFloatStateOf(SILENT) }
    var gone by remember { mutableStateOf(false) }
    val owner = LocalLifecycleOwner.current
    LaunchedEffect(allowed, call.on) {
        level = SILENT
        gone = false
        // In a call the microphone is the call's.
        if (!allowed || call.on) return@LaunchedEffect
        owner.repeatOnLifecycle(Lifecycle.State.RESUMED) {
            gone = false
            levels().collect { level = it }
            level = SILENT
            gone = true
        }
    }
    val value = "${s.gateThreshold.roundToInt()} dB"
    Column(verticalArrangement = Arrangement.spacedBy(S2)) {
        Row(Modifier.fillMaxWidth(), Arrangement.SpaceBetween) {
            Label(t("settings.voice.gate"), Modifier.weight(1f))
            Say(value, style = Mono, color = look.text2)
        }
        val l = look
        Slides(
            t("settings.voice.gate"), s.gateThreshold, GATE_MIN..GATE_MAX, 1f, value, { v -> app.store.set { it.copy(gateThreshold = v) } },
            Modifier.clip(RoundedCornerShape(RadiusS)),
        ) { at ->
            drawRect(l.fill)
            val open = level >= s.gateThreshold
            val bar = ((level - GATE_MIN) / (GATE_MAX - GATE_MIN)).coerceIn(0f, 1f)
            drawRect(if (open) l.accent.copy(alpha = 0.7f) else l.text3.copy(alpha = 0.45f), size = Size(size.width * bar, size.height))
            val line = 4.dp.toPx()
            drawRoundRect(l.text, Offset((size.width - line) * at, 0f), Size(line, size.height), CornerRadius(line / 2))
        }
    }
    when {
        call.on -> {
            val speaking by app.core.speaking.collectAsStateWithLifecycle()
            val me = app.core.server(call.server)?.me?.id
            Hint(t(if (me in speaking) "android.settings.voice.heard" else "android.settings.voice.notHeard"))
        }
        !allowed -> AskForMic { allowed = it }
        gone -> Wrong(t("android.settings.voice.noMic"))
        else -> Hint(t("android.settings.voice.level"))
    }
    Hint(t("settings.voice.gateTip"))
    Column {
        val seconds = String.format(Words.locale, "%.2f", s.gateHold / 1000f)
        Marked(
            t("settings.voice.hold", "seconds" to seconds),
            mapOf("term" to Mark.Tip(t("settings.voice.holdTip")), "value" to Mark.Written(SpanStyle(look.text2, fontFamily = FontFamily.Monospace))),
        )
        Slider(
            plain(t("settings.voice.hold", "seconds" to seconds)), s.gateHold.toFloat(), HOLD_MIN.toFloat()..HOLD_MAX.toFloat(), 50f, "$seconds s",
            { v -> app.store.set { it.copy(gateHold = v.roundToInt()) } },
        )
    }
}

/** The level needs the microphone: asked for here, and where Android no longer asks, the way to where it is allowed. */
@Composable
private fun AskForMic(onAnswer: (Boolean) -> Unit) {
    val activity = LocalActivity.current
    var refused by remember { mutableStateOf(false) }
    val ask = rememberLauncherForActivityResult(ActivityResultContracts.RequestPermission()) { yes ->
        onAnswer(yes)
        refused = !yes && activity != null && !ActivityCompat.shouldShowRequestPermissionRationale(activity, Manifest.permission.RECORD_AUDIO)
    }
    Hint(t(if (refused) "android.settings.voice.refused" else "android.settings.voice.ask"))
    if (refused) PhoneSettings() else Button(t("android.settings.voice.allow"), { ask.launch(Manifest.permission.RECORD_AUDIO) }, Modifier.fillMaxWidth(), icon = "mic")
}

/** To the page the phone has for this app, with its permissions. */
@Composable
internal fun PhoneSettings() {
    val context = app.context
    Button(t("android.settings.phone"), {
        val to = Intent(ACTION_APPLICATION_DETAILS_SETTINGS, Uri.fromParts("package", context.packageName, null)).addFlags(Intent.FLAG_ACTIVITY_NEW_TASK)
        try { context.startActivity(to) } catch (_: ActivityNotFoundException) { }
    }, Modifier.fillMaxWidth(), icon = "external")
}
