package de.schatter.android.ui.theme

import android.database.ContentObserver
import android.os.Handler
import android.os.Looper
import android.provider.Settings
import androidx.compose.foundation.text.selection.LocalTextSelectionColors
import androidx.compose.foundation.text.selection.TextSelectionColors
import androidx.compose.foundation.isSystemInDarkTheme
import androidx.compose.runtime.Composable
import androidx.compose.runtime.CompositionLocalProvider
import androidx.compose.runtime.DisposableEffect
import androidx.compose.runtime.Immutable
import androidx.compose.runtime.compositionLocalOf
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.runtime.staticCompositionLocalOf
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.compositeOver
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.text.TextStyle
import androidx.compose.ui.text.font.FontFamily
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.em
import androidx.compose.ui.unit.sp
import kotlin.math.PI
import kotlin.math.abs
import kotlin.math.cos
import kotlin.math.floor
import kotlin.math.max
import kotlin.math.min
import kotlin.math.pow
import kotlin.math.roundToInt
import kotlin.math.sin

// The web client's look (client/src/theme, docs/design/identity.md): ink, paper, stone and one
// accent; separation comes from space and small shifts in tone, not from lines. A screen uses
// these names and no values of its own. The colours are in Generated.kt, which the build writes.

/** What a theme sets, as themes.css has it. */
@Immutable
data class Palette(
    val id: String,
    val name: String,
    val dark: Boolean,
    /** The server rail; behind the tiles of a voice stage. */
    val surfaceRail: Color,
    /** Channel list, member list. */
    val surfaceSide: Color,
    /** The main area, sheets. */
    val surface: Color,
    /** Controls, chips, menus, inputs. */
    val fill: Color,
    /** A pressed control. */
    val fillHover: Color,
    /** The hairline around a floating surface. */
    val ring: Color,
    /** Behind a sheet. */
    val veil: Color,
    val text: Color,
    val text2: Color,
    val text3: Color,
    val accentL: Double,
    val accentC: Double,
    val accentH: Double,
    val accentLift: Double,
    val onAccent: Color,
    val danger: Color,
    val onDanger: Color,
)

/** An accent of one's own: hue in degrees and strength (OKLCH chroma). How light it is, [Palette.worn] works out. */
@kotlinx.serialization.Serializable
@Immutable
data class Accent(val hue: Double, val chroma: Double)

/** The strongest accent one may pick: `MAX_CHROMA` of client/public/theme.js. */
const val ACCENT_MAX = 0.3

/** Quick picks for an accent of one's own (`ACCENT_PICKS` of client/src/lib/themes.ts), each with the key of its name. */
val AccentPicks = listOf(
    "settings.look.pick.red" to Accent(27.0, 0.2),
    "settings.look.pick.orange" to Accent(55.0, 0.17),
    "settings.look.pick.yellow" to Accent(95.0, 0.17),
    "settings.look.pick.green" to Accent(140.0, 0.16),
    "settings.look.pick.teal" to Accent(190.0, 0.12),
    "settings.look.pick.blue" to Accent(255.0, 0.16),
    "settings.look.pick.violet" to Accent(300.0, 0.17),
    "settings.look.pick.pink" to Accent(350.0, 0.17),
)

/** An accent as a theme wears it, in OKLCH. */
@Immutable
data class Worn(val l: Double, val c: Double, val h: Double) {
    val color: Color get() = oklch(l, c, h)
}

/** A theme as it is worn: what it sets, and what follows from that. */
@Immutable
class Look(val palette: Palette, own: Accent? = null) {
    val surfaceRail get() = palette.surfaceRail
    val surfaceSide get() = palette.surfaceSide
    val surface get() = palette.surface
    val fill get() = palette.fill
    val fillHover get() = palette.fillHover
    val ring get() = palette.ring
    val veil get() = palette.veil
    val text get() = palette.text
    val text2 get() = palette.text2
    val text3 get() = palette.text3
    val onAccent get() = palette.onAccent
    val danger get() = palette.danger
    val onDanger get() = palette.onDanger
    val dark get() = palette.dark

