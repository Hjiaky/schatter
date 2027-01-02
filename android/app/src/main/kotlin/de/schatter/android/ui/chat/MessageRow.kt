package de.schatter.android.ui.chat

import android.content.ClipData
import android.os.SystemClock
import androidx.compose.animation.core.animate
import androidx.compose.animation.core.tween
import androidx.compose.foundation.background
import androidx.compose.foundation.combinedClickable
import androidx.compose.foundation.gestures.awaitEachGesture
import androidx.compose.foundation.gestures.awaitFirstDown
import androidx.compose.foundation.gestures.awaitHorizontalTouchSlopOrCancellation
import androidx.compose.foundation.gestures.detectTapGestures
import androidx.compose.foundation.gestures.horizontalDrag
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.ExperimentalLayoutApi
import androidx.compose.foundation.layout.FlowRow
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.offset
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.foundation.text.BasicText
import androidx.compose.runtime.Composable
import androidx.compose.runtime.DisposableEffect
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableFloatStateOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.rememberUpdatedState
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.alpha
import androidx.compose.ui.draw.clip
import androidx.compose.ui.draw.clipToBounds
import androidx.compose.ui.draw.drawBehind
import androidx.compose.ui.draw.drawWithContent
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.graphics.BlendMode
import androidx.compose.ui.graphics.Brush
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.CompositingStrategy
import androidx.compose.ui.graphics.StrokeCap
import androidx.compose.ui.graphics.StrokeJoin
import androidx.compose.ui.graphics.drawscope.Stroke
import androidx.compose.ui.graphics.drawscope.clipRect
import androidx.compose.ui.graphics.drawscope.scale
import androidx.compose.ui.graphics.drawscope.translate
import androidx.compose.ui.graphics.graphicsLayer
import androidx.compose.ui.graphics.vector.PathParser
import androidx.compose.ui.hapticfeedback.HapticFeedbackType
import androidx.compose.ui.input.pointer.pointerInput
import androidx.compose.ui.platform.LocalClipboard
import androidx.compose.ui.platform.LocalDensity
import androidx.compose.ui.platform.LocalHapticFeedback
import androidx.compose.ui.platform.LocalLayoutDirection
import androidx.compose.ui.platform.LocalUriHandler
import androidx.compose.ui.platform.toClipEntry
import androidx.compose.ui.semantics.CustomAccessibilityAction
import androidx.compose.ui.semantics.clearAndSetSemantics
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.customActions
import androidx.compose.ui.semantics.hideFromAccessibility
import androidx.compose.ui.semantics.onLongClick
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.AnnotatedString
import androidx.compose.ui.text.SpanStyle
import androidx.compose.ui.text.font.FontFamily
import androidx.compose.ui.text.buildAnnotatedString
import androidx.compose.ui.text.withStyle
import androidx.compose.ui.unit.IntOffset
import androidx.compose.ui.unit.LayoutDirection
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import androidx.lifecycle.compose.collectAsStateWithLifecycle
import de.schatter.android.core.Lookups
import de.schatter.android.core.Message
import de.schatter.android.core.Original
import de.schatter.android.core.Seal
import de.schatter.android.core.Server
import de.schatter.android.core.Shut
import de.schatter.android.ui.Place
import de.schatter.android.ui.app
import de.schatter.android.ui.parts.Avatar
import de.schatter.android.ui.parts.Icon
import de.schatter.android.ui.parts.Say
import de.schatter.android.ui.parts.press
import de.schatter.android.ui.shutText
import de.schatter.android.ui.t
import de.schatter.android.ui.theme.*
import de.schatter.android.ui.tn
import kotlinx.coroutines.launch
import kotlinx.coroutines.withTimeoutOrNull
import java.text.Normalizer
import kotlin.math.roundToInt

/**
 * One message as client/src/components/Chat.svelte draws it; [first] of its author's in a run,
 * which has their picture and name (an answer always has them: who answers stands above it).
 *
 * [marked]: it was jumped to. [pending]: the server does not have it yet. [onJump] goes to
 * another message, by its id; [onReply] takes the message to answer. Without one of them, what
 * would call it is not offered.
 */
