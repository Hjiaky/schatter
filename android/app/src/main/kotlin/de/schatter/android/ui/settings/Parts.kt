package de.schatter.android.ui.settings

import androidx.compose.foundation.Canvas
import androidx.compose.foundation.background
import androidx.compose.foundation.gestures.detectHorizontalDragGestures
import androidx.compose.foundation.gestures.detectTapGestures
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.ColumnScope
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.WindowInsets
import androidx.compose.foundation.layout.WindowInsetsSides
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.ime
import androidx.compose.foundation.layout.navigationBars
import androidx.compose.foundation.layout.only
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.safeDrawing
import androidx.compose.foundation.layout.union
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.layout.widthIn
import androidx.compose.foundation.layout.windowInsetsPadding
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.selection.selectableGroup
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.foundation.text.BasicText
import androidx.compose.foundation.verticalScroll
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberUpdatedState
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.geometry.CornerRadius
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.geometry.Size
import androidx.compose.ui.graphics.Brush
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.drawscope.DrawScope
import androidx.compose.ui.input.pointer.pointerInput
import androidx.compose.ui.platform.LocalDensity
import androidx.compose.ui.semantics.LiveRegionMode
import androidx.compose.ui.semantics.ProgressBarRangeInfo
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.heading
import androidx.compose.ui.semantics.liveRegion
import androidx.compose.ui.semantics.progressBarRangeInfo
import androidx.compose.ui.semantics.selected
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.semantics.setProgress
import androidx.compose.ui.semantics.stateDescription
import androidx.compose.ui.text.LinkAnnotation
import androidx.compose.ui.text.SpanStyle
import androidx.compose.ui.text.TextLinkStyles
import androidx.compose.ui.text.TextStyle
import androidx.compose.ui.text.buildAnnotatedString
import androidx.compose.ui.text.style.TextDecoration
import androidx.compose.ui.text.withLink
import androidx.compose.ui.text.withStyle
import androidx.compose.ui.unit.Dp
import androidx.compose.ui.unit.dp
import de.schatter.android.ui.app
import de.schatter.android.ui.parts.Bar
import de.schatter.android.ui.parts.Icon
import de.schatter.android.ui.parts.IconButton
import de.schatter.android.ui.parts.Label
import de.schatter.android.ui.parts.Say
import de.schatter.android.ui.parts.Segments
import de.schatter.android.ui.parts.press
import de.schatter.android.ui.t
import de.schatter.android.ui.theme.*
import kotlin.math.roundToInt

// What the pages of the settings are made of, beside the parts every screen has (ui/parts).

/** A page: its name and the way back above, and what scrolls under it. On a wide screen it stays as wide as one reads. */
@Composable
internal fun SettingsFrame(title: String, scrolls: Boolean = true, content: @Composable ColumnScope.() -> Unit) {
    val nav = app.nav
    Column(
        Modifier.fillMaxSize().windowInsetsPadding(WindowInsets.safeDrawing.only(WindowInsetsSides.Top + WindowInsetsSides.Horizontal)),
        horizontalAlignment = Alignment.CenterHorizontally,
    ) {
        Bar(Modifier.widthIn(max = WIDE)) {
            IconButton("left", t("android.back"), nav::back)
            Say(title, Modifier.weight(1f).padding(start = S1).semantics { heading() }, BodyStrong, lines = 1)
        }
        val under = Modifier.weight(1f).widthIn(max = WIDE).fillMaxWidth()
        val below = WindowInsets.navigationBars.union(WindowInsets.ime)
        if (scrolls) {
            Column(
                under.verticalScroll(rememberScrollState()).padding(horizontal = S4).windowInsetsPadding(below).padding(top = S2, bottom = S6),
                Arrangement.spacedBy(S6), content = content,
            )
        } else {
            Column(under, content = content)
        }
    }
}

private val WIDE = 640.dp

