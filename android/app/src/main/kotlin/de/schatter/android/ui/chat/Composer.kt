package de.schatter.android.ui.chat

import android.view.KeyEvent.FLAG_SOFT_KEYBOARD
import androidx.activity.compose.BackHandler
import androidx.compose.animation.core.animateFloatAsState
import androidx.compose.animation.core.snap
import androidx.compose.animation.core.tween
import androidx.compose.foundation.ExperimentalFoundationApi
import androidx.compose.foundation.background
import androidx.compose.foundation.border
import androidx.compose.foundation.content.ReceiveContentListener
import androidx.compose.foundation.content.consume
import androidx.compose.foundation.content.contentReceiver
import androidx.compose.foundation.horizontalScroll
import androidx.compose.foundation.interaction.MutableInteractionSource
import androidx.compose.foundation.interaction.collectIsFocusedAsState
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.ColumnScope
import androidx.compose.foundation.layout.ExperimentalLayoutApi
import androidx.compose.foundation.layout.FlowRow
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.RowScope
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.WindowInsets
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.ime
import androidx.compose.foundation.layout.imeAnimationTarget
import androidx.compose.foundation.layout.navigationBars
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.foundation.text.BasicText
import androidx.compose.foundation.text.BasicTextField
import androidx.compose.foundation.text.KeyboardOptions
import androidx.compose.foundation.text.input.InputTransformation
import androidx.compose.foundation.text.input.OutputTransformation
import androidx.compose.foundation.text.input.TextFieldLineLimits
import androidx.compose.foundation.text.input.delete
import androidx.compose.foundation.verticalScroll
import androidx.compose.runtime.Composable
import androidx.compose.runtime.DisposableEffect
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.key
import androidx.compose.runtime.mutableIntStateOf
import androidx.compose.runtime.mutableLongStateOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.runtime.snapshotFlow
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.draw.clipToBounds
import androidx.compose.ui.focus.FocusRequester
import androidx.compose.ui.focus.focusRequester
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.SolidColor
import androidx.compose.ui.input.key.Key
import androidx.compose.ui.input.key.KeyEvent
import androidx.compose.ui.input.key.KeyEventType
import androidx.compose.ui.input.key.isShiftPressed
import androidx.compose.ui.input.key.key
import androidx.compose.ui.input.key.onPreviewKeyEvent
import androidx.compose.ui.input.key.type
import androidx.compose.ui.layout.layout
import androidx.compose.ui.platform.LocalDensity
import androidx.compose.ui.platform.LocalFocusManager
import androidx.compose.ui.platform.LocalSoftwareKeyboardController
import androidx.compose.ui.platform.LocalWindowInfo
import androidx.compose.ui.platform.testTag
import androidx.compose.ui.semantics.LiveRegionMode
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.semantics.clearAndSetSemantics
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.liveRegion
import androidx.compose.ui.semantics.paneTitle
import androidx.compose.ui.semantics.selected
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.semantics.toggleableState
import androidx.compose.ui.state.ToggleableState
import androidx.compose.ui.text.SpanStyle
import androidx.compose.ui.text.buildAnnotatedString
import androidx.compose.ui.text.font.FontFamily
import androidx.compose.ui.text.font.FontStyle
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.input.KeyboardCapitalization
import androidx.compose.ui.text.withStyle
import androidx.compose.ui.unit.Constraints
import androidx.compose.ui.unit.dp
import androidx.lifecycle.Lifecycle
import androidx.lifecycle.compose.LifecycleEventEffect
import de.schatter.android.core.Limits
import de.schatter.android.core.Message
import de.schatter.android.core.Node
import de.schatter.android.core.Server
import de.schatter.android.core.isEncrypted
import de.schatter.android.core.isGone
import de.schatter.android.ui.Nav
import de.schatter.android.ui.Place
import de.schatter.android.ui.Standing
import de.schatter.android.ui.Stands
import de.schatter.android.ui.Words
import de.schatter.android.ui.app
import de.schatter.android.ui.parts.Avatar
import de.schatter.android.ui.parts.Button
import de.schatter.android.ui.parts.Chips
import de.schatter.android.ui.parts.Icon
import de.schatter.android.ui.parts.IconButton
import de.schatter.android.ui.parts.Label
import de.schatter.android.ui.parts.Say
import de.schatter.android.ui.parts.press
import de.schatter.android.ui.server.mends
import de.schatter.android.ui.shell.dmHindrance
import de.schatter.android.ui.standing
import de.schatter.android.ui.t
import de.schatter.android.ui.theme.Body
import de.schatter.android.ui.theme.DUR
import de.schatter.android.ui.theme.HChip
import de.schatter.android.ui.theme.LocalCalm
import de.schatter.android.ui.theme.Mono
import de.schatter.android.ui.theme.Radius
import de.schatter.android.ui.theme.RadiusS
import de.schatter.android.ui.theme.S1
import de.schatter.android.ui.theme.S2
import de.schatter.android.ui.theme.S3
import de.schatter.android.ui.theme.S4
import de.schatter.android.ui.theme.Small
import de.schatter.android.ui.theme.SmallStrong
import de.schatter.android.ui.theme.Touch
import de.schatter.android.ui.theme.look
import de.schatter.android.ui.tn
import kotlinx.coroutines.delay
import kotlinx.coroutines.flow.collectLatest
import kotlinx.coroutines.flow.first
import kotlinx.coroutines.launch
import kotlinx.coroutines.withTimeoutOrNull
import java.text.DateFormat
import java.util.Date
import kotlin.math.roundToInt