    val worn = if (own != null) palette.worn(own) else Worn(palette.accentL, palette.accentC, palette.accentH)
    val accent = worn.color
    val accentStrong = oklch(worn.l + palette.accentLift, worn.c, worn.h)
    val accentSoft = accent.copy(alpha = 0.16f)
    val dangerSoft = danger.copy(alpha = 0.14f)
    /** Speaking, in voice, sharing. */
    val live get() = accent
    /** [accentSoft] on the fill, solid: a chip that is on. */
    val chipOn = accentSoft.compositeOver(fill)
}

// The arithmetic of client/public/theme.js, step for step, so that an accent looks the same in
// every client. AccentTest holds it to what the JavaScript works out.

/** Writing on the accent and the accent as writing need 4.5:1; a little more, for the rounding. */
private const val LEAST = 4.56

/** A colour of OKLCH as linear light, which may lie outside what a screen shows. */
private fun linear(l: Double, c: Double, h: Double): DoubleArray {
    val a = c * cos(h * PI / 180)
    val b = c * sin(h * PI / 180)
    val x = (l + 0.3963377774 * a + 0.2158037573 * b).pow(3)
    val y = (l - 0.1055613458 * a - 0.0638541728 * b).pow(3)
    val z = (l - 0.0894841775 * a - 1.291485548 * b).pow(3)
    return doubleArrayOf(
        4.0767416621 * x - 3.3077115913 * y + 0.2309699292 * z,
        -1.2684380046 * x + 2.6097574011 * y - 0.3413193965 * z,
        -0.0041960863 * x - 0.7034186147 * y + 1.707614701 * z,
    )
}

private fun luminance(light: DoubleArray) = 0.2126 * light[0] + 0.7152 * light[1] + 0.0722 * light[2]

private fun luminance(color: Color) = luminance(
    DoubleArray(3) {
        val v = (floatArrayOf(color.red, color.green, color.blue)[it] * 255).roundToInt() / 255.0
        if (v <= 0.04045) v / 12.92 else ((v + 0.055) / 1.055).pow(2.4)
    },
)

private fun contrast(a: Double, b: Double) = (max(a, b) + 0.05) / (min(a, b) + 0.05)

/** The strongest chroma a hue can be shown with at a lightness, down to 0.0001. */
private fun reach(l: Double, h: Double): Double {
    if (l <= 0 || l >= 1) return 0.0
    var lo = 0.0
    var hi = 0.4
    repeat(12) {
        val mid = (lo + hi) / 2
        if (linear(l, mid, h).all { it in 0.0..1.0 }) lo = mid else hi = mid
    }
    return floor(lo * 10000) / 10000
}

/**
 * What an accent of one's own looks like in this theme. Hue and strength are the person's;
 * lightness is the theme's, unless the strength asked for cannot be shown at it: then it moves
 * towards where that hue is strongest, but only as far as writing on the accent, and the accent
 * as writing on every ground, stay readable.
 */
fun Palette.worn(own: Accent): Worn {
    val h = if (own.hue.isFinite()) (own.hue % 360 + 360) % 360 else 0.0
    val want = if (own.chroma.isFinite()) own.chroma.coerceIn(0.0, ACCENT_MAX) else 0.0
    val on = luminance(onAccent)
    val grounds = listOf(surfaceRail, surfaceSide, surface, fill).map(::luminance)
    // As strong as asked, or as the screen can show this hue here and at the pressed tone.
    fun fit(l: Double) = min(want, min(reach(l, h), reach(l + accentLift, h)))
    fun readable(l: Double, c: Double): Boolean {
        val y = luminance(linear(l, c, h))
        return contrast(on, y) >= LEAST && contrast(on, luminance(linear(l + accentLift, c, h))) >= LEAST && grounds.all { contrast(it, y) >= LEAST }
    }
    val start = fit(accentL)
    var best = Worn(accentL, if (readable(accentL, start)) start else 0.0, h)
    // Down, then up, in steps of 0.005: on while the hue gets stronger and writing stays readable.
    for (way in intArrayOf(-1, 1)) {
        var last = start
        var k = 1
        while (k <= 120 && last < want - 0.0005) {
            val l = Math.round((accentL + way * k * 0.005) * 1000) / 1000.0
            if (l < 0.2 || l > 0.97) break
            val c = fit(l)
            if (c < last || !readable(l, c)) break
            last = c
            val nearer = abs(l - accentL) < abs(best.l - accentL)
            if (c > best.c + 0.0005 || (nearer && c >= best.c - 0.0005)) best = Worn(l, c, h)
            k++
        }
    }
    return best
}