/** What belongs together, with its name where it has one. */
@Composable
internal fun Section(title: String? = null, content: @Composable ColumnScope.() -> Unit) = Column(Modifier.fillMaxWidth(), Arrangement.spacedBy(S3)) {
    if (title != null) Say(title, Modifier.semantics { heading() }, BodyStrong)
    content()
}

@Composable
internal fun Hint(text: String, modifier: Modifier = Modifier) = Say(text, modifier, Small, look.text3)

@Composable
internal fun Wrong(text: String, modifier: Modifier = Modifier) = Say(text, modifier, Small, look.danger)

/** A line that opens something: what it is, what it is set to, and an arrow. */
@Composable
internal fun Opens(text: String, onClick: () -> Unit, modifier: Modifier = Modifier, icon: String? = null, now: String? = null, first: @Composable (() -> Unit)? = null) = Row(
    modifier.fillMaxWidth().press(onClick).heightIn(min = 56.dp).padding(vertical = S2),
    Arrangement.spacedBy(S4), Alignment.CenterVertically,
) {
    // As wide as a face, so that lines with one and with the other stand under each other.
    if (first != null) first() else if (icon != null) Box(Modifier.width(40.dp), Alignment.Center) { Icon(icon) }
    Column(Modifier.weight(1f)) {
        Say(text)
        if (now != null) Say(now, style = Small, color = look.text3, lines = 2)
    }
    Icon("right", color = look.text3)
}

/** One of a few, side by side; under each other where the writing is so large that words would be cut in two. */
@Composable
internal fun <T> Choice(label: String, options: List<Pair<T, String>>, chosen: T, onChoose: (T) -> Unit) = Column(verticalArrangement = Arrangement.spacedBy(S2)) {
    Label(label)
    if (LocalDensity.current.fontScale <= 1.3f) return@Column Segments(options, chosen, onChoose)
    val l = look
    Column(Modifier.fillMaxWidth().selectableGroup().clip(RoundedCornerShape(RadiusS)).background(l.fill).padding(S1), Arrangement.spacedBy(S1)) {
        for ((value, text) in options) {
            val on = value == chosen
            Say(
                text, Modifier.fillMaxWidth().press({ onChoose(value) }, radius = RadiusXs, ground = if (on) l.surface else Color.Transparent, role = Role.RadioButton)
                    .semantics { selected = on }.heightIn(min = Touch).padding(horizontal = S3, vertical = S2),
                color = if (on) l.text else l.text2,
            )
        }
    }
}

/** `<name>words</name>` in a text of the web client, without the names. */
internal fun plain(text: String): String = TAG.replace(text) { it.groupValues[2] }

private val TAG = Regex("""<(\w+)>(.*?)</\1>""")

/** What a marked place in a text is: written so, a way out, or a word with an explanation. */
internal sealed interface Mark {
    data class Written(val style: SpanStyle) : Mark
    data class Link(val to: String) : Mark
    /** Term.svelte: a tap on the word shows [text] under the sentence, and takes it away again. */
    data class Tip(val text: String) : Mark
}

/** A text of the web client with places marked in it (T.svelte). One that [marks] does not name is its plain words. */
@Composable
internal fun Marked(text: String, marks: Map<String, Mark>, modifier: Modifier = Modifier, style: TextStyle = Small, color: Color = look.text3) {
    val l = look
    var tip by remember(text) { mutableStateOf<String?>(null) }
    val drawn = buildAnnotatedString {
        fun words(words: String, mark: Mark?) {
            when (mark) {
                is Mark.Written -> withStyle(mark.style) { append(words) }
                is Mark.Link -> withLink(LinkAnnotation.Url(mark.to, underlined(l.accent))) { append(words) }
                is Mark.Tip -> withLink(LinkAnnotation.Clickable("tip", underlined(l.text2)) { tip = if (tip == mark.text) null else mark.text }) { append(words) }
                null -> append(words)
            }
        }
        var at = 0
        for (m in TAG.findAll(text)) {
            append(text.substring(at, m.range.first))
            words(m.groupValues[2], marks[m.groupValues[1]])
            at = m.range.last + 1
        }
        append(text.substring(at))
    }
    Column(modifier, Arrangement.spacedBy(S2)) {
        BasicText(drawn, style = style.copy(color = color))
        tip?.let {
            Say(
                it, Modifier.fillMaxWidth().clip(RoundedCornerShape(RadiusS)).background(l.fill).padding(horizontal = S3, vertical = S2)
                    .semantics { liveRegion = LiveRegionMode.Polite },
                Small, l.text2,
            )
        }
    }
}