/** How long the files of a message can be asked to be kept, in seconds. */
private val KEEPS = listOf(0 to "chat.file.keep.always", 3600 to "chat.eph.ttl.hour", 86_400 to "chat.eph.ttl.day", 604_800 to "chat.file.keep.week")

/**
 * Where one writes (the foot of client/src/components/Chat.svelte), and why one cannot. At rest it
 * is one line; with the keyboard up what goes with the writing stands in a line below it, which
 * turns into the formats while something is selected. What is written is a [Composing]'s.
 */
@Composable
fun Composer(server: Server, channel: String) {
    val app = app
    val composing = app.compose(server.address, channel)
    DisposableEffect(composing) {
        app.composers.enter(composing)
        onDispose(composing::keep)
    }
    LifecycleEventEffect(Lifecycle.Event.ON_STOP) { composing.keep() }
    LaunchedEffect(composing) {
        snapshotFlow { composing.field.text to composing.picks }.collectLatest { delay(400); composing.keep() }
    }

    // A timeout ends by itself; look again when it does.
    var now by remember { mutableLongStateOf(System.currentTimeMillis()) }
    val until = server.me?.mutedUntil?.takeIf { it > now }
    LaunchedEffect(until) {
        if (until != null) { delay(until - System.currentTimeMillis() + 500); now = System.currentTimeMillis() }
    }
    val peer = server.dm(channel)?.peer
    // How an encrypted channel stands, and that nothing can be written there, is said in place of the field.
    val stands = if (isEncrypted(channel)) server.standing(channel) else null
    val shut = when {
        until != null -> t("chat.timedOut", "until" to DateFormat.getDateTimeInstance(DateFormat.MEDIUM, DateFormat.SHORT, Words.locale).format(Date(until)))
        peer != null && server.isGone(peer) -> dmHindrance(server, channel)
        !server.can("send", channel) -> if (stands?.writes == false) "" else t("chat.readOnly")
        else -> null
    }
    Column(Modifier.fillMaxWidth().padding(top = S2)) {
        stands?.text?.let { HowItStands(server, channel, stands) }
        if (!shut.isNullOrEmpty()) Note(shut, until != null)
        // Whom one has blocked can still be written to, and who took nothing may take the next.
        if (shut == null) dmHindrance(server, channel)?.let { Note(it) }
        if (server.isGuest && peer == null) Note(t("chat.guest.note"))
        if (shut == null) key(composing) { Writing(server, composing, server.dm(channel) != null) }
    }
}

