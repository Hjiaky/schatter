package de.schatter.android.ui.parts

import android.app.ActivityManager
import android.content.Context
import android.graphics.drawable.AnimatedImageDrawable
import android.graphics.drawable.Drawable
import android.os.Build
import android.os.Handler
import android.os.Looper
import android.util.LruCache
import androidx.annotation.RequiresApi
import androidx.compose.foundation.Image
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.RememberObserver
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableIntStateOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.produceState
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberUpdatedState
import androidx.compose.runtime.setValue
import androidx.compose.runtime.snapshotFlow
import androidx.compose.ui.Modifier
import androidx.compose.ui.geometry.Size
import androidx.compose.ui.graphics.ImageBitmap
import androidx.compose.ui.graphics.asImageBitmap
import androidx.compose.ui.graphics.drawscope.DrawScope
import androidx.compose.ui.graphics.drawscope.drawIntoCanvas
import androidx.compose.ui.graphics.nativeCanvas
import androidx.compose.ui.graphics.painter.BitmapPainter
import androidx.compose.ui.graphics.painter.Painter
import androidx.compose.ui.layout.ContentScale
import androidx.compose.ui.platform.LocalDensity
import androidx.compose.ui.unit.Density
import androidx.compose.ui.unit.Dp
import androidx.compose.ui.unit.IntSize
import de.schatter.android.core.Core
import de.schatter.android.core.FileRef
import de.schatter.android.core.Server
import de.schatter.android.core.text
import de.schatter.android.ui.app
import de.schatter.android.ui.theme.LocalCalm
import kotlinx.coroutines.CompletableDeferred
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.CoroutineStart
import kotlinx.coroutines.Deferred
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.async
import kotlinx.coroutines.flow.dropWhile
import kotlinx.coroutines.flow.first
import kotlinx.coroutines.launch
import kotlinx.coroutines.sync.Semaphore
import kotlinx.coroutines.sync.withPermit
import kotlinx.coroutines.withContext
import kotlinx.coroutines.withTimeoutOrNull
import java.io.File
import kotlin.math.roundToInt

/** A picture of a server's by its hash: `avatar`, `card` or `icon`; null while there is none (yet). */
@Composable
fun picture(server: Server?, kind: String, hash: String?): ImageBitmap? {
    if (server == null || hash == null) return null
    // The largest it is drawn at: a face on a person's card, the card itself as wide as the phone.
    val side = if (kind == "card") 1080 else 256
    return (shown(server, Want(Source(server.address, kind, hash), IntSize(side, side))) as? PictureState.There)?.image
}

/**
 * A picture of a message, to be drawn at most [width] by [height] large ([Picture] draws it).
 * [thumb] is the hash of its thumbnail, as its sender signed it; null for the file itself, of
 * which [size] is the signed length. It has been checked against the hash.
 */
@Composable
fun filePicture(server: Server?, file: FileRef, thumb: String?, width: Dp, height: Dp, size: Long? = null): PictureState {
    if (server == null) return PictureState.Loading
    val source = if (thumb != null) Source(server.address, THUMB, thumb) else Source(server.address, FILE, file.h, size)
    return shown(server, Want(source, with(LocalDensity.current) { IntSize(step(width), step(height)) }))
}

/** In steps, so that a picture drawn a little larger here than there is still one picture. */
private fun Density.step(side: Dp): Int = (side.toPx().coerceIn(1f, 4096f).roundToInt() + 127) / 128 * 128

sealed interface PictureState {
    data object Loading : PictureState

    /** [width] and [height] are those of the file, also where [image] was made smaller to be drawn. */
    class There internal constructor(val image: ImageBitmap, val width: Int, val height: Int, internal val moving: File?) : PictureState

    /** [why] is a key of the words. */
    class Failed(val why: String) : PictureState
}

