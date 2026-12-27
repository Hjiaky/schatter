package de.schatter.android.ui.cards

import android.graphics.Bitmap
import android.util.LruCache
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.ImageBitmap
import androidx.compose.ui.graphics.asImageBitmap
import androidx.compose.ui.unit.IntSize
import de.schatter.android.core.Item
import de.schatter.android.core.MAX_TIER
import de.schatter.android.core.NativeDoor
import de.schatter.android.core.Skin
import de.schatter.android.core.WireJson
import de.schatter.android.core.soundItem
import de.schatter.android.ui.Words
import de.schatter.android.ui.t
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.withContext
import kotlinx.serialization.Serializable
import kotlin.math.min
import kotlin.math.roundToInt

// The pictures out of cases, drawn in Rust by what the native client draws them with
// (native/crates/skin), so that an item looks the same everywhere. This file keeps them, and says
// in words what they are.

/** What a picture is drawn from: a tier by its rank, a seed in letters, a heat in per mille (client/src/lib/look.ts). */
@Serializable
data class Art(val tier: Int, val seed: String, val heat: Int)

/** Three numbers as a server says them; the seed is written as every client writes it, in hexadecimal. Null for what is no item. */
private fun art(tier: Int, seed: Long, heat: Int): Art? = if (soundItem(tier, seed, heat)) Art(tier, seed.toString(16), heat) else null

fun Skin.art(): Art? = art(tier, seed, heat)

/** Were it no item, it is shown as the commonest. */
fun Item.art(): Art = art(tier, seed, heat) ?: Art(0, id, 500)

/** What stands behind the card of [user]: what they wear, else what their key works out to. */
fun cardArt(user: String, worn: Skin?): Art = worn?.art() ?: Art(0, user, 500)

/**
 * How rare: its name in the words, how many of a hundred cases hold it, and its colour, which is
 * data and never writing. Items fused into one of it run together for [melt] seconds and are
 * still for [hush].
 */
class Tier(val id: String, val odds: Int, val colour: Color, val melt: Double, val hush: Double) {
    val name: String get() = t("cases.tier.$id")
}

@Serializable
private class TierWire(val id: String, val odds: Int, val colour: Int, val melt: Double, val hush: Double)

private fun solid(rgb: Int) = Color(0xFF000000.toInt() or rgb)

/** The commonest first; a tier's rank is its place here. */
val Tiers: List<Tier> by lazy {
    WireJson.decodeFromString<List<TierWire>>(NativeDoor.ask("tiers") ?: "[]").map { Tier(it.id, it.odds, solid(it.colour), it.melt, it.hush) }
}

val Art.rank: Tier get() = Tiers[tier.coerceIn(0, MAX_TIER)]

/** What is said of a picture beside it. */
@Serializable
data class Facts(val finish: String, val pattern: Int, private val molten: List<Int> = emptyList()) {
    /** What the picture melts to when it is fused: three of its own colours. */
    val melted: List<Color> get() = molten.map(::solid)
    /** The finish in the language in use; one it has no word for goes by its id. */
    val finishName: String get() = "cases.finish.$finish".let { Words.find(it) ?: finish }
    /** One colour, and nothing is laid over it but the gloss. */
    val metal: Boolean get() = finish == "liquid metal"
}

/** The facts of each of [all], in their order. */
fun factsOf(all: List<Art>): List<Facts> {
    val said = NativeDoor.ask("looks", WireJson.encodeToString(all)) ?: "[]"
    val facts = WireJson.decodeFromString<List<Facts?>>(said)
    return List(all.size) { facts.getOrNull(it) ?: Facts("", 0) }
}

fun factsOf(art: Art): Facts = factsOf(listOf(art)).first()

/** Its heat as the language in use writes it: from 0 to 1, three places after the point. */
fun Art.heatText(): String = String.format(Words.locale, "%.3f", heat / 1000.0)

/** A star over a picture of the rarest tier: where, in per cent of it, which letter, and how long after the others it twinkles. */
@Serializable
class Star(val x: Float, val y: Float, val sign: String, val delay: Float)

fun starsOf(art: Art): List<Star> = WireJson.decodeFromString(NativeDoor.ask("stars", art.seed) ?: "[]")

/** A picture as it is asked for; [foil]: with its foil lying still in it; [small]: one among many. */
data class Wanted(val art: Art, val w: Int, val h: Int, val foil: Boolean, val small: Boolean)

object Skins {
    /** The largest a picture is made: a card's band at twice the density of a screen (`MAX_SIDE` in native/crates/skin). */
    private const val MAX_W = 600
    private const val MAX_H = 192

    /**
     * What is kept: 24 MB. An opening's strip and the rows of the shelf in view take some 10; with
     * less than what is shown at once, each drawing would push out what the next one needs.
     */
    const val KEPT_BYTES = 24 shl 20

    private val kept = object : LruCache<Wanted, ImageBitmap>(KEPT_BYTES) {
        override fun sizeOf(key: Wanted, value: ImageBitmap) = key.w * key.h * 4
    }

    val bytes: Int get() = kept.size()

    /** In which sizes and with which foil [art] is there. */
    internal fun of(art: Art): Set<Wanted> = kept.snapshot().keys.filterTo(mutableSetOf()) { it.art == art }

    /** Two at a time: they are drawn while the screen moves, and are not to take it all. */
    private val painter = Dispatchers.Default.limitedParallelism(2)

    /** For a place of [size]: of its shape, and no larger than one is made. Null while it has no size. */
    fun wanted(art: Art, size: IntSize, foil: Boolean = false, small: Boolean = false): Wanted? {
        if (size.width <= 0 || size.height <= 0) return null
        val k = min(1f, min(MAX_W / size.width.toFloat(), MAX_H / size.height.toFloat()))
        fun side(n: Int, most: Int) = (n * k).roundToInt().coerceIn(1, most)
        return Wanted(art, side(size.width, MAX_W), side(size.height, MAX_H), foil, small)
    }

    /** The picture, if it is there. */
    fun get(wanted: Wanted): ImageBitmap? = kept[wanted]

    /** The picture, made if it is not there. Whoever is gone before its turn comes costs nothing. */
    suspend fun paint(wanted: Wanted): ImageBitmap? = kept[wanted] ?: withContext(painter) {
        kept[wanted] ?: draw(wanted)?.also { kept.put(wanted, it) }
    }

    private fun draw(p: Wanted): ImageBitmap? {
        val points = NativeDoor.skin(p.art.tier, p.art.seed, p.art.heat, p.w, p.h, p.foil, p.small) ?: return null
        val bitmap = Bitmap.createBitmap(p.w, p.h, Bitmap.Config.ARGB_8888)
        bitmap.setPixels(points, 0, p.w, 0, 0, p.w, p.h)
        return bitmap.asImageBitmap()
    }
}

/** The picture [wanted], null until it is made. */
@Composable
fun skin(wanted: Wanted?): ImageBitmap? {
    var picture by remember(wanted) { mutableStateOf(wanted?.let(Skins::get)) }
    LaunchedEffect(wanted) { if (wanted != null && picture == null) picture = Skins.paint(wanted) }
    return picture
}
