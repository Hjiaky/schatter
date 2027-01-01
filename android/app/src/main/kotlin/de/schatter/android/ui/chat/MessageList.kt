package de.schatter.android.ui.chat

import androidx.compose.animation.animateColorAsState
import androidx.compose.animation.core.RepeatMode
import androidx.compose.animation.core.animateFloat
import androidx.compose.animation.core.infiniteRepeatable
import androidx.compose.animation.core.rememberInfiniteTransition
import androidx.compose.animation.core.tween
import androidx.compose.foundation.background
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.PaddingValues
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.wrapContentHeight
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.LazyListState
import androidx.compose.foundation.lazy.rememberLazyListState
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.runtime.Composable
import androidx.compose.runtime.CompositionLocalProvider
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.SideEffect
import androidx.compose.runtime.derivedStateOf
import androidx.compose.runtime.getValue
import androidx.compose.runtime.key
import androidx.compose.runtime.mutableIntStateOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.rememberUpdatedState
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.setValue
import androidx.compose.runtime.snapshotFlow
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.alpha
import androidx.compose.ui.draw.clip
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.layout.onSizeChanged
import androidx.compose.ui.platform.LocalDensity
import androidx.compose.ui.platform.LocalViewConfiguration
import androidx.compose.ui.platform.ViewConfiguration
import androidx.compose.ui.platform.testTag
import androidx.compose.ui.semantics.LiveRegionMode
import androidx.compose.ui.semantics.clearAndSetSemantics
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.liveRegion
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.style.TextAlign
import androidx.compose.ui.unit.dp
import androidx.lifecycle.Lifecycle
import androidx.lifecycle.compose.LocalLifecycleOwner
import androidx.lifecycle.compose.collectAsStateWithLifecycle
import androidx.lifecycle.compose.currentStateAsState
import de.schatter.android.core.ChannelKind
import de.schatter.android.core.Line
import de.schatter.android.core.Log
import de.schatter.android.core.Server
import de.schatter.android.core.Spot
import de.schatter.android.core.Unsent
import de.schatter.android.core.isEncrypted
import de.schatter.android.core.text
import de.schatter.android.ui.Place
import de.schatter.android.ui.Words
import de.schatter.android.ui.app
import de.schatter.android.ui.lineText
import de.schatter.android.ui.parts.Button
import de.schatter.android.ui.parts.Icon
import de.schatter.android.ui.parts.Kind
import de.schatter.android.ui.parts.Say
import de.schatter.android.ui.parts.press
import de.schatter.android.ui.said
import de.schatter.android.ui.shell.clearWhy
import de.schatter.android.ui.t
import de.schatter.android.ui.theme.*
import de.schatter.android.ui.tn
import kotlinx.coroutines.delay
import kotlinx.coroutines.flow.distinctUntilChanged
import kotlinx.coroutines.flow.dropWhile
import kotlinx.coroutines.flow.filter
import kotlinx.coroutines.flow.first
import kotlinx.coroutines.launch
import kotlinx.coroutines.withTimeoutOrNull
import java.time.LocalDate
import java.time.format.DateTimeFormatter
import java.time.format.FormatStyle

/** So near to its lower edge the list follows what comes, as in Chat.svelte. */
private val NEAR = 64.dp
/** This many rows before its end a list asks for the next page: a quick thumb does not reach it. */
private const val AHEAD = 20
/** How long the message one jumped to is lit. */
private const val LIT_MS = 2500L
/** A jump whose message does not come is given up, so that it does not happen much later. */
private const val JUMP_MS = 20_000L

/** What the list remembers between two drawings, without being drawn again for it. */
private class Before(var rows: List<Row>, var log: Log, var said: Spot?) {
    /** To the newest, as soon as it is held. */
    var down = false
}

/**
 * The messages of a channel that is open ([de.schatter.android.core.Chat.open]), the newest below.
 * It is laid out from below, so what grows or is added further up moves nothing that is read, and
 * the keyboard pushes the newest up with it.
 */
