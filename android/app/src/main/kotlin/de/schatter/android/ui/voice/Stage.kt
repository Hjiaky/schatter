package de.schatter.android.ui.voice

import androidx.compose.animation.animateColorAsState
import androidx.compose.animation.core.tween
import android.graphics.BitmapFactory
import android.util.Base64
import androidx.compose.foundation.Image
import androidx.compose.foundation.background
import androidx.compose.foundation.border
import androidx.compose.foundation.horizontalScroll
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.BoxWithConstraints
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.aspectRatio
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.offset
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.layout.widthIn
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.foundation.text.BasicText
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableIntStateOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.ImageBitmap
import androidx.compose.ui.graphics.asImageBitmap
import androidx.compose.ui.platform.LocalDensity
import androidx.compose.ui.semantics.clearAndSetSemantics
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.style.TextAlign
import androidx.compose.ui.unit.Dp
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.em
import de.schatter.android.core.Server
import de.schatter.android.core.VoiceState
import de.schatter.android.ui.Place
import de.schatter.android.ui.app
import de.schatter.android.ui.parts.Avatar
import de.schatter.android.ui.parts.Icon
import de.schatter.android.ui.parts.Say
import de.schatter.android.ui.parts.press
import de.schatter.android.ui.t
import de.schatter.android.ui.theme.*
import kotlin.math.floor
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.delay
import kotlinx.coroutines.withContext
import androidx.lifecycle.compose.collectAsStateWithLifecycle

// The people in a voice channel: they sit around a fire drawn in letters, as their faces are, and
// whoever watches a shared screen sits in front of it (client/src/components/VoiceStage.svelte,
// docs/design/identity.md §9.1). The fire says what the room does: it glows while nobody is there,
// burns low while people are, and high while one of them speaks.

private const val LOGS = " ==###== "
private fun fire(vararg lines: String) = (lines.toList() + LOGS).joinToString("\n")
private val EMBERS = listOf(fire("   .,.   "))
private val LOW = listOf(
    fire("         ", "         ", "    )    ", "   (|/   "),
    fire("         ", "         ", "   (     ", "   \\|)   "),
    fire("         ", "         ", "    ,    ", "   (|)   "),
)
private val HIGH = listOf(
    fire("    )    ", "   ( )   ", "  ) ( (  ", " ( \\|/ ) "),
    fire("   (     ", "   ) )   ", "  ( ) )  ", " ) \\|/ ( "),
    fire("     )   ", "  ( (    ", " ( ) ( ) ", "  )\\|/(  "),
)

/** The same fire where items are fused, five lines each: embers with [filled] nothing in it, then low, then [high]; a picture of its own for every [frame]. */
internal fun firePicture(high: Boolean, filled: Int, frame: Int): String {
    val picture = if (filled == 0) EMBERS[0] else (if (high) HIGH else LOW)[frame % 3]
    return "         \n".repeat(5 - picture.lines().size) + picture
}

@Composable
fun Fire(people: Boolean, speaking: Boolean, modifier: Modifier = Modifier) {
    val flames = if (!people) EMBERS else if (speaking) HIGH else LOW
    val calm = LocalCalm.current
    var frame by remember { mutableIntStateOf(0) }
    LaunchedEffect(flames, calm) {
        while (flames.size > 1 && !calm) {
            delay(if (flames === HIGH) 180 else 520)
            frame++
        }
    }
    val colour by animateColorAsState(if (people) look.live else look.text3, tween(if (calm) 0 else DUR), label = "fire")
    // A picture, so it does not grow with the size of the writing.
    val size = with(LocalDensity.current) { 14.dp.toSp() }
    BasicText(
        flames[frame % flames.size],
        modifier.clearAndSetSemantics { },
        Mono.copy(fontSize = size, lineHeight = 1.1.em, color = colour, textAlign = TextAlign.Center),
        softWrap = false,
    )
}

/** Someone's face where their name stands beside it: nothing of it is read out. */
@Composable
fun Face(server: Server, user: String, size: Dp, speaking: Boolean = false, modifier: Modifier = Modifier) =
    Box(modifier.clearAndSetSemantics { }) { Avatar(server, user, size, speaking = speaking) }

