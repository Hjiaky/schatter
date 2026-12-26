package de.schatter.android.ui.files

import android.content.Context
import android.graphics.SurfaceTexture
import android.media.AudioAttributes
import android.media.AudioFocusRequest
import android.media.AudioManager
import android.media.MediaPlayer
import android.view.Surface
import android.view.TextureView
import androidx.compose.foundation.Canvas
import androidx.compose.foundation.background
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.aspectRatio
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.widthIn
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.runtime.Composable
import androidx.compose.runtime.DisposableEffect
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableLongStateOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.StrokeCap
import androidx.compose.ui.keepScreenOn
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.unit.dp
import androidx.compose.ui.viewinterop.AndroidView
import androidx.lifecycle.Lifecycle
import androidx.lifecycle.compose.LifecycleEventEffect
import de.schatter.android.ui.parts.IconButton
import de.schatter.android.ui.parts.Say
import de.schatter.android.ui.parts.Slider
import de.schatter.android.ui.parts.press
import de.schatter.android.ui.t
import de.schatter.android.ui.theme.*
import kotlinx.coroutines.delay
import java.io.File
import java.io.IOException

/**
 * A sound or a film out of a file that was fetched and checked, played by the phone's own player:
 * it reads the file in a process of the system's, which can do nothing else, and asks nobody for
 * more. One plays at a time, and it stops where a call or another app wants to be heard.
 */
class Playing(context: Context, file: File) {
    private val audio = context.getSystemService(AudioManager::class.java)
    private val attributes = AudioAttributes.Builder().setUsage(AudioAttributes.USAGE_MEDIA).build()
    private val focus = AudioFocusRequest.Builder(AudioManager.AUDIOFOCUS_GAIN).setAudioAttributes(attributes)
        .setOnAudioFocusChangeListener { if (it < 0) pause() }.build()
    private val player = MediaPlayer()
    private var released = false

    var ready by mutableStateOf(false)
        private set
    var on by mutableStateOf(false)
        private set
    /** The phone cannot play it: a format it lacks, or a damaged file. */
    var broken by mutableStateOf(false)
        private set
    /** In milliseconds. */
    var at by mutableLongStateOf(0)
        private set
    var length by mutableLongStateOf(0)
        private set
    /** Width by height of a film, once it is known. */
    var shape: Float? by mutableStateOf(null)
        private set

    init {
        player.setAudioAttributes(attributes)
        player.setOnPreparedListener {
            ready = true
            length = player.duration.toLong().coerceAtLeast(0)
            play()
        }
        player.setOnVideoSizeChangedListener { _, w, h -> if (w > 0 && h > 0) shape = w.toFloat() / h }
        player.setOnCompletionListener {
            on = false
            at = length
            audio.abandonAudioFocusRequest(focus)
        }
        player.setOnErrorListener { _, _, _ ->
            broken = true
            on = false
            true
        }
        try {
            player.setDataSource(file.path)
            player.prepareAsync()
        } catch (_: IOException) {
            broken = true
        }
    }

    fun play() {
        if (!ready || released || broken) return
        if (audio.requestAudioFocus(focus) != AudioManager.AUDIOFOCUS_REQUEST_GRANTED) return
        current?.takeIf { it !== this }?.pause()
        current = this
        // From the beginning again, where it had come to its end.
        if (length > 0 && at >= length) seek(0)
        player.start()
        on = true
    }

    fun pause() {
        if (!on || released) return
        player.pause()
        on = false
        audio.abandonAudioFocusRequest(focus)
    }

    fun seek(to: Long) {
        if (!ready || released || broken) return
        at = to.coerceIn(0, length)
        player.seekTo(at, MediaPlayer.SEEK_CLOSEST)
    }

    fun look() {
        if (on && !released) at = player.currentPosition.toLong().coerceIn(0, length)
    }

    fun surface(surface: Surface?) {
        if (!released) player.setSurface(surface)
    }

    fun release() {
        pause()
        released = true
        if (current === this) current = null
        player.release()
    }

    private companion object {
        /** The one that plays. */
        var current: Playing? = null
    }
}