@Composable
fun MessageList(server: Server, channel: String, log: Log, modifier: Modifier = Modifier) =
    key(server.address, channel) { Messages(server, channel, log, modifier) }

@Composable
private fun Messages(server: Server, channel: String, log: Log, modifier: Modifier) {
    val app = app
    val chat = app.core.chat
    val calm = LocalCalm.current
    val scope = rememberCoroutineScope()
    val list = rememberLazyListState()
    val me = server.me?.id ?: ""
    val dm = server.dm(channel)
    val room = server.channel(channel)
    // A conversation never opened is unread from its beginning; a channel the server says nothing of is read.
    val last = room?.lastSeq ?: dm?.lastSeq ?: 0
    val read = if (dm != null) dm.readSeq ?: 0 else room?.readSeq ?: last

    val pages = app.nav.pages.isNotEmpty()
    val life by LocalLifecycleOwner.current.lifecycle.currentStateAsState()
    val here = life.isAtLeast(Lifecycle.State.RESUMED) && !pages && server.ready
    val near = with(LocalDensity.current) { NEAR.roundToPx() }
    val low by remember(near) { derivedStateOf { list.firstVisibleItemIndex == 0 && list.firstVisibleItemScrollOffset < near } }
    val newest = low && log.loaded && !log.moreAfter

    val reading = rememberSaveable(saver = Reading.Saver) { Reading().also { it.look(read, last, server.ready, false) } }
    LaunchedEffect(read, last, here, newest) {
        reading.look(read, last, here, newest)?.let { chat.read(server.address, channel, it) }
    }

    val unsent = server.unsent.filter { it.channel == channel }
    val rows = remember(log, unsent, reading.line, me) { rowsOf(log, unsent, reading.line, me) }

    var height by remember { mutableIntStateOf(0) }
    var lit by remember { mutableStateOf<String?>(null) }
    val jump by chat.jump.collectAsStateWithLifecycle()
    val said by chat.said.collectAsStateWithLifecycle()
    val before = remember { Before(rows, log, said) }

    fun mine(spot: Spot?) = spot != null && spot.server == server.address && spot.channel == channel

    // Read here and not only below: what is read in there does not have the list drawn again.
    val (high, word, goal) = Triple(height, said, jump)
    // After the rows are new and before they are laid out: where the list stands then.
    SideEffect {
        val seen = list.layoutInfo.visibleItemsInfo
        if (word !== before.said) {
            before.said = word
            if (mine(word)) before.down = true
        }
        val to = goal?.takeIf { mine(it) && high > 0 }
        val at = if (to == null) -1 else rows.indexOfFirst { it.unsent == null && it.holds(to.id) }
        val stand = when {
            to != null && at >= 0 -> {
                chat.jumped(to)
                before.down = false
                lit = to.id
                val there = seen.firstOrNull { it.key == rows[at].key }
                if (rows === before.rows && there != null && there.offset >= 0 && there.offset + there.size <= high) null
                else Stand(at, -high * 2 / 5)
            }
            before.down && log.loaded && !log.moreAfter -> Stand(0, 0).also { before.down = false }
            rows === before.rows -> null
            low && before.log.loaded && !before.log.moreAfter -> Stand(0, 0)
            else -> hold(before.rows, rows, seen.map { Seen(it.key as String, it.index, it.offset) })
        }
        before.rows = rows
        before.log = log
        if (stand != null) list.requestScrollToItem(stand.index, stand.offset)
    }

    LaunchedEffect(jump) {
        val to = jump?.takeIf(::mine) ?: return@LaunchedEffect
        // Gone, or never there: the core goes to the newest, and the server's word is shown.
        val no = withTimeoutOrNull(JUMP_MS) { app.core.frames.first { it.server == server.address && it.t == "error" && it.frame.text("ref") == to.id } }
        chat.jumped(to)
        if (no != null) app.nav.remark = no.frame.text("message") ?: no.frame.text("code")
    }
    LaunchedEffect(lit) {
        if (lit == null) return@LaunchedEffect
        delay(LIT_MS)
        lit = null
    }
    Paging(list, rows, log, { chat.more(server.address, channel) }, { chat.more(server.address, channel, newer = true) })

    val atNewest by rememberUpdatedState(newest)
    val held by rememberUpdatedState(rows)
    LaunchedEffect(Unit) {
        // Where one stopped, for the core: after a loss it reads on from there.
        snapshotFlow {
            val top = list.layoutInfo.visibleItemsInfo.lastOrNull()?.index ?: -1
            when {
                list.isScrollInProgress || top < 0 || held.isEmpty() -> UNKNOWN
                atNewest -> NEWEST
                else -> held[top.coerceAtMost(held.lastIndex)].message.seq
            }
        }.filter { it != UNKNOWN }.dropWhile { it == NEWEST }.distinctUntilChanged()
            .collect { chat.place(server.address, channel, it.takeIf { seq -> seq != NEWEST }) }
    }
    LaunchedEffect(Unit) {
        app.core.came.collect {
            if (it.server == server.address && it.message.channel == channel && it.message.author != me && !atNewest) reading.came++
        }
    }

    val encrypted = isEncrypted(channel)
    val label = room?.let { if (it.kind == ChannelKind.VOICE) it.name else "#${it.name}" } ?: dm?.let { server.nameOf(it.peer) } ?: ""
    val today = LocalDate.now()
    Box(modifier.fillMaxWidth().onSizeChanged { height = it.height }) {
        if (!log.loaded && rows.isEmpty()) Breath(Modifier.align(Alignment.Center))
        LazyColumn(
            Modifier.fillMaxSize().semantics { contentDescription = t("chat.log", "label" to label) },
            list, contentPadding = PaddingValues(bottom = S2), reverseLayout = true, verticalArrangement = Arrangement.Bottom,
        ) {
            items(rows.size, { rows[it].key }, { if (rows[it].unsent == null) "message" else "unsent" }) { at ->
                val row = rows[at]
                Column(Modifier.fillMaxWidth()) {
                    Happened(server, row.lines)
                    if (row.day != null) Edge(dayName(row.day, today), Modifier.padding(top = S5, bottom = S2))
                    if (row.line) UnreadLine()
                    if (row.unsent != null) Waiting(server, row, row.unsent)
                    // Further back there is likely no more to be read here: that is asked for by a tap alone.
                    else if (row.closed.isNotEmpty()) Edge(
                        tn("encrypted.before", row.closed.size),
                        (if (at == rows.lastIndex && log.moreBefore) Modifier.press({ chat.more(server.address, channel) }) else Modifier)
                            .heightIn(min = Touch).wrapContentHeight().testTag("closed-before"),
                    )
                    else {
                        val light by animateColorAsState(if (lit == row.message.id) look.accentSoft else Color.Transparent, tween(if (calm) 0 else DUR), label = "lit")
                        Box(Modifier.background(light)) {
                            MessageRow(
                                server, row.message, row.first,
                                onJump = { app.core.chat.around(server.address, channel, it) },
                                onReply = { app.compose(server.address, channel).replyTo(it) },
                            )
                        }
                    }
                    Happened(server, row.after)
                }
            }
            item("edge", "edge") {
                when {
                    !log.loaded -> {}
                    encrypted && (!log.moreBefore || closedOff(rows)) -> Begins(server, channel, log.lines.takeIf { rows.isEmpty() }.orEmpty())
                    log.moreBefore -> Box(Modifier.fillMaxWidth().padding(vertical = S5), Alignment.Center) { Breath() }
                    else -> Edge(
                        when {
                            dm != null && channel in server.sealed -> t("chat.dm.sealed")
                            dm != null -> t("chat.dm.notice") + " " + clearWhy(server, dm)
                            server.isGuest -> t("chat.guest.start")
                            else -> t(if (room?.kind == ChannelKind.VOICE) "chat.startVoice" else "chat.start", "name" to (room?.name ?: ""))
                        },
                        Modifier.padding(top = S5, bottom = S4),
                    )
                }
            }
        }
        if (log.loaded && !newest) {
            val new = if (log.moreAfter) reading.came else remember(log, reading.seen, server.blocked) {
                log.messages.count { it.seq > reading.seen && it.author != me && it.author !in server.blocked }
            }
            ToNewest(new, Modifier.align(Alignment.BottomCenter)) {
                if (log.moreAfter) {
                    before.down = true
                    chat.newest(server.address, channel)
                } else scope.launch {
                    if (!calm && list.firstVisibleItemIndex < AHEAD) list.animateScrollToItem(0) else list.scrollToItem(0)
                }
            }
        }
    }
}