/** Why an encrypted channel cannot be written in, and what there is to do about it. */
@OptIn(ExperimentalLayoutApi::class)
@Composable
private fun HowItStands(server: Server, channel: String, stands: Standing) {
    val app = app
    val readers = { app.nav.to(Place.Readers(server.address, channel)) }
    Column(
        Modifier.fillMaxWidth().padding(horizontal = S2).padding(bottom = S2).clip(RoundedCornerShape(Radius)).background(look.surfaceSide)
            .padding(horizontal = S4, vertical = S3).testTag("encrypted-state"),
        Arrangement.spacedBy(S2),
    ) {
        Say(stands.text ?: "", Modifier.semantics { liveRegion = LiveRegionMode.Polite }, color = look.text2)
        FlowRow(horizontalArrangement = Arrangement.spacedBy(S2), verticalArrangement = Arrangement.spacedBy(S2)) {
            when {
                stands.how == Stands.UNPROVEN -> {
                    // To look is what is wanted here, and not to say yes.
                    Button(t("encrypted.readers"), readers, kind = de.schatter.android.ui.parts.Kind.PRIMARY)
                    val shown = server.encrypted(channel)?.access?.strangers.orEmpty()
                    Button(t("encrypted.strangersFine"), {
                        app.scope.launch { app.core.encrypted.accept(server.address, channel, shown)?.let { app.nav.remark = it } }
                    })
                }
                stands.how == Stands.BROKEN && mends(server, channel) -> Button(t("encrypted.repair"), readers, kind = de.schatter.android.ui.parts.Kind.PRIMARY)
                stands.how == Stands.OFF && server.enc.out != null -> Button(t("encrypted.own"), { app.nav.to(Place.Settings("profile")) }, kind = de.schatter.android.ui.parts.Kind.PRIMARY)
            }
        }
    }
}

/** Whoever pastes a file into an encrypted channel is told that there are none yet. */
private class NoFiles(private val nav: Nav) : Waiting {
    override val any = false
    override val underway = false
    override fun done() = emptyList<kotlinx.serialization.json.JsonObject>()
    override fun add(uris: List<android.net.Uri>) { nav.remark = "encrypted.noFiles" }
    override fun clear() = Unit
}

/** A line above the composer, or in its place: why something is as it is. */
@Composable
private fun Note(text: String, wrong: Boolean = false) = Say(
    text, Modifier.fillMaxWidth().padding(horizontal = Edge).padding(bottom = S2).semantics { liveRegion = LiveRegionMode.Polite },
    Small, if (wrong) look.danger else look.text3,
)

/** Where the writing starts, inside the field: the lines above it start there too. */
private val Edge = S2 + S4