private fun underlined(color: Color) = TextLinkStyles(SpanStyle(color = color, textDecoration = TextDecoration.Underline))

/**
 * Something set by sliding: a finger along it, a tap on it, or a screen reader's steps.
 * [says]: the value in words. It [draw]s itself with where it stands, from 0 to 1; the way
 * begins and ends [inset] from its edges.
 */
@Composable
internal fun Slides(
    label: String, value: Float, range: ClosedFloatingPointRange<Float>, step: Float, says: String,
    onChange: (Float) -> Unit, modifier: Modifier = Modifier, onDone: () -> Unit = {}, inset: Dp = 0.dp,
    draw: DrawScope.(Float) -> Unit,
) {
    val span = range.endInclusive - range.start
    val change by rememberUpdatedState(onChange)
    val done by rememberUpdatedState(onDone)
    fun stepped(v: Float) = (range.start + ((v - range.start) / step).roundToInt() * step).coerceIn(range)
    val edge = with(LocalDensity.current) { inset.toPx() }
    fun at(x: Float, width: Int) = stepped(range.start + ((x - edge) / (width - 2 * edge)).coerceIn(0f, 1f) * span)
    Box(
        modifier.fillMaxWidth().height(Touch)
            .semantics {
                contentDescription = label
                stateDescription = says
                progressBarRangeInfo = ProgressBarRangeInfo(value.coerceIn(range), range, ((span / step).roundToInt() - 1).coerceAtLeast(0))
                setProgress { to -> change(stepped(to)); done(); true }
            }
            .pointerInput(range, step) {
                detectTapGestures { change(at(it.x, size.width)); done() }
            }
            .pointerInput(range, step) {
                detectHorizontalDragGestures(onDragEnd = { done() }) { p, _ -> p.consume(); change(at(p.position.x, size.width)) }
            },
    ) {
        Canvas(Modifier.fillMaxSize()) { draw(((value - range.start) / span).coerceIn(0f, 1f)) }
    }
}

private val KNOB = 10.dp

/** A slider: a bar, filled up to its knob. With [colours] the bar shows what is chosen from instead. */
@Composable
internal fun Slider(
    label: String, value: Float, range: ClosedFloatingPointRange<Float>, step: Float, says: String,
    onChange: (Float) -> Unit, modifier: Modifier = Modifier, onDone: () -> Unit = {}, colours: List<Color>? = null,
) {
    val l = look
    Slides(label, value, range, step, says, onChange, modifier, onDone, KNOB) { at ->
        val high = (if (colours == null) 4.dp else 10.dp).toPx()
        val knob = KNOB.toPx()
        val top = center.y - high / 2
        val round = CornerRadius(high / 2)
        val x = knob + (size.width - 2 * knob) * at
        if (colours == null) {
            drawRoundRect(l.fillHover, Offset(0f, top), Size(size.width, high), round)
            drawRoundRect(l.accent, Offset(0f, top), Size(x, high), round)
        } else {
            drawRoundRect(Brush.horizontalGradient(colours, knob, size.width - knob), Offset(0f, top), Size(size.width, high), round)
            drawCircle(l.surface, knob + 3.dp.toPx(), Offset(x, center.y))
        }
        drawCircle(if (colours == null) l.accent else l.text, knob, Offset(x, center.y))
    }
}
