package de.schatter.android.ui.settings

import androidx.compose.foundation.Canvas
import androidx.compose.foundation.background
import androidx.compose.foundation.border
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.FlowRow
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxHeight
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.selection.selectableGroup
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.remember
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.geometry.CornerRadius
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.geometry.Size
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.platform.LocalDensity
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.semantics.clearAndSetSemantics
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.selected
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.style.TextAlign
import androidx.compose.ui.unit.dp
import androidx.lifecycle.compose.collectAsStateWithLifecycle
import de.schatter.android.ui.Words
import de.schatter.android.ui.app
import de.schatter.android.ui.parts.Label
import de.schatter.android.ui.parts.Say
import de.schatter.android.ui.parts.Toggle
import de.schatter.android.ui.parts.press
import de.schatter.android.ui.t
import de.schatter.android.ui.theme.*
import kotlin.math.roundToInt

/** The names of the themes, by id. */
internal val ThemeName = mapOf(
    "moss-dark" to "settings.theme.mossDark", "moss-light" to "settings.theme.mossLight", "contrast-dark" to "settings.theme.contrastDark",
    "slate" to "settings.theme.slate", "paper" to "settings.theme.paper", "plum" to "settings.theme.plum",
    "tide" to "settings.theme.tide", "dawn" to "settings.theme.dawn", "oxblood" to "settings.theme.oxblood",
)

/** What a theme is called; one that has no words yet, by its English name. */
internal fun themeName(id: String): String =
    ThemeName[id]?.let { t(it) } ?: Themes.firstOrNull { it.id == id }?.name ?: t("settings.look.system")

/** The tab `look` of SettingsDialog.svelte. */
@Composable
internal fun LookPage() {
    val store = app.store
    val s by store.settings.collectAsStateWithLifecycle()
    SettingsFrame(t("settings.tab.look")) {
        Section {
            Choice(t("settings.language.label"), listOf("system" to t("settings.language.system")) + Words.languages, s.language) { id -> store.set { it.copy(language = id) } }
        }
        Section(t("settings.look.theme")) {
            Tiles(listOf("system") + Themes.map { it.id }) { id, wide ->
                Tile(id, s.theme == id || (id == "system" && Themes.none { it.id == s.theme }), { store.set { it.copy(theme = id) } }, wide)
            }
        }
        Section {
            val worn = look.worn
            Toggle(
                plain(t("settings.look.accent")), s.accent != null,
                // It starts where the theme's is, so switching it on changes nothing yet.
                { on -> store.set { it.copy(accent = if (on) Accent(worn.h.roundToInt().toDouble() % 360, worn.c) else null) } },
                hint = t("settings.look.accentTip"),
            )
            Picks(s.accent) { pick -> store.set { it.copy(accent = pick) } }
            s.accent?.let { own -> OwnAccent(own) { new -> store.set { it.copy(accent = new) } } }
        }
        Section {
            Toggle(t("settings.look.faces"), s.faces, { on -> store.set { it.copy(faces = on) } })
            Toggle(t("settings.look.lessMotion"), s.lessMotion, { on -> store.set { it.copy(lessMotion = on) } })
        }
    }
}

/** Side by side, three to a row; two where the writing is large. */
@Composable
private fun Tiles(ids: List<String>, tile: @Composable (String, Modifier) -> Unit) {
    val across = if (LocalDensity.current.fontScale > 1.3f) 2 else 3
    Column(Modifier.selectableGroup(), Arrangement.spacedBy(S2)) {
        for (row in ids.chunked(across)) Row(Modifier.fillMaxWidth(), Arrangement.spacedBy(S2)) {
            for (id in row) tile(id, Modifier.weight(1f))
            repeat(across - row.size) { Box(Modifier.weight(1f)) }
        }
    }
}

@Composable
private fun Tile(id: String, on: Boolean, onClick: () -> Unit, modifier: Modifier) = Column(
    modifier.press(onClick, role = Role.RadioButton).semantics { selected = on },
    Arrangement.spacedBy(S1), Alignment.CenterHorizontally,
) {
    val palettes = remember(id) { if (id == "system") listOf("moss-dark", "moss-light").map { paletteOf(it, true) } else listOf(paletteOf(id, true)) }
    // The ring of the chosen one stands clear of the picture, so that it is seen on every ground.
    Box(Modifier.border(2.dp, if (on) look.text2 else Color.Transparent, RoundedCornerShape(RadiusS + 4.dp)).padding(4.dp)) {
        Row(Modifier.fillMaxWidth().height(56.dp).clip(RoundedCornerShape(RadiusS)).border(1.dp, look.ring, RoundedCornerShape(RadiusS))) {
            for (p in palettes) Miniature(p, whole = palettes.size == 1, Modifier.weight(1f))
        }
    }
    Say(themeName(id), Modifier.padding(horizontal = 2.dp).padding(bottom = S1), Small, if (on) look.text else look.text2, TextAlign.Center, 2)
}