@Composable
fun MessageRow(
    server: Server,
    message: Message,
    first: Boolean,
    marked: Boolean = false,
    pending: Boolean = false,
    onJump: ((String) -> Unit)? = null,
    onReply: ((Message) -> Unit)? = null,
) {
    val app = app
    val l = look
    val meta = remember(message.meta, message.channel) { Meta.of(message) }
    val head = first || meta.re != null
    val me = server.me?.id
    val may = May.of(server, message, pending)

    val spoilers = rememberSpoilers(message.blocks)
    var unfolded by rememberSaveable { mutableStateOf(false) }
    val folded = message.author in server.blocked && !unfolded
    val shut = message.seal == Seal.SHUT
    // It came in the clear, into a conversation that is sealed.
    val clear = !pending && message.seal == Seal.PLAIN && message.channel in server.sealed
    val pinged = message.ping || (message.author != me && meta.mentions(me))

    val by = app.lookups.reactions(server.address, message.id)
    val chips = remember(message.reactions, by, me) { chips(message, by, me) }
    LookUp(app.lookups, server, message, counted = by != null)
    val original = meta.re?.let { originalOf(app.lookups, server, message.channel, it) }

    // Reactions ride the lower edge, unless a warning comes after them.
    val riding = chips.isNotEmpty() && message.verified
    val menu = if (pending) null else ({ app.nav.up(Place.MessageMenu(server.address, message)) })
    val uri = LocalUriHandler.current
    val clipboard = LocalClipboard.current
    val scope = rememberCoroutineScope()

    fun toggle(chip: Chip) = app.core.chat.react(server.address, message.channel, message.id, chip.emoji, !chip.me)

    fun actions(): List<CustomAccessibilityAction> = buildList {
        fun add(label: String, run: () -> Unit) { add(CustomAccessibilityAction(label) { run(); true }) }
        if (folded) return@buildList add(t("chat.showMore")) { unfolded = true }
        for ((href, shown) in links(message.blocks, spoilers).entries.take(10)) add(t("android.link.open", "link" to shown)) { openLink(href, uri, app.nav) }
        val hidden = spoilersIn(message.blocks)
        if (hidden > spoilers.open.size) add(t("android.message.unveil")) { spoilers.open = (0 until hidden).toSet() }
        if (may.reply && onReply != null) add(t("chat.reply")) { onReply(message) }
        if (may.react) {
            add(t("chat.reactionAdd")) { app.nav.up(Place.React(server.address, message)) }
            for (chip in chips.take(10)) add(t(if (chip.me) "android.reaction.take" else "android.reaction.give", "emoji" to chip.emoji)) { toggle(chip) }
        }
        if (chips.isNotEmpty()) add(t("android.reaction.who")) { app.nav.up(Place.Reactions(server.address, message)) }
        if (message.content.isNotBlank()) add(t("chat.copyText")) {
            scope.launch { runCatching { clipboard.setClipEntry(ClipData.newPlainText("", copied(message.blocks, server)).toClipEntry()) } }
        }
        if (meta.re != null && onJump != null) add(t("android.message.original")) { onJump(meta.re) }
        add(t("people.more", "name" to server.nameOf(message.author))) { app.nav.up(Place.Person(server.address, message.author)) }
    }

    fun said(): String = buildList {
        val tag = SameNames.tag(server, message.author)
        add(listOfNotNull(server.nameOf(message.author), tag, t("people.bot").takeIf { server.isBot(message.author) }).joinToString(" "))
        add(Times.time(message.at))
        if (meta.re != null) add(t("chat.reply") + ": " + quote(original, server, message.channel))
        if (folded) {
            add(t("chat.blocked"))
            return@buildList
        }
        if (shut) add(shutText(message.shut))
        spoken(message.blocks, server, spoilers).takeIf { it.isNotBlank() }?.let(::add)
        when (meta.files.size) { 0 -> Unit; 1 -> add(meta.files[0]); else -> add(tn("files.count", meta.files.size)) }
        if (meta.game && message.verified) add(t("android.game.onComputer"))
        if (clear) add(t("chat.sealed.clearWhy"))
        if (message.edit != null) add(t("chat.edited"))
        for (chip in chips) add(tn("chat.reactionCount", chip.n, "emoji" to chip.emoji))
        if (!message.verified) add(t("chat.signature.badTitle"))
    }.joinToString(", ")

    val swipe = if (may.reply && onReply != null) ({ onReply(message) }) else null
    Row(
        Modifier.padding(top = if (head) S4 else 0.dp).fillMaxWidth()
            .held(
                Modifier.drawBehind {
                    val ground = size.copy(height = size.height - if (riding) HChip.toPx() / 2 else 0f)
                    if (pinged || marked) drawRect(l.accentSoft, size = ground)
                    if (pinged) drawRect(l.accent, Offset(if (layoutDirection == LayoutDirection.Rtl) size.width - 3.dp.toPx() else 0f, 0f), ground.copy(width = 3.dp.toPx()))
                },
                riding, menu,
            )
            .semantics(mergeDescendants = true) {
                contentDescription = said()
                if (menu != null) {
                    onLongClick(t("android.message.menu")) { menu(); true }
                    customActions = actions()
                }
            }
            // Marks piled on a letter stay in their row; a robot's antenna may look out of it.
            .drawWithContent { clipRect(top = -S2.toPx()) { this@drawWithContent.drawContent() } }
            .swipes(swipe)
            .padding(horizontal = S4).padding(top = 2.dp, bottom = if (riding) 0.dp else 2.dp),
        Arrangement.spacedBy(S3),
    ) {
        val card = { app.nav.up(Place.Person(server.address, message.author)) }
        Box(Modifier.width(36.dp).padding(top = 2.dp)) {
            if (head) {
                val settings by app.store.settings.collectAsStateWithLifecycle()
                // Not `press`, which cuts to its shape: a robot's antenna stands out of its disc.
                Box(Modifier.semantics { hideFromAccessibility() }.combinedClickable(interactionSource = null, indication = null, onLongClick = menu, onClick = card)) {
                    Avatar(server, message.author, 36.dp, Modifier.clearAndSetSemantics { }, faces = settings.faces)
                }
            }
        }
        Column(Modifier.weight(1f)) {
            if (head) Head(server, message, card, menu)
            if (meta.re != null) Quote(quote(original, server, message.channel), onJump?.let { { it(meta.re) } }, menu)
            if (folded) Fold(t("chat.blocked")) { unfolded = true }
            else {
                if (shut) Shut(message.shut) else Box(Modifier.alpha(if (pending) 0.55f else 1f)) { Words(server, message, spoilers, menu) }
                val beside = listOfNotNull(t("chat.sealed.clear").takeIf { clear }, t("chat.edited").takeIf { message.edit != null })
                if (beside.isNotEmpty()) Say(beside.joinToString(" "), Modifier.semantics { hideFromAccessibility() }, LINE, l.text3)
                Attachments(server, message)
                if (meta.game && message.verified) Game()
                if (server.members[message.author]?.bot == true && message.verified && !pending) Commands(server, message, may.write)
            }
            if (chips.isNotEmpty()) ReactionChips(
                chips, by != null, if (may.react) ::toggle else null, { app.nav.up(Place.Reactions(server.address, message)) },
                if (may.react) ({ app.nav.up(Place.React(server.address, message)) }) else null,
                Modifier.padding(top = S1),
            )
            if (!message.verified && !pending) Unsigned(menu)
        }
    }
}