@OptIn(ExperimentalLayoutApi::class)
@Composable
private fun Writing(server: Server, composing: Composing, dm: Boolean) {
    val app = app
    val channel = composing.channel
    val field = composing.field
    val text = field.text.toString()
    val limits = server.info?.limits ?: Limits()
    val focus = remember { FocusRequester() }
    val focuses = LocalFocusManager.current
    val source = remember { MutableInteractionSource() }
    val focused by source.collectIsFocusedAsState()

    // ------------------------------------------------ the keyboard, and the emoji in its place
    val keyboard = LocalSoftwareKeyboardController.current
    val density = LocalDensity.current
    val window = with(density) { LocalWindowInfo.current.containerSize.height.toDp() }
    val ime = WindowInsets.ime
    val target = WindowInsets.imeAnimationTarget
    val bars = WindowInsets.navigationBars
    val risen = { (ime.getBottom(density) - bars.getBottom(density)).coerceAtLeast(0) }
    var emoji by remember { mutableStateOf(false) }
    /** The keyboard is on its way up again: its place is held until it is there. */
    var held by remember { mutableStateOf(false) }
    fun write() {
        held = emoji
        emoji = false
        focus.requestFocus()
        keyboard?.show()
    }
    LaunchedEffect(Unit) {
        var before = target.getBottom(density)
        snapshotFlow { target.getBottom(density) }.collect { to ->
            if (to > 0) app.composers.keyboard = to - bars.getBottom(density)
            if (before == 0 && to > 0 && emoji) { held = true; emoji = false }
            // Put away by the person: the composer is at rest again.
            if (before > 0 && to == 0 && !emoji && focused) focuses.clearFocus()
            before = to
        }
    }
    LaunchedEffect(held) {
        if (!held) return@LaunchedEffect
        // Where there is no keyboard to come, its place is not held for long.
        withTimeoutOrNull(600) { snapshotFlow { risen() }.first { it >= app.composers.keyboard } }
        held = false
    }
    LaunchedEffect(composing.wanted) {
        if (composing.wanted) { composing.wanted = false; write() }
    }
    BackHandler(emoji) { emoji = false; focuses.clearFocus() }

    // ------------------------------------------------------------------------- what is written
    val length = remember(text, composing.picks) { lengthOf(composing.resolved().content) }
    val left = limits.contentMax - length
    val files = composing.files
    val noFiles = remember(channel) { if (isEncrypted(channel)) NoFiles(app.nav) else null }
    val editing = composing.editing != null
    val something = text.isNotBlank() || (!editing && files?.any == true)
    val waits = !editing && files?.underway == true
    val ready = server.ready && left >= 0 && !waits
    val mayAttach = !dm && !editing && server.has("files") && limits.upload > 0 && server.can("attach", channel)
    val mayVanish = server.has("eph") && !editing
    val send = { if (ready) composing.send(); Unit }

    val selection = field.selection
    val query = if (focused && selection.collapsed) mentionAt(text, selection.start) else null
    var closed by remember { mutableStateOf<Query?>(null) }
    val people = remember(query, closed, server.members, server.me) {
        if (query == null || query == closed) emptyList() else candidates(server, channel, query.text, Words.locale)
    }
    val log = server.logs[channel]
    val commands = remember(text, log, server.blocked, editing) {
        if (editing || !text.startsWith("/")) emptyList()
        else commandsFor(text, log?.messages.orEmpty().filter { it.verified && it.author !in server.blocked }.map { it.commands })
    }
    var at by remember(people) { mutableIntStateOf(0) }

    fun key(e: KeyEvent): Boolean {
        if (e.type != KeyEventType.KeyDown) return false
        val enter = (e.key == Key.Enter || e.key == Key.NumPadEnter) && !e.isShiftPressed &&
            // The keyboard on the screen says Enter this way at times, and means a new line.
            e.nativeKeyEvent.flags and FLAG_SOFT_KEYBOARD == 0
        if (people.isNotEmpty() && query != null) when {
            e.key == Key.DirectionDown -> { at = (at + 1) % people.size; return true }
            e.key == Key.DirectionUp -> { at = (at + people.size - 1) % people.size; return true }
            enter || e.key == Key.Tab -> { composing.choose(query, people[at]); return true }
            e.key == Key.Escape -> { closed = query; return true }
        }
        when {
            enter -> send()
            e.key == Key.Escape && (editing || composing.replying != null) -> composing.cancel()
            e.key == Key.DirectionUp && text.isEmpty() && !editing && server.has("edit") -> {
                // Up in an empty composer: correct what was just said.
                val mine = log?.messages?.lastOrNull { it.author == server.me?.id && it.verified } ?: return false
                composing.edit(mine)
            }
            else -> return false
        }
        return true
    }

    when {
        !server.ready -> Note(t("core.conn.notConnected"))
        left < 0 -> Note(t("chat.message.tooLong"), wrong = true)
        waits -> Note(t("chat.waitingFiles"))
    }

    // On a screen as low as a phone on its side everything stays in one line.
    val tall = window >= 480.dp
    val open = tall && (focused || emoji)
    var formats by remember { mutableStateOf(false) }
    LaunchedEffect(open) { if (!open) formats = false }
    val marking = (focused && !selection.collapsed) || (open && formats)
    val l = look

    val attach = @Composable {
        IconButton("clip", t("chat.attach"), { focuses.clearFocus(); app.nav.up(Place.Attach(server.address, channel)) })
    }
    val vanish = @Composable {
        IconButton("timer", t("chat.eph.toggle"), { focuses.clearFocus(); app.nav.up(Place.Ephemeral(server.address, channel)) })
    }
    val smile = @Composable {
        IconButton("smile", t("chat.emoji.choose"), { if (emoji) write() else { emoji = true; focus.requestFocus(); keyboard?.hide() } }, color = if (emoji) l.accent else l.text2)
    }
    val go = @Composable {
        if (left < 400) Say(left.toString(), Modifier.padding(horizontal = S1), Small, if (left < 0) l.danger else l.text3)
        if (something) IconButton(if (editing) "check" else "send", if (editing) t("common.save") else t("chat.send"), send, Modifier.testTag("send"), l.accent, ready)
    }

    Box(Modifier.fillMaxWidth().padding(horizontal = S2).padding(bottom = S2)) {
        Column(
            Modifier.fillMaxWidth().clip(RoundedCornerShape(Radius)).background(l.fill)
                .border(2.dp, if (focused) l.accentSoft else Color.Transparent, RoundedCornerShape(Radius)),
        ) {
            Doing(server, composing)
            if (!editing) StagedRow(app.staged.of(server.address, channel))
            if (!editing && files?.any == true && server.has("files_ttl")) Column(Modifier.padding(horizontal = S3).padding(top = S2), Arrangement.spacedBy(S1)) {
                Label(t("chat.file.keep"))
                Chips(KEEPS.map { (seconds, key) -> seconds to t(key) }, composing.keepFiles, { composing.keepFiles = it })
            }
            if (open && formats) Preview(server, composing)
            Row(verticalAlignment = Alignment.Bottom) {
                if (!open && mayAttach) attach()
                Line(
                    composing, focus, source, ::key, lines = if (tall) 8 else 3,
                    most = limits.contentMax, take = files.takeIf { mayAttach } ?: noFiles,
                    label = t("chat.composer.placeholder", "label" to (server.channel(channel)?.let { "#${it.name}" } ?: server.dm(channel)?.let { server.nameOf(it.peer) } ?: "")),
                    inset = if (!open && mayAttach) 0.dp else S4,
                    onTap = { if (emoji) write() },
                )
                if (!open) {
                    if (!tall && mayVanish) vanish()
                    smile()
                    if (!marking) go()
                }
            }
            if (open || marking) Row(Modifier.fillMaxWidth(), verticalAlignment = Alignment.CenterVertically) {
                if (marking) {
                    if (open) IconButton("format", t("chat.format"), { formats = !formats }, Modifier.semantics { selected = formats }, if (formats) l.accent else l.text2)
                    Formats(composing)
                } else {
                    if (mayAttach) attach()
                    if (mayVanish) vanish()
                    IconButton("format", t("chat.format"), { formats = true })
                    smile()
                    Spacer(Modifier.weight(1f))
                }
                go()
            }
        }
        if (people.isNotEmpty() && query != null) {
            BackHandler { closed = query }
            Above(t("chat.mention.label")) {
                for ((i, p) in people.withIndex()) Person(server, p, i == at) { composing.choose(query, p) }
            }
        } else if (commands.isNotEmpty() && focused) Above(t("chat.commands")) {
            for (c in commands) Row(Modifier.fillMaxWidth().press({ composing.write(c) }).heightIn(min = Touch).padding(horizontal = S3), verticalAlignment = Alignment.CenterVertically) {
                Typed("/", c.drop(1), "")
            }
        }
    }

    val calm = LocalCalm.current
    val shown by animateFloatAsState(if (emoji || held) 1f else 0f, if (calm || risen() > 0) snap() else tween(DUR), label = "emoji")
    if (shown > 0f) {
        // As high as the keyboard was, less what of it is still, or already, there: the two change places and nothing moves.
        val high = with(density) { app.composers.keyboard.takeIf { it > 0 } ?: 300.dp.roundToPx() }.coerceAtMost(with(density) { (window * 0.6f).roundToPx() })
        Box(
            Modifier.fillMaxWidth().clipToBounds().layout { m, c ->
                val p = m.measure(Constraints(c.maxWidth, c.maxWidth, high, high))
                layout(p.width, ((high * shown).roundToInt() - risen()).coerceAtLeast(0)) { p.place(0, 0) }
            },
        ) {
            Column(Modifier.semantics { paneTitle = t("chat.emoji.choose") }) {
                Box(
                    Modifier.padding(horizontal = S2).padding(bottom = S1).fillMaxWidth().press({
                        emoji = false
                        app.nav.up(Place.Emoji({ composing.insert(it) }, search = true))
                    }, ground = l.fill).heightIn(min = Touch).padding(horizontal = S4),
                    Alignment.CenterStart,
                ) { Say(t("chat.emoji.search"), color = l.text3, lines = 1) }
                EmojiBoard("", { composing.insert(it, focus = false) })
            }
        }
    }
}

