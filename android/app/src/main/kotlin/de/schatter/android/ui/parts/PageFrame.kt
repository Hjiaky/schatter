package de.schatter.android.ui.parts

import androidx.activity.compose.BackHandler
import androidx.compose.foundation.gestures.detectTapGestures
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.ColumnScope
import androidx.compose.foundation.layout.ExperimentalLayoutApi
import androidx.compose.foundation.layout.FlowRow
import androidx.compose.foundation.layout.PaddingValues
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.RowScope
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.safeDrawingPadding
import androidx.compose.foundation.layout.widthIn
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.LazyListScope
import androidx.compose.foundation.lazy.LazyListState
import androidx.compose.foundation.lazy.rememberLazyListState
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.verticalScroll
import androidx.compose.runtime.Composable
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.input.pointer.pointerInput
import androidx.compose.ui.platform.LocalDensity
import androidx.compose.ui.semantics.LiveRegionMode
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.semantics.heading
import androidx.compose.ui.semantics.liveRegion
import androidx.compose.ui.semantics.paneTitle
import androidx.compose.ui.semantics.selected
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.state.ToggleableState
import androidx.compose.ui.semantics.toggleableState
import androidx.compose.ui.unit.dp
import de.schatter.android.ui.app
import de.schatter.android.ui.t
import de.schatter.android.ui.theme.*

// What a page of settings is made of: the frame, its sections, and the lines in them.

/** As wide as a line can be read; on a tablet the page stands in the middle. */
private val PageWidth = 640.dp

/**
 * A page: its [title], the way back, and what is in it, which scrolls. [foot] stays in view below,
 * above the keyboard: what a form is finished with. A page inside another (one entry of a list)
 * is the same with an [onBack] of its own, which the phone's own back goes by too.
 */
@Composable
fun PageFrame(
    title: String,
    onBack: () -> Unit = app.nav::back,
    actions: @Composable RowScope.() -> Unit = {},
    foot: (@Composable ColumnScope.() -> Unit)? = null,
    content: @Composable ColumnScope.() -> Unit,
) = Frame(title, onBack, actions, foot) {
    Column(
        Modifier.fillMaxSize().verticalScroll(rememberScrollState()).padding(horizontal = S4).padding(top = S3, bottom = S6),
        Arrangement.spacedBy(S6), content = content,
    )
}

/** [PageFrame] for what can be long: only the entries in view are made. */
@Composable
fun PageList(
    title: String,
    onBack: () -> Unit = app.nav::back,
    actions: @Composable RowScope.() -> Unit = {},
    foot: (@Composable ColumnScope.() -> Unit)? = null,
    state: LazyListState = rememberLazyListState(),
    content: LazyListScope.() -> Unit,
) = Frame(title, onBack, actions, foot) {
    LazyColumn(Modifier.fillMaxSize(), state, contentPadding = PaddingValues(start = S4, end = S4, top = S3, bottom = S6), content = content)
}

@Composable
private fun Frame(title: String, onBack: () -> Unit, actions: @Composable RowScope.() -> Unit, foot: (@Composable ColumnScope.() -> Unit)?, inside: @Composable () -> Unit) {
    BackHandler(onBack = onBack)
    Column(
        // A finger beside the controls is not for the chat below the page.
        Modifier.fillMaxSize().pointerInput(Unit) { detectTapGestures { } }.safeDrawingPadding().semantics { paneTitle = title },
        horizontalAlignment = Alignment.CenterHorizontally,
    ) {
        Bar {
            IconButton("left", t("android.back"), onBack)
            Say(title, Modifier.weight(1f).padding(horizontal = S1).semantics { heading() }, BodyStrong, lines = 1)
            actions()
        }
        Box(Modifier.weight(1f).widthIn(max = PageWidth).fillMaxWidth()) { inside() }
        if (foot != null) Column(Modifier.widthIn(max = PageWidth).fillMaxWidth().padding(horizontal = S4, vertical = S3), Arrangement.spacedBy(S2), content = foot)
    }
}

/** The name of a section, for a [PageList] too, where a section cannot be put around its entries. */
@Composable
fun Heading(text: String, modifier: Modifier = Modifier) = Say(text, modifier.semantics { heading() }, SmallStrong, look.text2)