/** How the seats are laid out: the first beside the fire, the next [step] further, [disc] the size of a face. */
private class Seats(val first: Dp, val step: Dp, val disc: Dp) {
    /** Columns on either side of the fire that [width] has room for. */
    fun columns(width: Dp) = maxOf(1, floor((width / 2 - first - step / 2) / step).toInt() + 1)
}

private val LARGE = Seats(96.dp, 92.dp, 60.dp)
private val SEATS = listOf(Seats(82.dp, 80.dp, 48.dp), Seats(66.dp, 64.dp, 40.dp), Seats(62.dp, 56.dp, 36.dp))

/** A column of three on either side, the nearest first. */
private const val ROWS = 3

/**
 * The fire, and everyone of [folk] around it. Faces are as large as lets everyone sit; who finds
 * no seat is counted in the last one, which [onMore] opens. [large]: there is room to spare.
 */
@Composable
fun Around(server: Server, folk: List<VoiceState>, speaking: Set<String>, modifier: Modifier = Modifier, large: Boolean = false, onMore: (() -> Unit)? = null) {
    BoxWithConstraints(modifier.fillMaxWidth()) {
        val middle = maxWidth / 2
        val name = with(LocalDensity.current) { (Small.fontSize.toPx() * Small.lineHeight.value).toDp() }
        // Large writing needs the width more than everyone needs a seat.
        val sizes = (if (large) listOf(LARGE) else emptyList()) + if (LocalDensity.current.fontScale > 1.3f) SEATS.take(1) else SEATS
        val s = sizes.firstOrNull { folk.size <= it.columns(maxWidth) * 2 * ROWS } ?: sizes.last()
        val seats = s.columns(maxWidth) * 2 * ROWS
        val seated = if (folk.size > seats) folk.take(seats - 1) else folk
        val taken = if (folk.size > seats) seats else folk.size
        // Above each face there is room for the antenna of a bot.
        val row = S3 + s.disc + S1 + name
        val tallest = minOf(ROWS, (taken + 1) / 2)
        val height = if (folk.isEmpty()) 36.dp else maxOf(row * tallest, 80.dp)
        Box(Modifier.fillMaxWidth().height(height)) {
            Fire(folk.isNotEmpty(), folk.any { it.user in speaking }, Modifier.align(Alignment.Center))
            for (i in 0 until taken) {
                val side = i % 2
                val slot = i / 2
                val column = slot / ROWS
                // Left, right, left …: how many share this column decides where its middle is.
                val here = ((taken + 1 - side) / 2 - column * ROWS).coerceIn(1, ROWS)
                // The nearest to the middle first, so that whoever comes later moves nobody far.
                val from = (slot % ROWS) - (here - 1) / 2f
                // The outer two of a column lean in a little: an arc, not a queue.
                val lean = if (here == ROWS && from != 0f) S2 else 0.dp
                val x = s.first + s.step * column - lean
                Box(
                    Modifier.width(s.step - S1).height(row).offset(
                        x = middle - (s.step - S1) / 2 + if (side == 0) -x else x,
                        y = height / 2 + row * from - row / 2,
                    ),
                ) {
                    val o = seated.getOrNull(i)
                    if (o != null) Seat(server, o, s.disc, o.user in speaking)
                    else More(folk.size - seated.size, s.disc, onMore)
                }
            }
        }
    }
}

@Composable
private fun Seat(server: Server, o: VoiceState, disc: Dp, speaking: Boolean) {
    val app = app
    val mark = markOf(server, o)
    val name = server.nameOf(o.user)
    val small = disc < 48.dp
    Column(
        Modifier.fillMaxWidth().press({ app.nav.up(Place.Person(server.address, o.user)) }, label = if (mark == null) name else "$name, ${mark.words}"),
        Arrangement.spacedBy(S1), Alignment.CenterHorizontally,
    ) {
        Box(Modifier.padding(top = S3)) {
            Face(server, o.user, disc, speaking)
            // Rides the edge of the face, cut out of it by a ring, and leaves the line to the name.
            if (mark != null) Box(
                Modifier.align(Alignment.BottomEnd).offset(if (small) 6.dp else S1, if (small) S1 else 2.dp).size(if (small) 18.dp else 22.dp).clip(CircleShape).background(look.surfaceRail).padding(2.dp).clip(CircleShape).background(look.fill),
                Alignment.Center,
            ) { Icon(mark.icon, size = if (small) 10.dp else 12.dp) }
        }
        Say(name, style = Small, color = if (speaking) look.text else look.text2, lines = 1)
    }
}