/** The field itself. */
@OptIn(ExperimentalFoundationApi::class)
@Composable
private fun RowScope.Line(
    composing: Composing,
    focus: FocusRequester,
    source: MutableInteractionSource,
    onKey: (KeyEvent) -> Boolean,
    lines: Int,
    most: Int,
    take: Waiting?,
    label: String,
    inset: androidx.compose.ui.unit.Dp,
    onTap: () -> Unit,
) {
    val l = look
    // Past what may be sent there is room to see that it is too much, and an end for what is pasted.
    val end = remember(most) { InputTransformation { if (length > 2 * most + 1000) delete(2 * most + 1000, length) } }
    val picks = composing.picks
    // A name that was picked is a person; the same name only typed is a word.
    val named = remember(picks, l) {
        OutputTransformation {
            eachMention(asCharSequence().toString(), picks) { from, pick -> addStyle(SpanStyle(color = l.accent), from, from + 1 + pick.label.length) }
        }
    }
    val receive = remember(take) {
        ReceiveContentListener { content ->
            val uris = mutableListOf<android.net.Uri>()
            val rest = content.consume { item -> item.uri?.let(uris::add) != null }
            if (uris.isNotEmpty()) take?.add(uris)
            rest
        }
    }
    LaunchedEffect(source) {
        source.interactions.collect { if (it is androidx.compose.foundation.interaction.PressInteraction.Release) onTap() }
    }
    BasicTextField(
        composing.field,
        Modifier.weight(1f).focusRequester(focus).onPreviewKeyEvent(onKey).testTag("composer")
            .then(if (take != null) Modifier.contentReceiver(receive) else Modifier)
            .semantics { contentDescription = label },
        inputTransformation = end,
        textStyle = Body.copy(color = l.text),
        keyboardOptions = KeyboardOptions(capitalization = KeyboardCapitalization.Sentences),
        lineLimits = TextFieldLineLimits.MultiLine(1, lines),
        interactionSource = source,
        cursorBrush = SolidColor(l.accent),
        outputTransformation = named,
        decorator = { inner ->
            Box(Modifier.heightIn(min = Touch).padding(start = inset, end = if (inset == 0.dp) 0.dp else S2, top = S2, bottom = S2), Alignment.CenterStart) {
                // The same is said of the field itself.
                if (composing.field.text.isEmpty()) Say(label, Modifier.clearAndSetSemantics { }, color = l.text3, lines = 1)
                inner()
            }
        },
    )
}