/** A colour of OKLCH in what a screen shows, cut to its range. */
fun oklch(l: Double, c: Double, h: Double): Color {
    val (r, g, b) = linear(l, c, h).map {
        val x = it.coerceIn(0.0, 1.0)
        (if (x <= 0.0031308) 12.92 * x else 1.055 * x.pow(1 / 2.4) - 0.055).toFloat()
    }
    return Color(r, g, b)
}

// A film is not themed (tokens.css, --media): black behind it, white writing on it.
val Media = Color.Black
val OnMedia = Color.White
/** Behind what is written over a picture. */
val MediaScrim = Color.Black.copy(alpha = 0.7f)

/** Space, a 4/8 scale. */
val S1 = 4.dp
val S2 = 8.dp
val S3 = 12.dp
val S4 = 16.dp
val S5 = 24.dp
val S6 = 32.dp
val S7 = 48.dp

/** Shape. */
val RadiusXs = 4.dp
val RadiusS = 8.dp
val Radius = 10.dp
val RadiusL = 14.dp

/** Heights. A finger needs more room than a pointer: nothing one can press is lower than [Touch]. */
val Touch = 44.dp
val HControl = 44.dp
val HRow = 44.dp
val HChip = 32.dp
val HCount = 18.dp
/** The bar at the top of a screen. */
val HBar = 52.dp

/** Behind a picture or a shared screen, in every theme, and what stands on it (tokens.css, `--media`). */
val Media = Color.Black
val OnMedia = Color.White

/** One duration, in milliseconds. */
const val DUR = 140

/** Three sizes, two weights. */
val Body = TextStyle(fontSize = 15.sp, lineHeight = 1.45.em, fontWeight = FontWeight.Normal)
val BodyStrong = Body.copy(fontWeight = FontWeight.Medium)
val Small = TextStyle(fontSize = 13.sp, lineHeight = 1.4.em, fontWeight = FontWeight.Normal)
val SmallStrong = Small.copy(fontWeight = FontWeight.Medium)
val Large = TextStyle(fontSize = 20.sp, lineHeight = 1.3.em, fontWeight = FontWeight.Medium)
val Mono = Small.copy(fontFamily = FontFamily.Monospace)

val LocalLook = staticCompositionLocalOf<Look> { error("no theme") }
val look: Look @Composable get() = LocalLook.current

/** Nothing moves that need not (Settings → Appearance, or the system's own switch). */
val LocalCalm = compositionLocalOf { false }

/** People without a picture have a small face that talks, rather than their initials (Settings → Appearance). */
val LocalFaces = compositionLocalOf { true }

/** The theme a setting stands for: [theme] is an id of [Themes], or `system` for Moss, dark or light as the phone is. */
fun paletteOf(theme: String, dark: Boolean): Palette =
    Themes.firstOrNull { it.id == theme } ?: Themes.first { it.id == if (dark) "moss-dark" else "moss-light" }

@Composable
fun SchatterTheme(theme: String = "system", accent: Accent? = null, calm: Boolean = false, faces: Boolean = true, content: @Composable () -> Unit) {
    val dark = isSystemInDarkTheme()
    val worn = remember(theme, accent, dark) { Look(paletteOf(theme, dark), accent) }
    CompositionLocalProvider(
        LocalLook provides worn, LocalCalm provides (calm || systemIsCalm()), LocalFaces provides faces,
        LocalTextSelectionColors provides TextSelectionColors(worn.accent, worn.accent.copy(alpha = 0.32f)), content = content,
    )
}

/** Whether the phone itself was told to leave out animations (its accessibility settings), followed as it changes. */
@Composable
private fun systemIsCalm(): Boolean {
    val resolver = LocalContext.current.contentResolver
    fun read() = Settings.Global.getFloat(resolver, Settings.Global.ANIMATOR_DURATION_SCALE, 1f) == 0f
    var calm by remember { mutableStateOf(read()) }
    DisposableEffect(resolver) {
        val observer = object : ContentObserver(Handler(Looper.getMainLooper())) {
            override fun onChange(selfChange: Boolean) { calm = read() }
        }
        resolver.registerContentObserver(Settings.Global.getUriFor(Settings.Global.ANIMATOR_DURATION_SCALE), false, observer)
        onDispose { resolver.unregisterContentObserver(observer) }
    }
    return calm
}
