package de.schatter.android.ui.parts

import androidx.compose.foundation.Canvas
import androidx.compose.foundation.background
import androidx.compose.foundation.border
import androidx.compose.foundation.clickable
import androidx.compose.foundation.combinedClickable
import androidx.compose.foundation.interaction.MutableInteractionSource
import androidx.compose.foundation.interaction.collectIsFocusedAsState
import androidx.compose.foundation.interaction.collectIsPressedAsState
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.RowScope
import androidx.compose.foundation.layout.defaultMinSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.offset
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.foundation.text.BasicText
import androidx.compose.foundation.text.BasicTextField
import androidx.compose.foundation.text.KeyboardActions
import androidx.compose.foundation.text.KeyboardOptions
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.remember
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.alpha
import androidx.compose.ui.draw.clip
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.Path
import androidx.compose.ui.graphics.SolidColor
import androidx.compose.ui.graphics.StrokeCap
import androidx.compose.ui.graphics.StrokeJoin
import androidx.compose.ui.graphics.drawscope.Stroke
import androidx.compose.ui.graphics.drawscope.scale
import androidx.compose.ui.graphics.vector.PathParser
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.selected
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.semantics.toggleableState
import androidx.compose.ui.state.ToggleableState
import androidx.compose.ui.semantics.password
import androidx.compose.ui.text.TextStyle
import androidx.compose.ui.text.input.PasswordVisualTransformation
import androidx.compose.ui.text.input.VisualTransformation
import androidx.compose.ui.text.style.TextAlign
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.Dp
import androidx.compose.ui.unit.dp
import de.schatter.android.ui.theme.*

// The shared parts (client/src/controls.css): what a control looks like is decided here, once.

@Composable
fun Say(
    text: String,
    modifier: Modifier = Modifier,
    style: TextStyle = Body,
    color: Color = look.text,
    align: TextAlign = TextAlign.Unspecified,
    lines: Int = Int.MAX_VALUE,
) = BasicText(text, modifier, style.copy(color = color, textAlign = align), overflow = TextOverflow.Ellipsis, maxLines = lines)

private val paths = HashMap<String, Path>()

/** An icon of the web client by its name there ([IconPaths]). Say what it does on the control around it. */
@Composable
fun Icon(name: String, modifier: Modifier = Modifier, size: Dp = 20.dp, color: Color = look.text2) {
    val path = remember(name) { paths.getOrPut(name) { PathParser().parsePathString(IconPaths.getValue(name)).toPath() } }
    Canvas(modifier.size(size)) {
        scale(this.size.width / 24f, pivot = androidx.compose.ui.geometry.Offset.Zero) {
            drawPath(path, color, style = Stroke(1.6f, cap = StrokeCap.Round, join = StrokeJoin.Round))
        }
    }
}

/** Something one can press that shows it by its ground. */
@Composable
fun Modifier.press(
    onClick: () -> Unit,
    enabled: Boolean = true,
    radius: Dp = RadiusS,
    ground: Color = Color.Transparent,
    pressed: Color = look.fillHover,
    label: String? = null,
    role: Role = Role.Button,
    onLong: (() -> Unit)? = null,
    /** Whether what cannot be pressed is dimmed as a whole; else it says so itself. */
    dims: Boolean = true,
): Modifier {
    val source = remember { MutableInteractionSource() }
    val down by source.collectIsPressedAsState()
    return this
        // The ground fades too, or a button that cannot be pressed looks as if it could.
        .alpha(if (enabled || !dims) 1f else 0.5f)
        .clip(RoundedCornerShape(radius))
        .background(if (down && enabled) pressed else ground)
        .combinedClickable(source, indication = null, enabled = enabled, role = role, onLongClick = onLong, onClick = onClick)
        .then(if (label != null) Modifier.semantics { contentDescription = label } else Modifier)
}

enum class Kind { PLAIN, PRIMARY, DANGER, QUIET }

@Composable
fun Button(
    text: String,
    onClick: () -> Unit,
    modifier: Modifier = Modifier,
    kind: Kind = Kind.PLAIN,
    enabled: Boolean = true,
    icon: String? = null,
) {
    val l = look
    val (ground, ink) = when (kind) {
        Kind.PLAIN -> l.fill to l.text
        Kind.PRIMARY -> l.accent to l.onAccent
        Kind.DANGER -> l.dangerSoft to l.danger
        Kind.QUIET -> Color.Transparent to l.text2
    }
    val pressed = when (kind) {
        Kind.PRIMARY -> l.accentStrong
        Kind.DANGER -> l.danger.copy(alpha = 0.28f)
        else -> l.fillHover
    }
    Row(
        modifier.press(onClick, enabled, ground = ground, pressed = pressed).heightIn(min = HControl).padding(horizontal = S4, vertical = S1),
        horizontalArrangement = Arrangement.spacedBy(S2, Alignment.CenterHorizontally),
        verticalAlignment = Alignment.CenterVertically,
    ) {
        if (icon != null) Icon(icon, color = ink)
        // Two lines: with large writing one does not hold a sentence.
        Say(text, color = ink, align = TextAlign.Center, lines = 2)
    }
}