private const val UNKNOWN = Long.MIN_VALUE
private const val NEWEST = Long.MIN_VALUE + 1

/** Asks for the next page while there is still something to read before the end, up and down. */
@Composable
private fun Paging(list: LazyListState, rows: List<Row>, log: Log, older: () -> Unit, newer: () -> Unit) {
    LaunchedEffect(rows, log) {
        if (!log.moreBefore && !log.moreAfter) return@LaunchedEffect
        snapshotFlow {
            val info = list.layoutInfo
            // Until the rows are laid out the numbers are those of the rows before them.
            if (info.totalItemsCount != rows.size + 1 || info.visibleItemsInfo.isEmpty()) false to false
            else (info.visibleItemsInfo.last().index >= rows.size - AHEAD) to (info.visibleItemsInfo.first().index <= AHEAD)
        }.distinctUntilChanged().collect { (top, bottom) ->
            if (top && log.moreBefore && !closedOff(rows)) older()
            if (bottom && log.moreAfter) newer()
        }
    }
}

/** What is oldest is closed here, a page of it and more: a phone that came late is not to go through all that was ever written. */
private fun closedOff(rows: List<Row>) = (rows.lastOrNull()?.closed?.size ?: 0) >= CLOSED_MOST
private const val CLOSED_MOST = 50