/** What the composer is doing besides writing something new, and the way out of it. */
@Composable
private fun Doing(server: Server, composing: Composing) {
    val message = composing.editing ?: composing.replying ?: return
    val reply = composing.editing == null
    Row(Modifier.fillMaxWidth().padding(start = S4), verticalAlignment = Alignment.CenterVertically) {
        Column(Modifier.weight(1f).padding(top = S2)) {
            Say(if (reply) t("chat.replying", "name" to server.nameOf(message.author)) else t("chat.editing"), style = SmallStrong, color = look.text2, lines = 1)
            Say(inOneLine(server, message), style = Small, color = look.text3, lines = 1)
        }
        if (reply && server.has("mention") && message.author != server.me?.id) {
            val on = composing.ping
            // Who is answered needs the room more than the word does, where the writing is large.
            val window = LocalWindowInfo.current.containerSize.width.let { with(LocalDensity.current) { it.toDp() } }
            val short = window / LocalDensity.current.fontScale < 340.dp
            val notify = t("chat.notify")
            Box(
                Modifier.heightIn(min = Touch).press({ composing.ping = !on }, pressed = Color.Transparent, role = Role.Switch)
                    .semantics { toggleableState = ToggleableState(on); if (short) contentDescription = notify }.padding(start = S2),
                Alignment.Center,
            ) {
                Row(
                    Modifier.heightIn(min = HChip).clip(CircleShape).background(if (on) look.chipOn else look.fillHover).padding(horizontal = S3),
                    Arrangement.spacedBy(S1), Alignment.CenterVertically,
                ) {
                    Icon("bell", size = 14.dp, color = if (on) look.accent else look.text3)
                    if (!short) Say(notify, style = Small, color = if (on) look.text else look.text3, lines = 1)
                }
            }
        }
        IconButton("x", t("common.cancel"), composing::cancel)
    }
}

