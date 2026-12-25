package de.schatter.android.ui.chat

import android.content.ClipData
import androidx.compose.foundation.background
import androidx.compose.foundation.gestures.awaitEachGesture
import androidx.compose.foundation.gestures.awaitFirstDown
import androidx.compose.foundation.gestures.waitForUpOrCancellation
import androidx.compose.foundation.horizontalScroll
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.foundation.text.BasicText
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.Stable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.rememberUpdatedState
import androidx.compose.runtime.saveable.listSaver
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.setValue
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.draw.drawBehind
import androidx.compose.ui.draw.drawWithContent
import androidx.compose.ui.geometry.CornerRadius
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.geometry.Rect
import androidx.compose.ui.geometry.Size
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.drawscope.DrawScope
import androidx.compose.ui.hapticfeedback.HapticFeedbackType
import androidx.compose.ui.input.pointer.PointerEventTimeoutCancellationException
import androidx.compose.ui.input.pointer.pointerInput
import androidx.compose.ui.platform.LocalClipboard
import androidx.compose.ui.platform.LocalHapticFeedback
import androidx.compose.ui.platform.LocalLayoutDirection
import androidx.compose.ui.platform.LocalUriHandler
import androidx.compose.ui.platform.UriHandler
import androidx.compose.ui.platform.toClipEntry
import androidx.compose.ui.semantics.clearAndSetSemantics
import androidx.compose.ui.semantics.getTextLayoutResult
import androidx.compose.ui.semantics.text
import androidx.compose.ui.text.AnnotatedString
import androidx.compose.ui.text.SpanStyle
import androidx.compose.ui.text.TextLayoutResult
import androidx.compose.ui.text.TextRange
import androidx.compose.ui.text.TextStyle
import androidx.compose.ui.text.buildAnnotatedString
import androidx.compose.ui.text.font.FontFamily
import androidx.compose.ui.text.font.FontStyle
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.style.LineHeightStyle
import androidx.compose.ui.text.style.TextDecoration
import androidx.compose.ui.unit.DpSize
import androidx.compose.ui.unit.LayoutDirection
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.em
import de.schatter.android.core.Node
import de.schatter.android.core.Server
import de.schatter.android.ui.Nav
import de.schatter.android.ui.Place
import de.schatter.android.ui.app
import de.schatter.android.ui.parts.IconButton
import de.schatter.android.ui.t
import de.schatter.android.ui.theme.*
import kotlinx.coroutines.delay
import kotlinx.coroutines.launch
import kotlin.math.abs

/** Which spoilers of a text were opened, by their place in it. */
@Stable
class Spoilers(open: List<Int> = emptyList()) {
    var open: Set<Int> by mutableStateOf(open.toSet())
}

/** Closed at first, and again when the text is another; kept while its row is scrolled away. */
@Composable
fun rememberSpoilers(blocks: List<Node>): Spoilers =
    rememberSaveable(blocks, saver = listSaver({ it.open.toList() }, ::Spoilers)) { Spoilers() }

/**
 * A marked up text (client/src/components/Rich.svelte). A tap reaches its links, mentions and
 * spoilers; [onLong] is a finger that stays on one of them. What is not on them is left to
 * whatever the text stands in.
 */
@Composable
fun RichText(server: Server, blocks: List<Node>, modifier: Modifier = Modifier, spoilers: Spoilers = rememberSpoilers(blocks), onLong: (() -> Unit)? = null) {
    val starts = remember(blocks) { blocks.runningFold(0) { n, b -> n + spoilersIn(b) } }
    Column(modifier) {
        for ((at, block) in blocks.withIndex()) when (block.t) {
            "pre" -> Pre(block.text)
            "quote" -> {
                val bar = look.fill
                val rtl = LocalLayoutDirection.current == LayoutDirection.Rtl
                Paragraph(
                    server, block, starts[at], spoilers, look.text2, onLong,
                    Modifier.padding(vertical = 2.dp).drawBehind {
                        drawRect(bar, Offset(if (rtl) size.width - 3.dp.toPx() else 0f, 0f), size.copy(width = 3.dp.toPx()))
                    }.padding(start = 3.dp + S3),
                )
            }
            else -> Paragraph(server, block, starts[at], spoilers, look.text, onLong)
        }
    }
}

private fun spoilersIn(node: Node): Int = (if (node.t == "spoiler") 1 else 0) + node.c.sumOf(::spoilersIn)

// ------------------------------------------------------------------- a paragraph