// ------------------------------------------------------------------------ its parts

private val NAME = BodyStrong.spaced()
private val LINE = Small.spaced()

@Composable
private fun Head(server: Server, message: Message, card: () -> Unit, onLong: (() -> Unit)?) = Row(horizontalArrangement = Arrangement.spacedBy(S2)) {
    val l = look
    Say(
        server.nameOf(message.author),
        Modifier.weight(1f, fill = false).alignByBaseline().press(card, radius = RadiusXs, pressed = l.fill, onLong = onLong).semantics { hideFromAccessibility() },
        NAME, lines = 1,
    )
    SameNames.tag(server, message.author)?.let { Say(it, Modifier.alignByBaseline(), Mono, l.text3, lines = 1) }
    if (server.isBot(message.author)) Say(t("people.bot"), Modifier.alignByBaseline(), LINE, l.text3, lines = 1)
    Say(Times.time(message.at), Modifier.alignByBaseline(), LINE, l.text3, lines = 1)
}

/** The text, cut where it is long until one asks for the rest. */
@Composable
private fun Words(server: Server, message: Message, spoilers: Spoilers, onLong: (() -> Unit)?) {
    if (message.content.isBlank()) return
    var whole by rememberSaveable { mutableStateOf(false) }
    // Judged from the text and not measured, as in the web client.
    val long = remember(message.content) { message.content.length > 1200 || message.content.count { it == '\n' } >= 16 }
    val cut = long && !whole
    Column {
        RichText(
            server, message.blocks,
            if (!cut) Modifier else Modifier.heightIn(max = with(LocalDensity.current) { 270.sp.toDp() }).clipToBounds()
                .graphicsLayer { compositingStrategy = CompositingStrategy.Offscreen }
                .drawWithContent {
                    drawContent()
                    drawRect(Brush.verticalGradient(0.8f to Color.Black, 1f to Color.Transparent), blendMode = BlendMode.DstIn)
                },
            spoilers, onLong,
        )
        if (long) Say(
            t(if (whole) "chat.showLess" else "chat.showMore"),
            Modifier.press({ whole = !whole }, radius = RadiusXs).padding(vertical = S1), Small, look.accent,
        )
    }
}