/** What happened in an encrypted channel, made by this phone: no message of anybody, and none of the server's. */
@Composable
private fun Happened(server: Server, lines: List<Line>) {
    for (line in lines) lineText(server, line)?.let { Edge(it, Modifier.padding(vertical = S2)) }
}

/** The beginning of an encrypted channel, as far as this phone can read it. */
@Composable
private fun Begins(server: Server, channel: String, lines: List<Line>) = Column(Modifier.fillMaxWidth(), Arrangement.spacedBy(S2), Alignment.CenterHorizontally) {
    val nav = app.nav
    Edge(t("encrypted.begin"), Modifier.padding(top = S5))
    Edge(t("encrypted.trialWhy"), Modifier)
    val known = server.encrypted(channel)
    if (known?.keeper == true && known.readers.size == 1) Button(t("encrypted.letPeopleIn"), { nav.to(Place.Readers(server.address, channel)) })
    Happened(server, lines)
    Box(Modifier.height(S2))
}

/** What is said at the edges of a conversation, and between its days. */
@Composable
private fun Edge(text: String, modifier: Modifier) =
    Say(text, Modifier.fillMaxWidth().then(modifier).padding(horizontal = S5), Small, look.text3, TextAlign.Center)

/** The day as Chat.svelte names it. */
internal fun dayName(day: LocalDate, today: LocalDate): String = when (day) {
    today -> t("core.day.today")
    today.minusDays(1) -> t("core.day.yesterday")
    else -> DateTimeFormatter.ofLocalizedDate(FormatStyle.FULL).withLocale(Words.locale).format(day)
}