/** A message in one line, a spoiler in it still hidden; of one that is only files, the files. */
private fun inOneLine(server: Server, message: Message): String {
    fun said(n: Node): String = when (n.t) {
        "spoiler" -> "▒▒▒"
        "mention" -> "@" + server.nameOf(n.id)
        else -> n.text + n.c.joinToString("", transform = ::said)
    }
    val text = message.blocks.joinToString(" · ", transform = ::said).replace(Regex("\\s+"), " ").trim()
    return text.take(200).ifEmpty { message.files.singleOrNull()?.n ?: if (message.files.isEmpty()) "" else tn("files.count", message.files.size) }
}

/** With the formats open, a draft that has marks as it will be read; one of plain words is not shown twice. */
@Composable
private fun Preview(server: Server, composing: Composing) {
    val core = app.core
    val content = remember(composing.field.text, composing.picks) { composing.resolved().content }
    val blocks = remember(content) { core.markup(content) }
    if (!blocks.any { b -> b.t != "p" || b.c.any { it.t == "code" || it.c.isNotEmpty() } }) return
    Box(
        Modifier.fillMaxWidth().background(look.fillHover).heightIn(max = 160.dp).verticalScroll(rememberScrollState())
            .padding(horizontal = S4, vertical = S2).semantics { paneTitle = t("chat.formatPreview") },
    ) { RichText(server, blocks) }
}

/** What can be written around a selection, each as it is typed. */
@Composable
private fun RowScope.Formats(composing: Composing) = Row(Modifier.weight(1f).horizontalScroll(rememberScrollState())) {
    for (f in Format.entries) Box(
        Modifier.press({ composing.mark(f) }, label = t("chat.format.${f.id}")).height(Touch).padding(horizontal = S3).testTag("format-${f.id}"),
        Alignment.Center,
    ) {
        Typed(f.open, t("chat.format.${f.id}"), f.close, when (f) {
            Format.BOLD -> SpanStyle(fontWeight = FontWeight.Medium)
            Format.ITALIC -> SpanStyle(fontStyle = FontStyle.Italic)
            Format.CODE, Format.BLOCK -> SpanStyle(fontFamily = FontFamily.Monospace)
            Format.SPOILER -> SpanStyle(background = look.fillHover)
            Format.QUOTE -> SpanStyle()
        })
    }
}

/** What there is to type for something, the signs standing back from the words (`.typed` in client/src/controls.css). */
@Composable
private fun Typed(open: String, words: String, close: String, style: SpanStyle = SpanStyle()) {
    val l = look
    BasicText(buildAnnotatedString {
        withStyle(SpanStyle(color = l.text3)) { append(open) }
        withStyle(style.copy(color = l.text)) { append(words) }
        withStyle(SpanStyle(color = l.text3)) { append(close) }
    }, style = Small, maxLines = 1)
}

/** What there is to choose from while typing, over the messages: they stay where they are. */
@Composable
private fun Above(title: String, rows: @Composable ColumnScope.() -> Unit) = Column(
    Modifier
        .layout { m, c ->
            val p = m.measure(Constraints(c.maxWidth, c.maxWidth, 0, (Touch * 5.5f).roundToPx()))
            layout(p.width, 0) { p.place(0, -p.height - S1.roundToPx()) }
        }
        .clip(RoundedCornerShape(Radius)).background(look.fill).border(1.dp, look.ring, RoundedCornerShape(Radius))
        .semantics { paneTitle = title }
        .verticalScroll(rememberScrollState()).padding(S1),
    content = rows,
)

@Composable
private fun Person(server: Server, pick: Pick, on: Boolean, onPick: () -> Unit) = Row(
    Modifier.fillMaxWidth().press(onPick, radius = RadiusS, ground = if (on) look.fillHover else Color.Transparent).heightIn(min = Touch)
        .semantics { selected = on }.padding(horizontal = S2),
    Arrangement.spacedBy(S3), Alignment.CenterVertically,
) {
    if (pick.id != null) Avatar(server, pick.id, 28.dp)
    else Box(Modifier.size(28.dp), Alignment.Center) { Icon("users") }
    Say(pick.label, Modifier.weight(1f), lines = 1)
    // Two may bear one name; the start of the key tells them apart.
    if (pick.id != null) Say(pick.id.take(6), style = Mono, color = look.text3, lines = 1)
    else Say(t(if (pick.group == "all") "chat.mention.all" else "chat.mention.here"), style = Small, color = look.text3, lines = 1)
}
