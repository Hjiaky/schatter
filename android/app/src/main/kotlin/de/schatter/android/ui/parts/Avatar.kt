package de.schatter.android.ui.parts

import androidx.compose.foundation.Canvas
import androidx.compose.foundation.Image
import androidx.compose.foundation.background
import androidx.compose.foundation.border
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableIntStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.alpha
import androidx.compose.ui.draw.clip
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.geometry.Size
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.drawscope.DrawScope
import androidx.compose.ui.graphics.drawscope.Fill
import androidx.compose.ui.graphics.drawscope.Stroke
import androidx.compose.ui.graphics.drawscope.scale
import androidx.compose.ui.layout.ContentScale
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.TextStyle
import androidx.compose.ui.unit.Dp
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.em
import androidx.compose.ui.platform.LocalDensity
import de.schatter.android.core.Server
import de.schatter.android.ui.theme.LocalCalm
import de.schatter.android.ui.theme.LocalFaces
import de.schatter.android.ui.theme.look
import kotlinx.coroutines.delay
import kotlin.math.max
import kotlin.math.roundToInt

// Faces, robots and initials as the web client draws them (client/src/lib/util.ts, Avatar.svelte):
// the same key has the same face everywhere.

/** FNV-1a over the id. */
fun hueOf(id: String): Int {
    var h = 2166136261L.toInt()
    for (c in id) h = (h xor c.code) * 16777619
    return ((h.toLong() and 0xFFFFFFFFL) % 360).toInt()
}

private val EYES = listOf("*" to "*", "^" to "^", "•" to "•", "o" to "o", "°" to "°", "-" to "-", ">" to "<", "=" to "=", "'" to "'", "¬" to "¬")
/** Mouths in the order a talking face goes through them. */
private val TALKING = listOf("o", "O", "u", "o", ".", "O", "u", "_")

fun faceOf(id: String, mouth: String = "_"): String = EYES[hueOf(id) % EYES.size].let { (l, r) -> l + mouth + r }

private class Eye(val x: Float, val y: Float, val w: Float, val h: Float, val hollow: Boolean = false)
private val BOT_EYES = listOf(
    listOf(Eye(9f, 11.5f, 6f, 6f), Eye(21f, 11.5f, 6f, 6f)),
    listOf(Eye(9f, 11.5f, 6f, 6f, true), Eye(21f, 11.5f, 6f, 6f, true)),
    listOf(Eye(8f, 13f, 8f, 4f), Eye(20f, 13f, 8f, 4f)),
    listOf(Eye(9.5f, 10.5f, 4f, 8f), Eye(22.5f, 10.5f, 4f, 8f)),
    listOf(Eye(9f, 11.5f, 6f, 6f, true), Eye(21f, 13f, 6f, 3f)),
)
private val BOT_MOUTH = mapOf("_" to 2f, "." to 2f, "u" to 3f, "o" to 4f, "O" to 6f)

fun initials(name: String): String {
    val parts = name.trim().split(Regex("\\s+")).filter { it.isNotEmpty() }
    if (parts.isEmpty()) return "?"
    fun first(s: String) = String(Character.toChars(s.codePointAt(0)))
    return (first(parts.first()) + if (parts.size > 1) first(parts.last()) else "").uppercase()
}

/** What someone's face or initials stand on. */
fun groundOf(user: String) = Color.hsl(20f + (hueOf(user) / 2f).roundToInt(), 0.16f, 0.42f)

/** The robot a bot is drawn as, over the whole of what is drawn on; its aerial stands out above. */
fun DrawScope.robot(user: String, mouth: String = "_") = scale(size.width / 36f, pivot = Offset.Zero) {
    val ground = groundOf(user)
    drawLine(ground, Offset(18f, -4f), Offset(18f, 2f), 2.5f)
    drawCircle(ground, 3f, Offset(18f, -4.5f))
    drawCircle(ground, 18f, Offset(18f, 18f))
    for (e in BOT_EYES[hueOf(user) % BOT_EYES.size]) {
        drawRect(Color.White, Offset(e.x, e.y), Size(e.w, e.h), style = if (e.hollow) Stroke(2f) else Fill)
    }
    val open = BOT_MOUTH.getValue(mouth)
    drawRect(Color.White, Offset(13.5f, 24f - open / 2), Size(9f, open))
}

/** Someone's picture; without one, their face, or their initials where [faces] is off. A bot is always a robot. */
@Composable
fun Avatar(server: Server?, user: String, size: Dp, modifier: Modifier = Modifier, speaking: Boolean = false, dim: Boolean = false, faces: Boolean = LocalFaces.current) {
    val member = server?.members?.get(user)
    val picture = if (member?.bot == true) null else picture(server, "avatar", member?.avatar)
    val calm = LocalCalm.current
    var frame by remember { mutableIntStateOf(-1) }
    LaunchedEffect(speaking, calm) {
        frame = -1
        while (speaking && !calm) {
            frame = (frame + 1) % TALKING.size
            delay(130)
        }
    }
    val mouth = if (frame < 0) "_" else TALKING[frame]
    val ground = groundOf(user)
    Box(
        modifier.size(size).alpha(if (dim) 0.45f else 1f)
            .then(if (speaking) Modifier.border(2.dp, look.accent, CircleShape).padding(3.dp) else Modifier),
        Alignment.Center,
    ) {
        if (member?.bot == true) return@Box Canvas(Modifier.fillMaxSize()) { robot(user, mouth) }
        Box(Modifier.fillMaxSize().clip(CircleShape).background(ground), Alignment.Center) {
            when {
                picture != null -> Image(picture, null, Modifier.fillMaxSize(), contentScale = ContentScale.Crop)
                else -> {
                    // Three signs side by side need a little less room each than two letters.
                    val points = with(LocalDensity.current) { max(10f, size.value * if (faces) 0.36f else 0.38f).dp.toSp() }
                    Say(
                        if (faces) faceOf(user, mouth) else initials(server?.nameOf(user) ?: user),
                        style = TextStyle(fontSize = points, lineHeight = 1.em, fontWeight = FontWeight.Medium, letterSpacing = if (faces) (-0.04).em else 0.em),
                        color = Color.White, lines = 1,
                    )
                }
            }
        }
    }
}
