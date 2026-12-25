package de.schatter.android.ui.chat

import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.ExperimentalLayoutApi
import androidx.compose.foundation.layout.FlowRow
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.widthIn
import androidx.compose.runtime.Composable
import androidx.compose.runtime.Immutable
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.drawWithContent
import androidx.compose.ui.geometry.CornerRadius
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.geometry.Size
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.PathEffect
import androidx.compose.ui.graphics.drawscope.Stroke
import androidx.compose.ui.semantics.hideFromAccessibility
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.semantics.selected
import androidx.compose.ui.unit.dp
import de.schatter.android.core.Message
import de.schatter.android.ui.parts.Icon
import de.schatter.android.ui.parts.Say
import de.schatter.android.ui.parts.press
import de.schatter.android.ui.t
import de.schatter.android.ui.theme.*
import de.schatter.android.ui.tn

/** One emoji under a message: how many gave it, and whether one is among them. */
@Immutable
data class Chip(val emoji: String, val n: Int, val me: Boolean)

/**
 * The reactions of [message] as they are counted here once it is known who gave them ([by]);
 * until then as the server counts. They keep their places; what nobody signed is gone.
 */
fun chips(message: Message, by: Map<String, List<String>>?, me: String?): List<Chip> =
    if (by == null) message.reactions.filter { it.n > 0 }.map { Chip(it.e, it.n, it.me) }
    else (message.reactions.map { it.e } + by.keys).distinct().mapNotNull { e -> by[e]?.takeIf { it.isNotEmpty() }?.let { Chip(e, it.size, me in it) } }

/**
 * Reactions as chips. One that is one's own wears the accent; while the counts are the server's
 * word ([checked]), they have a broken edge. To a screen reader they belong to the row, which
 * reads them and has what they do among its actions.
 */
@OptIn(ExperimentalLayoutApi::class)
@Composable
fun ReactionChips(chips: List<Chip>, checked: Boolean, onToggle: ((Chip) -> Unit)?, onLong: () -> Unit, onAdd: (() -> Unit)?, modifier: Modifier = Modifier) {
    val l = look
    FlowRow(modifier, Arrangement.spacedBy(S1), Arrangement.spacedBy(S1)) {
        for (chip in chips) Row(
            Modifier.edge(if (!checked) l.text3 else if (chip.me) l.accent else Color.Transparent, broken = !checked)
                .press(
                    { onToggle?.invoke(chip) }, radius = HChip / 2, ground = if (chip.me) l.chipOn else l.fill, onLong = onLong,
                    label = tn("chat.reactionCount", chip.n, "emoji" to chip.emoji),
                )
                .semantics { selected = chip.me; hideFromAccessibility() }
                .height(HChip).padding(horizontal = 10.dp),
            Arrangement.spacedBy(6.dp), Alignment.CenterVertically,
        ) {
            Say(chip.emoji, Modifier.widthIn(max = 160.dp), lines = 1)
            Say(chip.n.toString(), style = Small, color = if (!checked) l.text3 else if (chip.me) l.text else l.text2, lines = 1)
        }
        if (onAdd != null) Row(
            Modifier.edge(Color.Transparent).press(onAdd, radius = HChip / 2, ground = l.fill, label = t("chat.reactionAdd"))
                .semantics { hideFromAccessibility() }.height(HChip).padding(horizontal = 10.dp),
            verticalAlignment = Alignment.CenterVertically,
        ) { Icon("smile", size = 16.dp, color = l.text3) }
    }
}

/** The hairline on a chip's edge, and around it a ring in the ground's colour that cuts it out of the row it rides on. */
@Composable
private fun Modifier.edge(color: Color, broken: Boolean = false): Modifier {
    val ground = look.surface
    return drawWithContent {
        val ring = 2.dp.toPx()
        drawRoundRect(ground, Offset(-ring, -ring), Size(size.width + 2 * ring, size.height + 2 * ring), CornerRadius(size.height / 2 + ring))
        drawContent()
        val line = 1.dp.toPx()
        val dash = if (broken) PathEffect.dashPathEffect(floatArrayOf(3.dp.toPx(), 3.dp.toPx())) else null
        drawRoundRect(
            color, Offset(line / 2, line / 2), Size(size.width - line, size.height - line), CornerRadius((size.height - line) / 2),
            Stroke(line, pathEffect = dash),
        )
    }
}