/** Draws a picture that is there; a GIF moves where that is not too much for the person or the phone. */
@Composable
fun Picture(there: PictureState.There, description: String?, modifier: Modifier = Modifier, scale: ContentScale = ContentScale.Fit) {
    val calm = LocalCalm.current
    val motion by produceState<Painter?>(null, there, calm) {
        value = null
        val file = there.moving
        if (file != null && !calm && Build.VERSION.SDK_INT >= Build.VERSION_CODES.P) {
            value = withContext(Dispatchers.IO) { motion(file, IntSize(there.image.width, there.image.height)) }?.let(::Moving)
        }
    }
    // Remembered, so that it is told when it is no longer drawn.
    val painter = motion?.let { remember(it) { it } } ?: remember(there) { BitmapPainter(there.image) }
    Image(painter, description, modifier, contentScale = scale)
}

@RequiresApi(Build.VERSION_CODES.P)
private class Moving(private val drawable: AnimatedImageDrawable) : Painter(), RememberObserver, Drawable.Callback {
    private val main = Handler(Looper.getMainLooper())
    private var frame by mutableIntStateOf(0)

    override val intrinsicSize = Size(drawable.intrinsicWidth.toFloat(), drawable.intrinsicHeight.toFloat())

    override fun DrawScope.onDraw() {
        frame // Read here, so that a new one is drawn.
        drawIntoCanvas {
            drawable.setBounds(0, 0, size.width.roundToInt(), size.height.roundToInt())
            drawable.draw(it.nativeCanvas)
        }
    }

    override fun onRemembered() {
        drawable.callback = this
        drawable.start()
    }

    override fun onForgotten() {
        drawable.stop()
        drawable.callback = null
    }

    override fun onAbandoned() = Unit

    override fun invalidateDrawable(who: Drawable) { frame++ }
    override fun scheduleDrawable(who: Drawable, what: Runnable, at: Long) { main.postAtTime(what, who, at) }
    override fun unscheduleDrawable(who: Drawable, what: Runnable) = main.removeCallbacks(what, who)
}

// --------------------------------------------------------------- behind them

private const val THUMB = "thumb"
private const val FILE = "file"
private const val NOT_LOADED = "core.file.notLoaded"

/** A picture that could not be had is asked for again after this long, while it is on the screen. */
private const val AGAIN = 60_000L

/** Where a picture comes from. */
internal data class Source(val server: String, val kind: String, val hash: String, val size: Long? = null)

/** A picture, and the box in pixels it is made to fit. */
internal data class Want(val source: Source, val fit: IntSize)

@Composable
private fun shown(server: Server, want: Want): PictureState {
    val pictures = app.pictures
    val ready by rememberUpdatedState(server.ready)
    // What is in memory is there at once: a row that comes back into view does not flicker.
    var state by remember(pictures, want.source) { mutableStateOf(pictures.held(want) ?: PictureState.Loading) }
    LaunchedEffect(pictures, want) {
        while (true) {
            val now = pictures.load(want)
            // Another size of what is there already takes its place, but no failure does.
            if (now is PictureState.There || state !is PictureState.There) state = now
            if (now !is PictureState.Failed) break
            // Once the server is back; and what is small, after a while.
            val back = suspend { snapshotFlow { ready }.dropWhile { it }.first { it } }
            if (want.source.kind == FILE) back() else withTimeoutOrNull(AGAIN) { back() }
        }
    }
    return state
}

/**
 * Has pictures fetched (android/rust/src/media.rs) and keeps those drawn last, decoded, within
 * [room] bytes. What several places want at once is fetched and decoded once; what none wants
 * any more is let go of. Used from the main thread.
 */
class Pictures(private val core: Core, private val scope: CoroutineScope, room: Int) {
    private class Got(val path: String?, val why: String?)

    private val answers = HashMap<Pair<String, String>, CompletableDeferred<Got>>()
    private val fetches = Shared<Source, Got>(scope)
    private val loads = Shared<Want, PictureState>(scope)
    /** Few at a time, and of the large ones one: a photo is a hundred megabytes while it is decoded. */
    private val decoding = Semaphore(2)
    private val large = Semaphore(1)