@Composable
private fun More(n: Int, disc: Dp, onMore: (() -> Unit)?) = Column(Modifier.fillMaxWidth().padding(top = S3), horizontalAlignment = Alignment.CenterHorizontally) {
    val round = Modifier.size(disc).then(
        if (onMore != null) Modifier.press(onMore, radius = disc, ground = look.fill, label = t("android.call.open"))
        else Modifier.clip(CircleShape).background(look.fill),
    )
    Box(round, Alignment.Center) { Say("+$n", style = Small, color = look.text2, lines = 1) }
}

/** A shared screen, and who sits in front of it. */
class Shown(val by: VoiceState, val watching: List<VoiceState>)

/** The screens shared among [folk]. Only who is in the channel sits in front of one, and at one only. */
fun screensOf(folk: List<VoiceState>): List<Shown> {
    val taken = HashSet<String>()
    return folk.filter { it.screen }.map { o ->
        Shown(o, folk.filter { it.user != o.user && it.user in o.viewers && taken.add(it.user) })
    }
}

/** The shared screens beside one another. */
@Composable
fun Screens(server: Server, shown: List<Shown>, here: Boolean, speaking: Set<String>, modifier: Modifier = Modifier) {
    if (shown.isEmpty()) return
    BoxWithConstraints(modifier.fillMaxWidth(), Alignment.Center) {
        // One is as wide as looks well; of more, the edge of the next shows that they can be pushed.
        val width = if (shown.size == 1) minOf(maxWidth, 240.dp) else minOf(maxWidth * 0.6f, 240.dp)
        Row(Modifier.horizontalScroll(rememberScrollState()), Arrangement.spacedBy(S3)) {
            for (s in shown) Screen(server, s, here, speaking, Modifier.width(width))
        }
    }
}

/** Everyone else whose camera is on. */
fun filmed(server: Server, folk: List<VoiceState>): List<VoiceState> = folk.filter { it.camera && it.user != server.me?.id }

/** How wide a camera's tile is in a row of this width; [alone]: there is nothing else to see. */
fun cameraWidth(row: Dp, alone: Boolean): Dp = if (alone) minOf(row, 240.dp) else minOf(row * 0.45f, 200.dp)

/**
 * The cameras of the others ([filmed]), beside one another: their newest still, and live on a page
 * of its own ([ScreenPage]) for who taps it. Only someone in the call is sent a still.
 */
@Composable
fun Cameras(server: Server, on: List<VoiceState>, speaking: Set<String>, alone: Boolean, modifier: Modifier = Modifier) {
    if (on.isEmpty()) return
    val stills by app.core.stills.collectAsStateWithLifecycle()
    BoxWithConstraints(modifier.fillMaxWidth(), Alignment.Center) {
        val width = cameraWidth(maxWidth, alone)
        Row(Modifier.horizontalScroll(rememberScrollState()).semantics { contentDescription = t("voice.camera.label") }, Arrangement.spacedBy(S2)) {
            for (v in on) Camera(server, v, stills[v.user], v.user in speaking, Modifier.width(width))
        }
    }
}