/** An icon one can press. [label] says what it does, to whoever cannot see it. */
@Composable
fun IconButton(
    name: String,
    label: String,
    onClick: () -> Unit,
    modifier: Modifier = Modifier,
    color: Color = look.text2,
    enabled: Boolean = true,
    size: Dp = 20.dp,
    onLong: (() -> Unit)? = null,
) = Box(modifier.size(Touch).press(onClick, enabled, label = label, onLong = onLong), Alignment.Center) { Icon(name, size = size, color = color) }

@Composable
fun Label(text: String, modifier: Modifier = Modifier) = Say(text, modifier, Small, look.text3)

/** A line of text to write in. With [label] it is a field with its name above; [secret]: what is in it is not shown. */
@Composable
fun Field(
    value: String,
    onChange: (String) -> Unit,
    modifier: Modifier = Modifier,
    label: String? = null,
    placeholder: String = "",
    lines: Int = 1,
    keyboard: KeyboardOptions = KeyboardOptions.Default,
    actions: KeyboardActions = KeyboardActions.Default,
    style: TextStyle = Body,
    enabled: Boolean = true,
    secret: Boolean = false,
) = Column(modifier, Arrangement.spacedBy(S2)) {
    if (label != null) Label(label)
    val source = remember { MutableInteractionSource() }
    val focused by source.collectIsFocusedAsState()
    val l = look
    BasicTextField(
        value, onChange,
        Modifier.fillMaxWidth().semantics { contentDescription = label ?: placeholder; if (secret) password() },
        enabled = enabled,
        visualTransformation = if (secret) PasswordVisualTransformation() else VisualTransformation.None,
        textStyle = style.copy(color = l.text),
        keyboardOptions = keyboard, keyboardActions = actions,
        singleLine = lines == 1, maxLines = lines,
        interactionSource = source, cursorBrush = SolidColor(l.accent),
        decorationBox = { inner ->
            Box(
                Modifier.clip(RoundedCornerShape(RadiusS)).background(l.fill)
                    .border(2.dp, if (focused) l.accent else Color.Transparent, RoundedCornerShape(RadiusS))
                    .heightIn(min = HControl).padding(horizontal = S3, vertical = S2),
                Alignment.CenterStart,
            ) {
                if (value.isEmpty()) Say(placeholder, style = style, color = l.text3, lines = 1)
                inner()
            }
        },
    )
}

/** How many: unread mentions on a server or a channel; [more]: at least. */
@Composable
fun Count(n: Int, modifier: Modifier = Modifier, more: Boolean = false) {
    if (n <= 0) return
    Box(modifier.defaultMinSize(HCount, HCount).clip(CircleShape).background(look.accent).padding(horizontal = 5.dp), Alignment.Center) {
        Say(if (n > 99) "99+" else if (more) "$n+" else n.toString(), style = SmallStrong.copy(lineHeight = SmallStrong.fontSize), color = look.onAccent, lines = 1)
    }
}

/** Something new, without a number. */
@Composable
fun Dot(modifier: Modifier = Modifier, color: Color = look.accent) = Box(modifier.size(6.dp).clip(CircleShape).background(color))

/** Whether something is on, and the sentence it belongs to; the whole line switches it. */
@Composable
fun Toggle(text: String, on: Boolean, onChange: (Boolean) -> Unit, modifier: Modifier = Modifier, hint: String? = null, enabled: Boolean = true) {
    val l = look
    Row(
        modifier.fillMaxWidth().press({ onChange(!on) }, enabled, role = Role.Switch).semantics { toggleableState = ToggleableState(on) }.heightIn(min = Touch).padding(vertical = S2),
        Arrangement.spacedBy(S4), Alignment.CenterVertically,
    ) {
        Column(Modifier.weight(1f)) {
            Say(text)
            if (hint != null) Say(hint, style = Small, color = l.text3)
        }
        Box(Modifier.size(40.dp, 24.dp).clip(CircleShape).background(if (on) l.accent else l.fillHover)) {
            Box(Modifier.offset(if (on) 19.dp else 3.dp, 3.dp).size(18.dp).clip(CircleShape).background(if (on) l.onAccent else l.text3))
        }
    }
}

/** One of a few, all in view. */
@Composable
fun <T> Segments(options: List<Pair<T, String>>, chosen: T, onChoose: (T) -> Unit, modifier: Modifier = Modifier) {
    val l = look
    Row(modifier.fillMaxWidth().clip(RoundedCornerShape(RadiusS)).background(l.fill).padding(S1), Arrangement.spacedBy(S1)) {
        for ((value, text) in options) {
            val on = value == chosen
            Box(
                Modifier.weight(1f).press({ onChoose(value) }, radius = RadiusXs, ground = if (on) l.surface else Color.Transparent, role = Role.RadioButton).semantics { selected = on }.heightIn(min = 36.dp),
                Alignment.Center,
            ) { Say(text, style = Small, color = if (on) l.text else l.text2, align = TextAlign.Center, lines = 2) }
        }
    }
}

/** The bar at the top of a screen. */
@Composable
fun Bar(modifier: Modifier = Modifier, content: @Composable RowScope.() -> Unit) =
    Row(modifier.fillMaxWidth().height(HBar).padding(horizontal = S1), verticalAlignment = Alignment.CenterVertically, content = content)