    private val held = object : LruCache<Want, PictureState.There>(room) {
        override fun sizeOf(key: Want, value: PictureState.There) = value.image.width * value.image.height * 4
    }

    init {
        // Subscribed before anything can be asked for.
        scope.launch(start = CoroutineStart.UNDISPATCHED) {
            core.mediaNews.collect { u ->
                val kind = when (u.text("t")) { "picture" -> u.text("kind"); "file" -> u.text("id")?.substringBefore(':'); else -> null }
                answers.remove(name(u.text("server"), kind, u.text("hash")))?.complete(Got(u.text("path"), u.text("why")))
            }
        }
    }

    private fun name(server: String?, kind: String?, hash: String?) = "$server" to "$kind:$hash"

    internal fun held(want: Want): PictureState? = held[want]

    internal suspend fun load(want: Want): PictureState = held[want] ?: loads.get(want) {
        val whole = want.source.kind == FILE
        // The cache may have let go of a file between the word that it is there and the look at it.
        repeat(2) {
            val got = fetch(want.source)
            val file = File(got.path ?: return@get PictureState.Failed(got.why ?: NOT_LOADED))
            val decoded = withContext(Dispatchers.IO) {
                if (whole) large.withPermit { decode(file, want.fit) } else decoding.withPermit { decode(file, want.fit) }
            }
            if (decoded != null) {
                val there = PictureState.There(decoded.bitmap.asImageBitmap(), decoded.width, decoded.height, file.takeIf { whole && decoded.moves })
                // A whole photo would push out everything else, and is looked at once.
                if (!whole) held.put(want, there)
                return@get there
            }
            if (withContext(Dispatchers.IO) { file.exists() }) return@get PictureState.Failed(NOT_LOADED)
        }
        PictureState.Failed(NOT_LOADED)
    }

    /** A file of a message on this phone, checked; [size] as its sender signed it. Fails with a [de.schatter.android.core.Said]. */
    suspend fun file(server: String, hash: String, size: Long?): Result<File> {
        val got = fetch(Source(server, FILE, hash, size))
        return got.path?.let { Result.success(File(it)) } ?: Result.failure(de.schatter.android.core.Said(got.why ?: NOT_LOADED))
    }

    private suspend fun fetch(source: Source): Got = fetches.get(source) {
        val (server, kind, hash) = source
        val file = kind == THUMB || kind == FILE
        // A name of its own: the same file may be wanted elsewhere, for something else.
        val id = "$kind:$hash"
        val answer = answers.getOrPut(name(server, kind, hash)) { CompletableDeferred() }
        try {
            var got: Got? = null
            while (got == null) {
                if (file) core.media.file(server, FileRef(id, hash, ""), kind == THUMB, source.size) else core.media.picture(server, kind, hash)
                // An answer always comes; should it have been lost on the way, it is asked for again.
                got = withTimeoutOrNull(AGAIN) { answer.await() }
            }
            got
        } finally {
            if (!answer.isCompleted) {
                answers.remove(name(server, kind, hash))
                if (file) core.media.cancel(id)
            }
        }
    }

    companion object {
        /** An eighth of what the phone gives an app, and no more than 64 MB. */
        fun room(context: Context): Int =
            (context.getSystemService(ActivityManager::class.java).memoryClass.coerceIn(64, 512) shl 20) / 8
    }
}

/** Work that several wait for and that is done once, for as long as anyone waits. For one thread. */
private class Shared<K, V>(private val scope: CoroutineScope) {
    private class Run<V>(val job: Deferred<V>) { var waiting = 0 }

    private val runs = HashMap<K, Run<V>>()

    suspend fun get(key: K, work: suspend () -> V): V {
        // Begun only once it is in the list: it may be done before this returns.
        val run = runs.getOrPut(key) { Run(scope.async(start = CoroutineStart.LAZY) { work() }) }
        run.waiting++
        try {
            return run.job.await()
        } finally {
            if (--run.waiting == 0) {
                runs.remove(key, run)
                run.job.cancel()
            }
        }
    }
}