/** The player of [file], which plays as soon as it is there; [onBroken] when the phone cannot. */
@Composable
fun Player(file: File, name: String, film: Boolean, modifier: Modifier = Modifier, onBroken: () -> Unit) {
    val context = LocalContext.current
    val playing = remember(file) { Playing(context, file) }
    DisposableEffect(playing) { onDispose(playing::release) }
    // Nobody looks, and nothing says any more what is to be heard.
    LifecycleEventEffect(Lifecycle.Event.ON_STOP) { playing.pause() }
    LaunchedEffect(playing.broken) { if (playing.broken) onBroken() }
    LaunchedEffect(playing.on) {
        while (playing.on) {
            playing.look()
            delay(200)
        }
    }
    val toggle = { if (playing.on) playing.pause() else playing.play() }
    Column(modifier.widthIn(max = 360.dp).fillMaxWidth().clip(RoundedCornerShape(RadiusS)).background(look.fill)) {
        if (film) Film(playing, name, toggle)
        Row(Modifier.padding(end = S3), verticalAlignment = Alignment.CenterVertically) {
            if (playing.on) PauseButton(t("android.file.pause", "name" to name), toggle)
            else IconButton("play", t("chat.file.play", "name" to name), toggle, enabled = playing.ready)
            Slider(
                playing.at / 1000f, { playing.seek((it * 1000).toLong()) }, "$name, ${clock(playing.at)}", Modifier.weight(1f),
                range = 0f..(playing.length / 1000f).coerceAtLeast(1f), step = if (playing.length < 20_000) 0.25f else 1f,
            )
            Say("${clock(playing.at)} / ${clock(playing.length)}", Modifier.padding(start = S2), Small, look.text3, lines = 1)
        }
    }
}

@Composable
private fun Film(playing: Playing, name: String, toggle: () -> Unit) = Box(
    // As wide as the player, and never taller than wide; a film stood on end is shown whole between two bars.
    Modifier.fillMaxWidth().aspectRatio((playing.shape ?: (16f / 9)).coerceIn(1f, 3f)).background(Color.Black)
        .then(if (playing.on) Modifier.keepScreenOn() else Modifier)
        .press(toggle, radius = 0.dp, pressed = Color.Transparent, label = name),
    Alignment.Center,
) {
    AndroidView(
        { context ->
            TextureView(context).apply {
                surfaceTextureListener = object : TextureView.SurfaceTextureListener {
                    override fun onSurfaceTextureAvailable(t: SurfaceTexture, w: Int, h: Int) = playing.surface(Surface(t))
                    override fun onSurfaceTextureSizeChanged(t: SurfaceTexture, w: Int, h: Int) = Unit
                    override fun onSurfaceTextureUpdated(t: SurfaceTexture) = Unit
                    override fun onSurfaceTextureDestroyed(t: SurfaceTexture): Boolean {
                        playing.surface(null)
                        return true
                    }
                }
            }
        },
        playing.shape?.let { Modifier.aspectRatio(it.coerceIn(0.1f, 10f), matchHeightConstraintsFirst = it < 1f) } ?: Modifier.fillMaxSize(),
    )
}

/** The web client's icons have a triangle to play and nothing to pause with: the browser brings its own. */
@Composable
private fun PauseButton(label: String, onClick: () -> Unit) = Box(Modifier.size(Touch).press(onClick, label = label), Alignment.Center) {
    val ink = look.text2
    Canvas(Modifier.size(20.dp)) {
        val u = size.width / 24
        for (x in listOf(8f, 16f)) drawLine(ink, Offset(x * u, 5 * u), Offset(x * u, 19 * u), 1.6f * u, StrokeCap.Round)
    }
}

/** `3:07`, `1:02:07`. */
fun clock(millis: Long): String {
    val s = millis / 1000
    val tail = "%d:%02d".format(java.util.Locale.ROOT, s / 60 % 60, s % 60)
    return if (s < 3600) tail else "%d:%02d:%02d".format(java.util.Locale.ROOT, s / 3600, s / 60 % 60, s % 60)
}