private enum class Kind { LINK, MENTION, ME, CODE, SPOILER, OPENED }

/** A stretch of a text that has a ground of its own or can be tapped. [value]: the address, the person, the spoiler's number. */
private class Mark(val kind: Kind, val start: Int, val end: Int, val value: String)

/** A narrow space that no line breaks at: the room a ground has beside what stands on it. */
private const val ROOM = "\u202F"

/** As the web sets it: the first and the last line are as high as the others. */
fun TextStyle.spaced() = copy(lineHeightStyle = LineHeightStyle(LineHeightStyle.Alignment.Center, LineHeightStyle.Trim.None))

private val TEXT = Body.spaced()
private val CODE = Mono.spaced()

private class Built(val text: AnnotatedString, val marks: List<Mark>)

private fun build(block: Node, names: Map<String, String>, me: String?, open: Set<Int>, first: Int, link: Color): Built {
    val marks = mutableListOf<Mark>()
    var spoiler = first
    val text = buildAnnotatedString {
        fun put(node: Node, covered: Boolean) {
            val start = length
            fun styled(style: SpanStyle, write: () -> Unit) {
                val at = pushStyle(style)
                write()
                pop(at)
            }
            fun mark(kind: Kind, value: String = "") {
                if (!covered && length > start) marks += Mark(kind, start, length, value)
            }
            when (node.t) {
                // An address and a name are set apart from the words around them, so that a sign that
                // turns the direction around reaches neither into nor out of them.
                "link" -> {
                    append('\u2066')
                    styled(if (covered) SpanStyle() else SpanStyle(link, textDecoration = TextDecoration.Underline)) { append(node.text) }
                    append('\u2069')
                    mark(Kind.LINK, node.href.ifEmpty { node.text })
                }
                "mention" -> {
                    append("\u2068$ROOM")
                    styled(SpanStyle(fontWeight = FontWeight.Medium)) { append("@" + (names[node.id] ?: node.id.take(8))) }
                    append("$ROOM\u2069")
                    mark(if (node.id == me) Kind.ME else Kind.MENTION, node.id)
                }
                "code" -> {
                    append(ROOM)
                    styled(SpanStyle(fontFamily = FontFamily.Monospace, fontSize = 0.92.em)) { append(node.text) }
                    append(ROOM)
                    mark(Kind.CODE)
                }
                "b" -> styled(SpanStyle(fontWeight = FontWeight.Bold)) { node.c.forEach { put(it, covered) } }
                "i" -> styled(SpanStyle(fontStyle = FontStyle.Italic)) { node.c.forEach { put(it, covered) } }
                "spoiler" -> {
                    val number = spoiler++
                    val shown = number in open
                    // Its ground lies under those of what stands in it.
                    val under = marks.size
                    if (shown) node.c.forEach { put(it, covered) }
                    else styled(SpanStyle(Color.Transparent)) { node.c.forEach { put(it, true) } }
                    if (!covered && length > start) marks.add(under, Mark(if (shown) Kind.OPENED else Kind.SPOILER, start, length, number.toString()))
                }
                else -> append(node.text)
            }
        }
        block.c.forEach { put(it, false) }
    }
    // The line after the last break has nothing in it: the web does not draw it either.
    return Built(if (text.endsWith('\n')) text.subSequence(0, text.length - 1) else text, marks)
}

private fun mentioned(node: Node, into: MutableSet<String>) {
    if (node.t == "mention") into += node.id
    node.c.forEach { mentioned(it, into) }
}

/** Where a [Mark] lies: a box for each line it is on. */
private class Area(val mark: Mark, val boxes: List<Rect>) {
    /** How far a finger at [from] is from it, of what still means it: 1 at most. */
    fun far(from: Offset, slop: Size): Float = boxes.minOfOrNull { b ->
        maxOf(abs(from.x - from.x.coerceIn(b.left, b.right)) / slop.width, abs(from.y - from.y.coerceIn(b.top, b.bottom)) / slop.height)
    } ?: Float.MAX_VALUE
}