@Composable
private fun Camera(server: Server, v: VoiceState, still: String?, speaking: Boolean, modifier: Modifier) {
    val app = app
    val name = server.nameOf(v.user)
    // The one before stays until the next is read: a tile does not go black every half minute.
    var picture by remember(v.user) { mutableStateOf<ImageBitmap?>(null) }
    LaunchedEffect(v.user, still) { picture = if (still == null) null else withContext(Dispatchers.Default) { stillOf(still) } ?: picture }
    val ring = if (speaking) Modifier.border(2.dp, look.live, RoundedCornerShape(RadiusS)) else Modifier
    Box(
        modifier.aspectRatio(16 / 9f).then(ring)
            .press({ app.nav.to(Place.Screen(v.cameraKey)) }, ground = Media, pressed = look.fillHover, label = t("voice.camera.watch", "name" to name)),
        Alignment.Center,
    ) {
        picture?.let { Image(it, null, Modifier.matchParentSize().clip(RoundedCornerShape(RadiusS))) } ?: Face(server, v.user, 40.dp)
        Row(
            Modifier.align(Alignment.BottomCenter).fillMaxWidth().background(MediaScrim, RoundedCornerShape(bottomStart = RadiusS, bottomEnd = RadiusS)).padding(horizontal = S2, vertical = S1),
            Arrangement.spacedBy(S1), Alignment.CenterVertically,
        ) {
            Say(name, Modifier.weight(1f), Small, OnMedia, lines = 1)
            Icon("camera", size = 14.dp, color = OnMedia)
        }
    }
}

/** A still as a picture; null for what is none after all. */
internal fun stillOf(data: String): ImageBitmap? = try {
    val bytes = Base64.decode(data, Base64.DEFAULT)
    val size = BitmapFactory.Options().apply { inJustDecodeBounds = true }
    BitmapFactory.decodeByteArray(bytes, 0, bytes.size, size)
    // Read here again, though the core has: what is decoded is what this says.
    if (size.outWidth !in 1..STILL_SIDE || size.outHeight !in 1..STILL_SIDE) null
    else BitmapFactory.decodeByteArray(bytes, 0, bytes.size)?.asImageBitmap()
} catch (_: IllegalArgumentException) {
    null
}

private const val STILL_SIDE = 320

// The same in every theme, because a film is not themed (client/src/theme/tokens.css: --media).
private val Media = Color.Black
private val OnMedia = Color.White

/** At most so many faces in front of a screen; the rest is counted. */
private const val FRONT = 6

@Composable
private fun Screen(server: Server, s: Shown, here: Boolean, speaking: Set<String>, modifier: Modifier) {
    val app = app
    val name = server.nameOf(s.by.user)
    val title = s.by.title
    val mayWatch = here && s.by.user != server.me?.id
    val said = if (title == null) name else t("voice.title.showing", "name" to isolated(name), "title" to isolated(title))
    Column(modifier, Arrangement.spacedBy(S2)) {
        val tv = Modifier.fillMaxWidth().aspectRatio(16 / 9f)
        Box(
            if (mayWatch) tv.press({ app.nav.to(Place.Screen(s.by.user)) }, ground = Media, pressed = look.fillHover, label = if (title == null) t("sidebar.screen.watch", "name" to name) else "${t("sidebar.screen.watch", "name" to name)}. $said")
            else tv.clip(RoundedCornerShape(RadiusS)).background(Media),
        ) {
            Column(Modifier.align(Alignment.Center).padding(bottom = S4), Arrangement.spacedBy(S1), Alignment.CenterHorizontally) {
                Icon("screen", size = 24.dp, color = OnMedia)
                if (mayWatch) Say(t("sidebar.screen.watchShort"), style = SmallStrong, color = OnMedia, lines = 1)
            }
            Say(
                if (title == null) name else said, Modifier.align(Alignment.BottomStart).padding(horizontal = S2, vertical = S1),
                Small, OnMedia.copy(alpha = 0.8f), lines = 1,
            )
        }
        if (s.watching.isNotEmpty()) {
            val front = if (s.watching.size > FRONT) s.watching.take(FRONT - 1) else s.watching
            val names = s.watching.joinToString { server.nameOf(it.user) }
            Row(
                Modifier.fillMaxWidth().clearAndSetSemantics { contentDescription = t("people.viewers.watching", "names" to names) },
                Arrangement.spacedBy(S1, Alignment.CenterHorizontally), Alignment.CenterVertically,
            ) {
                for (o in front) Avatar(server, o.user, 28.dp, speaking = o.user in speaking)
                if (front.size < s.watching.size) Say("+${s.watching.size - front.size}", Modifier.widthIn(min = 28.dp), Small, look.text2, TextAlign.Center)
            }
        }
    }
}