/** The line above an answer: what it answers. */
@Composable
private fun Quote(text: String, onClick: (() -> Unit)?, onLong: (() -> Unit)?) = Row(
    Modifier.semantics { hideFromAccessibility() }.then(if (onClick == null) Modifier else Modifier.press(onClick, radius = RadiusXs, onLong = onLong)),
    Arrangement.spacedBy(S1), Alignment.CenterVertically,
) {
    Icon("reply", size = 14.dp, color = look.text3)
    Say(text, style = LINE, color = look.text3, lines = 1)
}

@Composable
private fun Fold(text: String, onClick: () -> Unit) =
    Box(Modifier.press(onClick, radius = RadiusXs).heightIn(min = Touch), Alignment.CenterStart) { Say(text, style = Small, color = look.text3) }

/** One that does not open here says so: never what came instead of its text. */
@Composable
internal fun Shut(why: Shut? = null) = Row(Modifier.semantics { hideFromAccessibility() }, Arrangement.spacedBy(S1)) {
    Icon("lock", Modifier.padding(top = 2.dp), 14.dp, look.text3)
    Say(shutText(why), style = LINE, color = look.text3)
}

/** A game is announced. There are none in this app, and it says so. */
@Composable
private fun Game() = Row(Modifier.padding(top = S1), Arrangement.spacedBy(S2), Alignment.CenterVertically) {
    Icon("gamepad", size = 16.dp, color = look.text3)
    Say(t("android.game.onComputer"), style = Small, color = look.text3)
}

@Composable
private fun Unsigned(onLong: (() -> Unit)?) {
    val nav = app.nav
    Row(
        Modifier.semantics { hideFromAccessibility() }.press({ nav.remark = "chat.signature.badTitle" }, radius = RadiusXs, onLong = onLong).padding(vertical = 2.dp),
        Arrangement.spacedBy(S2), Alignment.CenterVertically,
    ) {
        Icon("warning", size = 14.dp, color = look.danger)
        Say(t("chat.signature.bad"), style = Small, color = look.danger)
    }
}

/**
 * What a bot offers under its message (client/src/components/Commands.svelte). A press says
 * exactly what is on the button, as an ordinary message of one's own.
 */