private fun areas(layout: TextLayoutResult, marks: List<Mark>): List<Area> = marks.map { m ->
    val end = m.end.coerceAtMost(layout.layoutInput.text.length)
    if (m.start >= end) return@map Area(m, emptyList())
    // Sign by sign: the outline of a stretch that ends with its line reaches over the whole of it.
    val signs = FloatArray((end - m.start) * 4)
    layout.multiParagraph.fillBoundingBoxes(TextRange(m.start, end), signs, 0)
    Area(m, (layout.getLineForOffset(m.start)..layout.getLineForOffset(end - 1)).mapNotNull { line ->
        var left = Float.MAX_VALUE
        var right = 0f
        for (at in maxOf(m.start, layout.getLineStart(line))..<minOf(end, layout.getLineEnd(line, visibleEnd = true))) {
            left = minOf(left, signs[(at - m.start) * 4])
            right = maxOf(right, signs[(at - m.start) * 4 + 2])
        }
        if (left < right) Rect(left, layout.getLineTop(line), right, layout.getLineBottom(line)) else null
    })
}

@Composable
private fun Paragraph(server: Server, block: Node, first: Int, spoilers: Spoilers, color: Color, onLong: (() -> Unit)?, modifier: Modifier = Modifier) {
    val l = look
    val nav = app.nav
    val uri = LocalUriHandler.current
    val haptic = LocalHapticFeedback.current
    val who = remember(block) { mutableSetOf<String>().also { mentioned(block, it) } }
    // The names and not the server: it is another with everything that happens on it.
    val names = who.associateWith(server::nameOf)
    val built = remember(block, names, server.me?.id, spoilers.open, first, l) { build(block, names, server.me?.id, spoilers.open, first, l.accent) }
    if (built.text.isEmpty()) return
    var layout by remember { mutableStateOf<TextLayoutResult?>(null) }
    val areas = remember(layout, built) { layout?.takeIf { it.layoutInput.text == built.text }?.let { areas(it, built.marks) }.orEmpty() }
    val now by rememberUpdatedState(areas)
    val long by rememberUpdatedState(onLong)
    val tap by rememberUpdatedState { mark: Mark ->
        when (mark.kind) {
            Kind.LINK -> openLink(mark.value, uri, nav)
            Kind.MENTION, Kind.ME -> nav.up(Place.Person(server.address, mark.value))
            Kind.SPOILER -> spoilers.open += mark.value.toInt()
            Kind.CODE, Kind.OPENED -> Unit
        }
    }
    val pressable = built.marks.any { it.kind != Kind.CODE && it.kind != Kind.OPENED }
    val spoken = spoken(block, server, spoilers, first)
    BasicText(
        built.text,
        modifier.fillMaxWidth()
            .clearAndSetSemantics {
                text = AnnotatedString(spoken)
                getTextLayoutResult { into -> layout?.let(into::add) == true }
            }
            .then(
                if (!pressable) Modifier else Modifier.pointerInput(Unit) {
                    awaitEachGesture {
                        val down = awaitFirstDown()
                        val slop = SLOP.toSize()
                        val hit = now.filter { it.mark.kind != Kind.CODE && it.mark.kind != Kind.OPENED }.minByOrNull { it.far(down.position, slop) }
                            ?.takeIf { it.far(down.position, slop) <= 1 } ?: return@awaitEachGesture
                        down.consume()
                        try {
                            val up = withTimeout(viewConfiguration.longPressTimeoutMillis) { waitForUpOrCancellation() }
                            if (up != null) {
                                up.consume()
                                tap(hit.mark)
                            }
                        } catch (_: PointerEventTimeoutCancellationException) {
                            long?.let {
                                haptic.performHapticFeedback(HapticFeedbackType.LongPress)
                                it()
                            }
                            // The finger is still down: its way up is no tap on what lies below.
                            waitForUpOrCancellation()?.consume()
                        }
                    }
                },
            )
            .drawWithContent {
                for (a in areas) when (a.mark.kind) {
                    Kind.MENTION, Kind.CODE, Kind.OPENED -> ground(a, l.fill)
                    Kind.ME -> ground(a, l.accentSoft)
                    else -> Unit
                }
                drawContent()
                // Over the words: an emoji is not hidden by the colour of its text.
                for (a in areas) if (a.mark.kind == Kind.SPOILER) ground(a, l.text3)
            },
        TEXT.copy(color = color),
        onTextLayout = { layout = it },
    )
}

/** How far beside a link a finger still means it: less above and below, where other words are. */
private val SLOP = DpSize(12.dp, 3.dp)

private fun DrawScope.ground(area: Area, color: Color) {
    val corner = CornerRadius(RadiusXs.toPx())
    for (b in area.boxes) {
        // A line is higher than its writing, and grounds on two lines do not touch.
        val r = Rect(b.left, b.top + b.height * 0.07f, b.right, b.bottom - b.height * 0.07f)
        drawRoundRect(color, r.topLeft, r.size, corner)
    }
}