/** What belongs together on a page, under its name; [hint] explains it. */
@Composable
fun Section(title: String?, modifier: Modifier = Modifier, hint: String? = null, content: @Composable ColumnScope.() -> Unit) =
    Column(modifier.fillMaxWidth(), Arrangement.spacedBy(S2)) {
        if (title != null) Heading(title)
        if (hint != null) Hint(hint)
        content()
    }

/** A sentence that explains. */
@Composable
fun Hint(text: String, modifier: Modifier = Modifier) = Say(text, modifier, Small, look.text3)

/** What went wrong; read out when it comes. */
@Composable
fun Wrong(text: String, modifier: Modifier = Modifier) =
    Say(text, modifier.semantics { liveRegion = LiveRegionMode.Polite }, Small, look.danger, lines = 8)

/** A line that leads further: what it is, and below that what it is now. */
@Composable
fun Line(
    text: String,
    onClick: () -> Unit,
    hint: String? = null,
    enabled: Boolean = true,
    lead: @Composable (() -> Unit)? = null,
) = Row(
    Modifier.fillMaxWidth().press(onClick, enabled).heightIn(min = Touch).padding(vertical = S2),
    Arrangement.spacedBy(S3), Alignment.CenterVertically,
) {
    lead?.invoke()
    Column(Modifier.weight(1f)) {
        Say(text, lines = 3)
        if (hint != null) Say(hint, style = Small, color = look.text3, lines = 3)
    }
    Icon("right", size = 16.dp, color = look.text3)
}

/** A line that is on or off by a tick: one of several ([one]: and only one of them). */
@Composable
fun Tick(
    text: String,
    on: Boolean,
    onClick: () -> Unit,
    hint: String? = null,
    one: Boolean = false,
    enabled: Boolean = true,
    lead: @Composable (() -> Unit)? = null,
) = Row(
    Modifier.fillMaxWidth().press(onClick, enabled, role = if (one) Role.RadioButton else Role.Checkbox)
        .semantics { if (one) selected = on else toggleableState = ToggleableState(on) }
        .heightIn(min = Touch).padding(vertical = S2),
    Arrangement.spacedBy(S3), Alignment.CenterVertically,
) {
    lead?.invoke()
    Column(Modifier.weight(1f)) {
        Say(text, color = if (on || !one) look.text else look.text2, lines = 3)
        if (hint != null) Say(hint, style = Small, color = look.text3)
    }
    Box(Modifier.heightIn(min = 20.dp).widthIn(min = 20.dp)) { if (on) Icon("check", color = look.accent) }
}

/** One of a few, as chips that go on in the next line where there is no room. */
@OptIn(ExperimentalLayoutApi::class)
@Composable
fun <T> Chips(options: List<Pair<T, String>>, chosen: T, onChoose: (T) -> Unit, modifier: Modifier = Modifier, enabled: Boolean = true) =
    FlowRow(modifier.fillMaxWidth(), Arrangement.spacedBy(S2), Arrangement.spacedBy(S2)) {
        for ((value, text) in options) {
            val on = value == chosen
            Box(
                Modifier.press({ onChoose(value) }, enabled, ground = if (on) look.chipOn else look.fill, role = Role.RadioButton)
                    .semantics { selected = on }.heightIn(min = Touch).padding(horizontal = S3),
                Alignment.Center,
            ) { Say(text, color = if (on) look.text else look.text2, lines = 2) }
        }
    }

/**
 * Two buttons side by side, or one above the other where large letters leave no room. The first is
 * the main one, on the right or on top; with [inOrder] none is, and the first comes first.
 */
@Composable
fun TwoButtons(first: @Composable (Modifier) -> Unit, second: @Composable (Modifier) -> Unit, inOrder: Boolean = false) {
    if (LocalDensity.current.fontScale > 1.25f) Column(Modifier.fillMaxWidth(), Arrangement.spacedBy(S2)) {
        first(Modifier.fillMaxWidth())
        second(Modifier.fillMaxWidth())
    } else Row(Modifier.fillMaxWidth(), Arrangement.spacedBy(S3)) {
        (if (inOrder) first else second)(Modifier.weight(1f))
        (if (inOrder) second else first)(Modifier.weight(1f))
    }
}