/** A small picture of a theme: rail, side and main surface, a line of writing and its accent. */
@Composable
private fun Miniature(p: Palette, whole: Boolean, modifier: Modifier) {
    val accent = remember(p) { Look(p).accent }
    Canvas(modifier.fillMaxHeight().clearAndSetSemantics { }) {
        drawRect(p.surface)
        val rail = if (whole) size.width * 0.1f else 0f
        val side = if (whole) size.width * 0.24f else 0f
        drawRect(p.surfaceRail, size = size.copy(width = rail))
        drawRect(p.surfaceSide, Offset(rail, 0f), size.copy(width = side))
        val x = rail + side + S2.toPx()
        val room = size.width - x - S2.toPx()
        fun bar(color: Color, up: Float, wide: Float, high: Float) = drawRoundRect(
            color, Offset(x, size.height - up - high), Size(room * wide, high),
            CornerRadius(high / 2),
        )
        bar(accent, S2.toPx(), 0.4f, 8.dp.toPx())
        bar(p.text2, S2.toPx() + 8.dp.toPx() + S1.toPx(), 0.7f, 4.dp.toPx())
    }
}

/** Quick picks, each in the colour it would be in this theme. */
@Composable
private fun Picks(own: Accent?, onPick: (Accent) -> Unit) {
    val l = look
    val colours = remember(l.palette) { AccentPicks.map { l.palette.worn(it.second).color } }
    Column(verticalArrangement = Arrangement.spacedBy(S1)) {
        Label(t("settings.look.picks"))
        FlowRow(Modifier.fillMaxWidth().selectableGroup()) {
            for ((i, pick) in AccentPicks.withIndex()) {
                val on = own == pick.second
                Box(
                    Modifier.size(Touch).press({ onPick(pick.second) }, radius = Touch / 2, role = Role.RadioButton)
                        .semantics { selected = on; contentDescription = t(pick.first) }
                        .padding(5.dp).border(2.dp, if (on) l.text else Color.Transparent, CircleShape).padding(4.dp)
                        .clip(CircleShape).background(colours[i]),
                )
            }
        }
    }
}

/** Colour and strength of one's own, each above what it chooses from, and what comes of it. */
@Composable
private fun OwnAccent(own: Accent, onChange: (Accent) -> Unit) {
    val l = look
    Row(Modifier.fillMaxWidth().clearAndSetSemantics { }, Arrangement.spacedBy(S3), Alignment.CenterVertically) {
        Say(t("settings.look.preview"), Modifier.clip(RoundedCornerShape(RadiusS)).background(l.accent).padding(horizontal = S3, vertical = S1), color = l.onAccent)
        Say(t("settings.look.preview"), color = l.accent)
    }
    // Theme.kt may move the lightness of a strong colour, so each is worked out rather than mixed.
    val hues = remember(l.palette, own.chroma) { List(25) { l.palette.worn(Accent(it * 15.0, own.chroma)).color } }
    val strengths = remember(l.palette, own.hue) { List(7) { l.palette.worn(Accent(own.hue, ACCENT_MAX * it / 6)).color } }
    Column {
        Label(t("settings.look.colour"))
        Slider(t("settings.look.colour"), own.hue.toFloat(), 0f..359f, 1f, "${own.hue.roundToInt()}°", { onChange(own.copy(hue = it.roundToInt().toDouble())) }, colours = hues)
    }
    Column {
        Label(t("settings.look.strength"))
        Slider(
            t("settings.look.strength"), own.chroma.toFloat(), 0f..ACCENT_MAX.toFloat(), 0.005f, "${(own.chroma / ACCENT_MAX * 100).roundToInt()} %",
            { onChange(own.copy(chroma = (it * 1000).roundToInt() / 1000.0)) }, colours = strengths,
        )
    }
    Hint(t("settings.look.accentHint"))
}
