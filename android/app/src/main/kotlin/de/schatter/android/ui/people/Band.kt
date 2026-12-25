package de.schatter.android.ui.people

import androidx.compose.foundation.Image
import androidx.compose.foundation.background
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.runtime.Composable
import androidx.compose.runtime.remember
import androidx.compose.ui.Modifier
import androidx.compose.ui.graphics.Brush
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.layout.ContentScale
import de.schatter.android.core.Server
import de.schatter.android.core.Skin
import de.schatter.android.ui.parts.picture
import de.schatter.android.ui.theme.look

/**
 * What is behind the top of a person's card: the picture they chose, else what they wear, else
 * what their key works out to. No writing stands on it, so no picture can make a card unreadable.
 *
 * NOT FINISHED (package "cards"): the patterns come out of `native/src/skin.rs`. Until then the
 * band has their colours, which are the ones the pattern will have.
 */
@Composable
fun CardBand(server: Server?, user: String, modifier: Modifier = Modifier) {
    val member = server?.members?.get(user)
    val chosen = picture(server, "card", member?.card)
    Box(modifier.background(look.surfaceRail)) {
        if (chosen != null) Image(chosen, null, Modifier.fillMaxSize(), contentScale = ContentScale.Crop)
        else {
            val colours = remember(user, member?.skin) { bandColours(user, member?.skin) }
            Box(Modifier.fillMaxSize().background(Brush.linearGradient(colours)))
        }
    }
}

/** The colours of a card's picture, dark to bright (`skinOf` in client/src/lib/skin.ts). */
fun bandColours(user: String, worn: Skin?): List<Color> {
    // What is no item gives no picture: then the one of the key, which is of the commonest tier.
    val item = worn?.takeIf { it.tier in 0..4 && it.seed in 0..0xFFFF_FFFFL && it.heat in 0..1000 }
    val next = dice(item?.seed?.toString(16) ?: user)
    val grey = (item?.tier ?: 0) == 0
    val heat = (item?.heat ?: 500) / 1000.0
    val s = (if (grey) 0.42 else 0.85) + heat * 0.3
    val l = (if (grey) 0.8 else 0.92) + heat * 0.16
    repeat(3) { next() } // the finish, the pattern and its angle
    val hue = next() * 360
    val near = hue + 25 + next() * 35
    fun hsl(h: Double, s: Double, l: Double) = Color.hsl((h % 360).toFloat(), s.toFloat(), l.toFloat())
    return listOf(hsl(hue, 0.5 * s, 0.13), hsl(near, 0.5 * s, 0.3 * l), hsl(hue, minOf(1.0, 0.55 * s), 0.46 * l))
}

/** A row of numbers from 0 to 1 that follows from [id] alone: FNV-1a, then mulberry32. */
private fun dice(id: String): () -> Double {
    var a = 2166136261L.toInt()
    for (c in id) a = (a xor c.code) * 16777619
    return {
        a += 0x6d2b79f5
        var t = a
        t = (t xor (t ushr 15)) * (t or 1)
        t = t xor (t + (t xor (t ushr 7)) * (t or 61))
        ((t xor (t ushr 14)).toLong() and 0xFFFFFFFFL) / 4294967296.0
    }
}