@OptIn(ExperimentalLayoutApi::class)
@Composable
private fun Commands(server: Server, message: Message, enabled: Boolean) {
    if (message.commands.isEmpty()) return
    val core = app.core
    val l = look
    // Two taps in a row are one press.
    val pressed = remember { longArrayOf(0) }
    FlowRow(Modifier.padding(vertical = S1).clip(RoundedCornerShape(Radius)).background(l.fill).padding(S1)) {
        for (command in message.commands) Box(
            Modifier.press({
                val now = SystemClock.uptimeMillis()
                if (now - pressed[0] >= 600 || pressed[0] == 0L) {
                    pressed[0] = now
                    if (server.logs[message.channel]?.moreAfter == true) core.chat.newest(server.address, message.channel)
                    core.chat.say(server.address, message.channel, command)
                }
            }, enabled).heightIn(min = Touch).padding(horizontal = S3),
            Alignment.Center,
        ) {
            val text: AnnotatedString = buildAnnotatedString {
                withStyle(SpanStyle(l.text3, fontFamily = FontFamily.Monospace)) { append(command.take(1)) }
                append(command.drop(1))
            }
            BasicText(text, style = Small.copy(color = l.text2))
        }
    }
}

// ------------------------------------------------------------------- what it looks up

/** What one may do with a message, as the server is known to allow it. */
private class May(val write: Boolean, val reply: Boolean, val react: Boolean) {
    companion object {
        fun of(server: Server, message: Message, pending: Boolean): May {
            val active = server.ready && (server.me?.mutedUntil ?: 0) <= System.currentTimeMillis() && !pending
            val write = active && server.can("send", message.channel)
            return May(write, write && server.has("reply"), active && server.has("react") && server.can("react", message.channel))
        }
    }
}

@Composable
private fun LookUp(lookups: Lookups, server: Server, message: Message, counted: Boolean) {
    if (server.ready && message.author !in server.members) LaunchedEffect(message.author) { lookups.wantName(server, message.author) }
    if (server.ready && !counted && message.reactions.isNotEmpty()) DisposableEffect(message.id) {
        lookups.wantReactions(server.address, message)
        onDispose { lookups.unwantReactions(server.address, message) }
    }
}

/** What the message [id] says: from the log where it is loaded, which checked it, else asked for. */
@Composable
private fun originalOf(lookups: Lookups, server: Server, channel: String, id: String): Original? {
    val log = server.logs[channel]?.messages
    val loaded = remember(log, id) { log?.firstOrNull { it.id == id } }
    if (loaded != null) return if (loaded.verified) Original.Said(loaded.author, loaded.blocks, loaded.meta, loaded.seal == Seal.SHUT, loaded.shut) else Original.Unsigned
    val found = lookups.original(server.address, id)
    if (found == null && server.ready) LaunchedEffect(id) { lookups.wantOriginal(server.address, channel, id) }
    if (found is Original.Said && server.ready && found.author !in server.members) LaunchedEffect(found.author) { lookups.wantName(server, found.author) }
    return found
}

private fun quote(original: Original?, server: Server, channel: String): String = when (original) {
    null -> "…"
    // To a guest, one from before they came looks like one that is gone.
    Original.Gone -> t(if (server.isGuest && server.dm(channel) == null) "chat.preview.unseen" else "chat.preview.deleted")
    Original.Unsigned -> t("chat.preview.unsigned")
    is Original.Said -> server.nameOf(original.author) + ": " + if (original.shut) shutText(original.why) else preview(original.blocks, server).ifEmpty {
        val files = Meta.of(original.meta, channel).files
        when (files.size) { 0 -> ""; 1 -> "📎 ${files[0]}"; else -> "📎 " + tn("files.count", files.size) }
    }
}

/**
 * Whose name someone else here bears too (`sharedNames` in client/src/lib/protocol.ts): a name
 * is not bound to a key, so there each is shown with the start of theirs. Worked out once for
 * the people there are, not for every row. Used from the main thread.
 */
object SameNames {
    private var members: Any? = null
    private var former: Any? = null
    private var shared: Set<String> = emptySet()

    /** The start of [user]'s key, where their name alone does not say who they are. */
    fun tag(server: Server, user: String): String? {
        if (members !== server.members || former !== server.former) {
            members = server.members
            former = server.former
            val names = server.former + server.members.mapValues { it.value.name }
            shared = names.entries.groupBy({ key(it.value) }, { it.key }).values.filter { it.size > 1 }.flatten().toSet()
        }
        return if (user in shared) "${user.take(4)}·${user.drop(4).take(4)}" else null
    }