@Composable
private fun UnreadLine() = Row(Modifier.fillMaxWidth().padding(horizontal = S4).padding(top = S4), Arrangement.spacedBy(S3), Alignment.CenterVertically) {
    Box(Modifier.weight(1f).height(1.dp).background(look.accent))
    Say(t("android.chat.unreadFrom"), style = SmallStrong, color = look.accent, lines = 1)
    Box(Modifier.weight(1f).height(1.dp).background(look.accent))
}

/** Something is on its way. */
@Composable
private fun Breath(modifier: Modifier = Modifier) {
    val loading = t("chat.loading")
    val strength = if (LocalCalm.current) 0.7f else {
        val breath by rememberInfiniteTransition(label = "breath").animateFloat(0.3f, 1f, infiniteRepeatable(tween(900), RepeatMode.Reverse), label = "breath")
        breath
    }
    Box(modifier.size(S2).alpha(strength).clip(CircleShape).background(look.text3).semantics { contentDescription = loading })
}

/** Back to the newest message, and how many came since one left it. */
@Composable
private fun ToNewest(new: Int, modifier: Modifier, onClick: () -> Unit) {
    // The web client writes it into a sentence; here there is room for what one presses.
    val text = if (new > 0) tn("android.chat.new", new) else t("chat.jumpPresent").substringAfter("<link>").substringBefore("</link>")
    Row(
        modifier.padding(S2).press(onClick, radius = Touch / 2, ground = if (new > 0) look.accent else look.fill, pressed = if (new > 0) look.accentStrong else look.fillHover)
            .heightIn(min = Touch).padding(horizontal = S4),
        Arrangement.spacedBy(S2), Alignment.CenterVertically,
    ) {
        val ink = if (new > 0) look.onAccent else look.text
        Icon("chevron", size = 16.dp, color = ink)
        Say(text, style = SmallStrong, color = ink, lines = 1)
    }
}

/** A finger that rests on a message nobody has yet opens no menu for it. */
private class NoLongPress(of: ViewConfiguration) : ViewConfiguration by of {
    override val longPressTimeoutMillis: Long get() = Int.MAX_VALUE.toLong()
}

/** A message the server has not confirmed: fainter while it is on its way; refused or lost, with why and what to do. */
@Composable
private fun Waiting(server: Server, row: Row, m: Unsent) {
    val chat = app.core.chat
    val config = LocalViewConfiguration.current
    val words = server.nameOf(row.message.author) + ": " + m.blocks.joinToString("\n") { plain(it, server) }
    Box(Modifier.alpha(if (m.failed == null) 0.55f else 1f).clearAndSetSemantics { contentDescription = words }) {
        CompositionLocalProvider(LocalViewConfiguration provides remember(config) { NoLongPress(config) }) { MessageRow(server, row.message, row.first) }
    }
    // The core has it, and sends it once the channel has its key.
    if (m.failed == null && isEncrypted(m.channel) && server.encrypted(m.channel)?.access?.open != true)
        Say(t("encrypted.sendWait"), Modifier.padding(start = S4 + 36.dp + S3, end = S4).semantics { liveRegion = LiveRegionMode.Polite }, Small, look.text3)
    if (m.failed != null) Column(Modifier.fillMaxWidth().padding(start = S4 + 36.dp + S3, end = S4)) {
        Row(Modifier.padding(top = S1), Arrangement.spacedBy(S2), Alignment.CenterVertically) {
            Icon("warning", size = 14.dp, color = look.danger)
            Say(said(m.failed).ifEmpty { t("core.msg.sendingFailed") }, style = Small, color = look.danger)
        }
        Row(Modifier.padding(top = S1), Arrangement.spacedBy(S2)) {
            Button(t("chat.sendAgain"), { chat.again(server.address, m) })
            Button(t("chat.discard"), { chat.discard(server.address, m) }, kind = Kind.QUIET)
        }
    }
}