/** Opens an address in the browser. The parser makes links of nothing but http and https; held to that here once more. */
fun openLink(href: String, uri: UriHandler, nav: Nav) {
    if (!href.startsWith("https://", ignoreCase = true) && !href.startsWith("http://", ignoreCase = true)) return
    try {
        uri.openUri(href)
    } catch (_: Exception) {
        // No browser, or one that does not take it.
        nav.remark = "android.link.failed"
    }
}

// ----------------------------------------------------------------- a block of code

@Composable
private fun Pre(code: String) {
    val clipboard = LocalClipboard.current
    val scope = rememberCoroutineScope()
    var copied by remember(code) { mutableStateOf(false) }
    LaunchedEffect(copied) {
        delay(2000)
        copied = false
    }
    Row(Modifier.padding(vertical = S1).fillMaxWidth().clip(RoundedCornerShape(RadiusS)).background(look.fill)) {
        BasicText(code, Modifier.weight(1f).horizontalScroll(rememberScrollState()).padding(S3), CODE.copy(color = look.text), softWrap = false)
        IconButton(
            if (copied) "check" else "copy", t(if (copied) "common.copied" else "common.copy"),
            { scope.launch { copied = runCatching { clipboard.setClipEntry(ClipData.newPlainText("", code).toClipEntry()) }.isSuccess } },
            color = look.text3, size = 16.dp,
        )
    }
}

// ----------------------------------------------------------------- without its marks

/** What a text says without its marks. */
fun plain(node: Node, server: Server): String = when (node.t) {
    "mention" -> "@" + server.nameOf(node.id)
    else -> node.text + node.c.joinToString("") { plain(it, server) }
}

/** The whole text as it is copied (`blocksText` in client/src/lib/copy.ts). */
fun copied(blocks: List<Node>, server: Server): String = blocks.joinToString("\n") { b ->
    val text = plain(b, server)
    if (b.t == "quote") text.split('\n').joinToString("\n") { if (it.isEmpty()) ">" else "> $it" } else text
}.trim()

private val SPACES = Regex(" +")

/** The text on one line, as a reply quotes it: its blocks apart, what is hidden hidden, a link as the chat writes it. */
fun preview(blocks: List<Node>, server: Server): String {
    fun flat(n: Node): String = when (n.t) {
        "spoiler" -> "▒▒▒"
        "mention" -> "@" + server.nameOf(n.id)
        else -> n.text + n.c.joinToString("") { flat(it) }
    }
    val line = blocks.map { flat(it).map { c -> if (c.isWhitespace()) ' ' else c }.joinToString("").replace(SPACES, " ").trim() }.filter { it.isNotEmpty() }.joinToString(" · ")
    return if (line.length <= PREVIEW) line else line.substring(0, line.offsetByCodePoints(0, minOf(PREVIEW, line.codePointCount(0, line.length))))
}

private const val PREVIEW = 140

/** A block as it is read aloud: a spoiler that is not open says that it is one. */
private fun spoken(block: Node, server: Server, spoilers: Spoilers, first: Int): String {
    var number = first
    fun say(n: Node): String {
        if (n.t == "spoiler" && number++ !in spoilers.open) {
            number += n.c.sumOf(::spoilersIn)
            return t("chat.spoiler")
        }
        return if (n.c.isEmpty()) plain(n, server) else n.c.joinToString("") { say(it) }
    }
    return if (block.t == "pre") block.text else block.c.joinToString("") { say(it) }
}

fun spoken(blocks: List<Node>, server: Server, spoilers: Spoilers): String {
    var first = 0
    return blocks.joinToString("\n") { b -> spoken(b, server, spoilers, first).also { first += spoilersIn(b) } }
}

/** The links of a text that can be seen, each once: what they open, and how they are written. */
fun links(blocks: List<Node>, spoilers: Spoilers): Map<String, String> {
    val out = LinkedHashMap<String, String>()
    var number = 0
    fun see(n: Node, covered: Boolean) {
        val hidden = covered || (n.t == "spoiler" && number++ !in spoilers.open)
        if (n.t == "link" && !hidden) out[n.href.ifEmpty { n.text }] = n.text
        n.c.forEach { see(it, hidden) }
    }
    blocks.forEach { see(it, false) }
    return out
}

/** How many spoilers a text has. */
fun spoilersIn(blocks: List<Node>): Int = blocks.sumOf(::spoilersIn)