    private fun key(name: String): String {
        val same = Normalizer.normalize(name, Normalizer.Form.NFKC).uppercase(java.util.Locale.ROOT).lowercase(java.util.Locale.ROOT)
        return Normalizer.normalize(same, Normalizer.Form.NFKC).split(Regex("\\s+")).filter { it.isNotEmpty() }.joinToString(" ")
    }
}

// ---------------------------------------------------------------------- the finger

/** [ground] below, a step in tone while a finger stays, and [onLong] when it stayed long enough. */
@Composable
private fun Modifier.held(ground: Modifier, riding: Boolean, onLong: (() -> Unit)?): Modifier {
    var held by remember { mutableStateOf(false) }
    val haptic = LocalHapticFeedback.current
    val long by rememberUpdatedState(onLong)
    val tone = look.surfaceSide
    return this
        .drawBehind { if (held) drawRect(tone, size = size.copy(height = size.height - if (riding) HChip.toPx() / 2 else 0f)) }
        .then(ground)
        .then(
            if (onLong == null) Modifier else Modifier.pointerInput(Unit) {
                detectTapGestures(
                    onPress = {
                        // Not for a finger that is on its way to scroll.
                        if (withTimeoutOrNull(100) { tryAwaitRelease() } == null) {
                            held = true
                            try { tryAwaitRelease() } finally { held = false }
                        }
                    },
                    onLongPress = {
                        haptic.performHapticFeedback(HapticFeedbackType.LongPress)
                        long?.invoke()
                    },
                )
            },
        )
}

/**
 * Pulled towards where a line starts, the row answers its message. The other way is not taken:
 * that is how the channels come in.
 */
@Composable
private fun Modifier.swipes(onReply: (() -> Unit)?): Modifier {
    if (onReply == null) return this
    val reply by rememberUpdatedState(onReply)
    val calm by rememberUpdatedState(LocalCalm.current)
    val haptic = LocalHapticFeedback.current
    val scope = rememberCoroutineScope()
    val way = if (LocalLayoutDirection.current == LayoutDirection.Rtl) 1f else -1f
    var pulled by remember { mutableFloatStateOf(0f) }
    val ink = look.text2
    val on = look.accent
    return this
        .drawBehind {
            if (pulled == 0f) return@drawBehind
            val far = PULL.toPx()
            val part = (pulled / far).coerceIn(0f, 1f)
            val side = 20.dp.toPx()
            translate(if (way < 0) size.width - S4.toPx() - side else S4.toPx(), (size.height - side) / 2) {
                scale(side / 24f, pivot = Offset.Zero) {
                    drawPath(arrow, (if (part >= 1f) on else ink).copy(alpha = part), style = Stroke(1.6f, cap = StrokeCap.Round, join = StrokeJoin.Round))
                }
            }
        }
        .pointerInput(way) {
            awaitEachGesture {
                val down = awaitFirstDown(requireUnconsumed = false)
                var by = 0f
                val start = awaitHorizontalTouchSlopOrCancellation(down.id) { change, over ->
                    if (over * way > 0) {
                        change.consume()
                        by = over * way
                    }
                } ?: return@awaitEachGesture
                val far = PULL.toPx()
                var ready = false
                fun move(more: Float) {
                    by = (by + more).coerceIn(0f, far * 1.5f)
                    pulled = by
                    if (by >= far && !ready) haptic.performHapticFeedback(HapticFeedbackType.GestureThresholdActivate)
                    ready = by >= far
                }
                move(0f)
                val done = horizontalDrag(start.id) { change ->
                    move((change.position.x - change.previousPosition.x) * way)
                    change.consume()
                }
                if (done && ready) reply()
                scope.launch { animate(pulled, 0f, animationSpec = tween(if (calm) 0 else DUR)) { value, _ -> pulled = value } }
            }
        }
        .offset { IntOffset((pulled * way).roundToInt(), 0) }
}

private val arrow by lazy { PathParser().parsePathString(IconPaths.getValue("reply")).toPath() }

/** How far a row is pulled to answer it. */
private val PULL = 64.dp
