package de.schatter.android.ui.theme

import androidx.compose.foundation.text.selection.LocalTextSelectionColors
import androidx.compose.foundation.text.selection.TextSelectionColors
import androidx.compose.foundation.isSystemInDarkTheme
import androidx.compose.runtime.Composable
import androidx.compose.runtime.CompositionLocalProvider
import androidx.compose.runtime.Immutable
import androidx.compose.runtime.compositionLocalOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.staticCompositionLocalOf
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.compositeOver
import androidx.compose.ui.text.TextStyle
import androidx.compose.ui.text.font.FontFamily
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.em
import androidx.compose.ui.unit.sp
import kotlin.math.cos
import kotlin.math.pow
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

/** An accent of one's own: hue in degrees and strength (OKLCH chroma). */
@kotlinx.serialization.Serializable
@Immutable
data class Accent(val hue: Double, val chroma: Double)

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

    // TODO(appearance): an accent of one's own takes the lightness theme.js works out (`accent`).
    private val hue = own?.hue ?: palette.accentH
    private val chroma = own?.chroma ?: palette.accentC
    val accent = oklch(palette.accentL, chroma, hue)
    val accentStrong = oklch(palette.accentL + palette.accentLift, chroma, hue)
    val accentSoft = accent.copy(alpha = 0.16f)
    val dangerSoft = danger.copy(alpha = 0.14f)
    /** Speaking, in voice, sharing. */
    val live get() = accent
    /** [accentSoft] on the fill, solid: a chip that is on. */
    val chipOn = accentSoft.compositeOver(fill)
}

/** A colour of OKLCH in what a screen shows, cut to its range. */
fun oklch(l: Double, c: Double, h: Double): Color {
    val a = c * cos(Math.toRadians(h))
    val b = c * sin(Math.toRadians(h))
    val lms = doubleArrayOf(
        l + 0.3963377774 * a + 0.2158037573 * b,
        l - 0.1055613458 * a - 0.0638541728 * b,
        l - 0.0894841775 * a - 1.291485548 * b,
    ).map { it.pow(3) }
    fun bend(v: Double): Float {
        val x = v.coerceIn(0.0, 1.0)
        return (if (x <= 0.0031308) 12.92 * x else 1.055 * x.pow(1 / 2.4) - 0.055).toFloat()
    }
    return Color(
        bend(4.0767416621 * lms[0] - 3.3077115913 * lms[1] + 0.2309699292 * lms[2]),
        bend(-1.2684380046 * lms[0] + 2.6097574011 * lms[1] - 0.3413193965 * lms[2]),
        bend(-0.0041960863 * lms[0] - 0.7034186147 * lms[1] + 1.707614701 * lms[2]),
    )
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

/** Wears [theme]: an id of [Themes], or `system` for Moss, dark or light as the phone is. */
@Composable
fun SchatterTheme(theme: String = "system", accent: Accent? = null, calm: Boolean = false, content: @Composable () -> Unit) {
    val dark = isSystemInDarkTheme()
    val worn = remember(theme, accent, dark) {
        val id = if (Themes.any { it.id == theme }) theme else if (dark) "moss-dark" else "moss-light"
        Look(Themes.first { it.id == id }, accent)
    }
    CompositionLocalProvider(
        LocalLook provides worn, LocalCalm provides calm,
        LocalTextSelectionColors provides TextSelectionColors(worn.accent, worn.accent.copy(alpha = 0.32f)), content = content,
    )
}
