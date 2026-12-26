package de.schatter.android.ui.cards

import android.os.SystemClock
import androidx.compose.foundation.background
import androidx.compose.foundation.border
import androidx.compose.foundation.horizontalScroll
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.BoxScope
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.FlowRow
import androidx.compose.foundation.layout.PaddingValues
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.WindowInsets
import androidx.compose.foundation.layout.aspectRatio
import androidx.compose.foundation.layout.asPaddingValues
import androidx.compose.foundation.layout.fillMaxHeight
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.navigationBars
import androidx.compose.foundation.layout.offset
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.requiredSize
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.statusBarsPadding
import androidx.compose.foundation.layout.widthIn
import androidx.compose.foundation.lazy.grid.GridCells
import androidx.compose.foundation.lazy.grid.GridItemSpan
import androidx.compose.foundation.lazy.grid.LazyGridScope
import androidx.compose.foundation.lazy.grid.LazyVerticalGrid
import androidx.compose.foundation.lazy.grid.items
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.derivedStateOf
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableLongStateOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.platform.LocalDensity
import androidx.compose.ui.platform.LocalHapticFeedback
import androidx.compose.ui.semantics.LiveRegionMode
import androidx.compose.ui.semantics.ProgressBarRangeInfo
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.semantics.clearAndSetSemantics
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.heading
import androidx.compose.ui.semantics.liveRegion
import androidx.compose.ui.semantics.progressBarRangeInfo
import androidx.compose.ui.semantics.selected
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.style.TextAlign
import androidx.compose.ui.unit.Dp
import androidx.compose.ui.unit.dp
import androidx.lifecycle.compose.collectAsStateWithLifecycle
import de.schatter.android.core.CaseState
import de.schatter.android.core.Item
import de.schatter.android.core.Server
import de.schatter.android.core.caseStepMs
import de.schatter.android.core.casesCounting
import de.schatter.android.core.casesDone
import de.schatter.android.core.casesOn
import de.schatter.android.ui.app
import de.schatter.android.ui.parts.Avatar
import de.schatter.android.ui.parts.Bar
import de.schatter.android.ui.parts.Button
import de.schatter.android.ui.parts.IconButton
import de.schatter.android.ui.parts.Kind
import de.schatter.android.ui.parts.Say
import de.schatter.android.ui.parts.Segments
import de.schatter.android.ui.parts.Sheet
import de.schatter.android.ui.parts.SheetBody
import de.schatter.android.ui.parts.press
import de.schatter.android.ui.t
import de.schatter.android.ui.theme.*
import de.schatter.android.ui.tn
import kotlinx.coroutines.CoroutineStart
import kotlinx.coroutines.Job
import kotlinx.coroutines.delay
import kotlinx.coroutines.launch

/** An item on the shelf: how it looks, and what is said of it. */
private class Shelved(val item: Item, val art: Art, val facts: Facts)

private enum class Order { NEW, RARE }

/** `m:ss` of what is left. */
internal fun clock(ms: Long): String = ((ms.coerceAtLeast(0) + 999) / 1000).let { "%d:%02d".format(it / 60, it % 60) }

/** What one has of cases on a server, on one page (client/src/components/Collection.svelte). */
@Composable
fun CollectionPage(server: String) {
    val servers by app.core.servers.collectAsStateWithLifecycle()
    Box(Modifier.fillMaxSize()) {
        val s = servers.firstOrNull { it.address == server }
        if (s != null) Collection(s) else Top()
    }
}

@Composable
private fun Top() = Bar(Modifier.statusBarsPadding()) {
    IconButton("left", t("android.back"), app.nav::back)
    Say(t("cases.title"), Modifier.weight(1f).semantics { heading() }, BodyStrong, lines = 1)
}

@Composable
private fun BoxScope.Collection(server: Server) {
    val app = app
    val core = app.core
    val settings by app.store.settings.collectAsStateWithLifecycle()
    val scope = rememberCoroutineScope()
    val density = LocalDensity.current
    val haptic = LocalHapticFeedback.current
    val calm = LocalCalm.current
    val cases = server.cases ?: CaseState()
    val room = server.info?.limits?.items?.takeIf { it > 0 }

    // News of new cases is seen by whoever looks at this.
    LaunchedEffect(server.caseGain) { if (server.caseGain != null) core.sawCases(server.address) }

    // ------------------------------------------------------------- opening

    val opening = remember { Opening() }
    var job by remember { mutableStateOf<Job?>(null) }
    /** The server has been asked and has not answered. */
    var asking by remember { mutableStateOf(false) }
    var refusal by remember { mutableStateOf<String?>(null) }
    var wonId by remember { mutableStateOf<String?>(null) }
    /** What was held when a case was asked for: until its picture is shown, nothing newer is. */
    var before by remember { mutableStateOf<Set<String>?>(null) }
    val busy = asking || opening.runs
    val blocked = when {
        !server.casesOn -> "cases.refused.off"
        cases.n == 0 -> "cases.refused.none"
        room != null && cases.items.size >= room -> "cases.refused.full"
        else -> null
    }

    fun open() {
        if (busy || blocked != null) return
        job?.cancel()
        opening.reset()
        refusal = null
        wonId = null
        before = cases.items.map(Item::id).toSet()
        asking = true
        job = scope.launch {
            val reel = Reel.thrown()
            // The strip means nothing: its pictures are made while the server answers.
            launch { if (!calm) opening.prepare(reel, density) }
            val answer = core.cases.open(server.address)
            val item = answer.item
            if (item != null) {
                wonId = item.id
                val volume = if (settings.sounds) settings.cueVolume.coerceIn(0f, 1f) else 0f
                // Its first step is taken at once, so that the case does not stand closed for a moment.
                launch(start = CoroutineStart.UNDISPATCHED) { opening.run(item.art(), reel, calm, density, volume, haptic) }
            } else {
                refusal = answer.refused
                before = null
            }
            asking = false
        }
    }
    LaunchedEffect(opening.phase) { if (opening.phase == Phase.REVEAL) before = null }

    // -------------------------------------------------------------- shelf

    var only by rememberSaveable { mutableStateOf<Int?>(null) }
    var order by rememberSaveable { mutableStateOf(Order.NEW) }
    var chosen by rememberSaveable { mutableStateOf<String?>(null) }

    val items = before?.let { ids -> cases.items.filter { it.id in ids } } ?: cases.items
    // The server lists them oldest first. What is said of an item follows from it alone.
    val all = remember(items) {
        val arts = items.map(Item::art)
        val facts = factsOf(arts)
        List(items.size) { Shelved(items[it], arts[it], facts[it]) }.asReversed()
    }
    val held = remember(all) { all.map { it.art.tier }.toSortedSet() }
    // A filter for a tier of which nothing is left shows everything again.
    val tier = only?.takeIf { it in held }
    val shelf = remember(all, tier, order) {
        val kept = if (tier == null) all else all.filter { it.art.tier == tier }
        // A sort keeps the order of equals: within a tier the newest stay first.
        if (order == Order.RARE) kept.sortedWith(compareByDescending<Shelved> { it.art.tier }.thenByDescending { it.art.heat }) else kept
    }

    Column(Modifier.fillMaxSize()) { Top(); LazyVerticalGrid(
        GridCells.Adaptive(132.dp), Modifier.fillMaxSize(),
        contentPadding = PaddingValues(S4, S2, S4, S5 + WindowInsets.navigationBars.asPaddingValues().calculateBottomPadding()),
        horizontalArrangement = Arrangement.spacedBy(S2), verticalArrangement = Arrangement.spacedBy(S2),
    ) {
        wide("stage") {
            Column(Modifier.fillMaxWidth().widthIn(max = 560.dp), Arrangement.spacedBy(S3)) {
                val said = when {
                    asking -> t("cases.asking")
                    opening.phase == Phase.REVEAL -> opening.won?.let { t("cases.wonSaid", "tier" to it.rank.name, "finish" to factsOf(it).finishName) }
                    else -> null
                }
                // What happened is said to a screen reader too: the picture is not.
                Scene(opening, Modifier.semantics { liveRegion = LiveRegionMode.Polite; if (said != null) contentDescription = said }) { won ->
                    TierName(won)
                    About(won, remember(won) { factsOf(won) }, TextAlign.Center)
                }
                if (server.casesOn) Button(
                    t(if (asking) "cases.asking" else if (opening.phase == Phase.REVEAL) "cases.openAnother" else "cases.open"),
                    ::open, Modifier.fillMaxWidth(), Kind.PRIMARY, enabled = !busy && blocked == null,
                )
                if (opening.phase == Phase.REVEAL && wonId != null) {
                    if (cases.worn == wonId) Say(t("cases.onCard"), Modifier.fillMaxWidth().semantics { liveRegion = LiveRegionMode.Polite }, Small, look.text2, TextAlign.Center)
                    else if (cases.items.any { it.id == wonId }) Button(t("cases.wear"), { core.cases.wear(server.address, wonId) }, Modifier.fillMaxWidth(), enabled = server.ready)
                }
                Say(if (cases.n == 0) t("cases.heldNone") else tn("cases.held", cases.n), Modifier.fillMaxWidth(), color = look.text2, align = TextAlign.Center)
                val wrong = refusal
                if (wrong != null) Say(t(wrong, "max" to (room ?: 0)), Modifier.semantics { liveRegion = LiveRegionMode.Assertive }, Small, look.danger)
                else if (blocked == "cases.refused.full") Say(t(blocked, "max" to room), style = Small, color = look.text2)
                if (server.casesOn) Odds()
            }
        }
        wide("how") { How(server) }
        wide("mine") { Mine(server, cases.worn != null) }
        wide("shelf") {
            Column(Modifier.fillMaxWidth().padding(top = S4), Arrangement.spacedBy(S2)) {
                Heading(if (room != null) t("cases.items.titleOf", "count" to items.size, "max" to room) else t("cases.items.title", "count" to items.size))
                Say(t(if (items.isEmpty()) "cases.items.none" else "cases.items.hint"), style = Small, color = look.text2)
                if (items.size > 1) {
                    Tiers(held.toList(), tier) { only = it }
                    Segments(listOf(Order.NEW to t("cases.items.newest"), Order.RARE to t("cases.items.rarest")), order, { order = it }, Modifier.semantics { contentDescription = t("cases.items.order") })
                }
            }
        }
        items(shelf, key = { it.item.id }, contentType = { "item" }) { Tile(it, worn = it.item.id == cases.worn, chosen = it.item.id == chosen) { chosen = it.item.id } }
    } }

    // What the web client shows beside the shelf comes up from below. One that is gone is not the chosen one.
    val picked = all.firstOrNull { it.item.id == chosen }
    if (picked != null) Picked(server, picked, worn = cases.worn == picked.item.id) { chosen = null }
}

/** A row of the grid's whole width. */
private fun LazyGridScope.wide(key: String, content: @Composable () -> Unit) =
    item(key, { GridItemSpan(maxLineSpan) }, key) { Box(contentAlignment = Alignment.TopCenter) { content() } }

@Composable
private fun Heading(text: String) = Say(text, Modifier.semantics { heading() }, BodyStrong)

/** A tier's colour: data, as a group's colour is. */
@Composable
private fun Swatch(tier: Tier, size: Dp = 10.dp) = Box(Modifier.size(size).clip(CircleShape).background(tier.colour))

@Composable
private fun TierName(art: Art) = Row(horizontalArrangement = Arrangement.spacedBy(S2), verticalAlignment = Alignment.CenterVertically) {
    Swatch(art.rank)
    Say(art.rank.name, style = Large)
}

@Composable
private fun About(art: Art, facts: Facts, align: TextAlign = TextAlign.Unspecified) = Say(
    t("cases.item.about", "finish" to facts.finishName, "pattern" to facts.pattern, "heat" to art.heatText()) + " " + t("cases.odds.of", "n" to art.rank.odds),
    style = Small, color = look.text2, align = align,
)

/** What a case may hold, where one is opened. */
@Composable
private fun Odds() = FlowRow(horizontalArrangement = Arrangement.spacedBy(S3), verticalArrangement = Arrangement.spacedBy(S1)) {
    Say(t("cases.odds.title"), style = Small, color = look.text3)
    for (tier in Tiers) Row(Modifier.semantics(mergeDescendants = true) { }, Arrangement.spacedBy(S1), Alignment.CenterVertically) {
        Swatch(tier)
        Say(tier.name, style = Small, color = look.text2)
        Say(tier.odds.toString(), style = Small)
    }
}

/** How cases are earned, how many were today, and the clock to the next. */
@Composable
private fun How(server: Server) = Column(Modifier.fillMaxWidth().widthIn(max = 560.dp).padding(top = S4), Arrangement.spacedBy(S2)) {
    val limits = server.info?.limits
    val minutes = limits?.caseMinutes?.takeIf { it > 0 }
    val daily = limits?.casesDaily?.takeIf { it > 0 }
    val earning = server.atLeast(de.schatter.android.core.Role.REGULAR)
    Heading(t("cases.how.title"))
    if (!server.casesOn) {
        Say(t("cases.off"), style = Small, color = look.text2)
        return@Column
    }
    val how = if (minutes != null && daily != null) tn("cases.earn", minutes, "daily" to daily) else t("cases.earnPlain")
    val today = if (daily == null) "" else " " + t("cases.today", "today" to (server.cases?.today ?: 0).coerceAtMost(daily), "daily" to daily)
    Say(how + today, style = Small, color = look.text2)
    Say(t(if (earning) "cases.group.in" else "cases.group.out"), style = Small, color = look.text2)
    val step = server.caseStepMs
    if (!earning || step == null) return@Column
    if (server.casesDone) {
        Say(t("cases.timer.done"), style = Small, color = look.text2)
        return@Column
    }
    // An estimate on the phone's clock, put right whenever the server says how far it is.
    var now by remember { mutableLongStateOf(SystemClock.elapsedRealtime()) }
    LaunchedEffect(server.caseClock) {
        now = SystemClock.elapsedRealtime()
        while (server.caseClock.since != null) {
            delay(1000)
            now = SystemClock.elapsedRealtime()
        }
    }
    val counted by remember(server.caseClock, step) { derivedStateOf { server.caseClock.at(now).coerceIn(0, step) } }
    val part = counted / step.toFloat()
    Box(
        Modifier.fillMaxWidth().height(S1).clip(CircleShape).background(look.fillHover)
            .semantics { progressBarRangeInfo = ProgressBarRangeInfo(part, 0f..1f) },
    ) { Box(Modifier.fillMaxWidth(part).fillMaxHeight().clip(CircleShape).background(look.accent)) }
    Say(t(if (server.casesCounting) "cases.timer.running" else "cases.timer.paused", "time" to clock(step - counted)), style = Small, color = look.text2)
}

/** One's own card, as the others see it. */
@Composable
private fun Mine(server: Server, wearing: Boolean) {
    val me = server.me ?: return
    val core = app.core
    val pictured = server.members[me.id]?.card != null
    Column(Modifier.fillMaxWidth().widthIn(max = 560.dp).padding(top = S4), Arrangement.spacedBy(S3)) {
        Heading(t("cases.card.title"))
        Column(Modifier.widthIn(max = 300.dp).fillMaxWidth().clip(RoundedCornerShape(RadiusL)).background(look.surfaceSide)) {
            SkinBand(server, me.id, Modifier.fillMaxWidth().aspectRatio(300f / 96))
            // Half of the face is on the picture; the name starts under it, never on it.
            Row(Modifier.height(56.dp).padding(horizontal = S4), Arrangement.spacedBy(S3)) {
                Box(Modifier.offset(y = (-28).dp).requiredSize(64.dp).clip(CircleShape).background(look.surfaceSide)) { Avatar(server, me.id, 64.dp) }
                Say(server.nameOf(me.id), Modifier.padding(top = S2), BodyStrong, lines = 1)
            }
        }
        val about = when {
            pictured && wearing -> "cases.card.covered"
            pictured -> "cases.card.picture"
            wearing -> "cases.card.wearing"
            else -> "cases.card.plain"
        }
        Say(t(about), style = Small, color = look.text2)
        if (wearing) Button(t("cases.takeOff"), { core.cases.wear(server.address, null) }, enabled = server.ready)
    }
}

/** Which tier to show: those of which there is something, all in one row under the thumb. */
@Composable
private fun Tiers(held: List<Int>, chosen: Int?, onChoose: (Int?) -> Unit) = Row(
    Modifier.fillMaxWidth().horizontalScroll(rememberScrollState()).semantics { contentDescription = t("cases.items.show") },
    Arrangement.spacedBy(S2),
) {
    for (rank in listOf(null) + held) {
        val on = rank == chosen
        Row(
            Modifier.semantics { selected = on }.press({ onChoose(rank) }, ground = if (on) look.chipOn else look.fill, role = Role.RadioButton)
                .heightIn(min = Touch).padding(horizontal = S3),
            Arrangement.spacedBy(S2), Alignment.CenterVertically,
        ) {
            if (rank != null) Swatch(Tiers[rank])
            Say(if (rank == null) t("cases.items.all") else Tiers[rank].name, style = Small, color = if (on) look.text else look.text2, lines = 1)
        }
    }
}

/** A small picture, its tier's colour under it, and two lines. Only those in view are there at all. */
@Composable
private fun Tile(it: Shelved, worn: Boolean, chosen: Boolean, onPick: () -> Unit) {
    val finish = it.facts.finishName
    val said = t(
        if (worn) "cases.item.saidWorn" else "cases.item.said",
        "tier" to it.art.rank.name, "finish" to finish, "pattern" to it.facts.pattern, "heat" to it.art.heatText(),
    )
    val ring = if (chosen) look.text else if (worn) look.accent else Color.Transparent
    Column(Modifier.press(onPick, ground = look.surfaceSide, label = said).border(2.dp, ring, RoundedCornerShape(RadiusS)).semantics { selected = chosen }) {
        SkinBand(it.art, Modifier.fillMaxWidth().aspectRatio(300f / 96), still = true)
        Box(Modifier.fillMaxWidth().height(S1).background(it.art.rank.colour))
        Column(Modifier.padding(horizontal = S2, vertical = S1).clearAndSetSemantics { }) {
            Say(finish, style = Small, lines = 1)
            if (worn) Say(t("cases.item.worn"), style = Small, color = look.accent, lines = 1)
            else Say(t("cases.item.short", "pattern" to it.facts.pattern, "heat" to it.art.heatText()), style = Small, color = look.text3, lines = 1)
        }
    }
}

/** The item one chose, as large as on a card and moving: to look at, to wear, to give up. */
@Composable
private fun BoxScope.Picked(server: Server, it: Shelved, worn: Boolean, onClose: () -> Unit) {
    val core = app.core
    var discarding by remember(it.item.id) { mutableStateOf(false) }
    Sheet(onClose, t("cases.picked.label"), heading = false) {
        SheetBody {
            Box(Modifier.fillMaxWidth().aspectRatio(300f / 96).border(2.dp, it.art.rank.colour, RoundedCornerShape(RadiusS)).padding(2.dp).clip(RoundedCornerShape(RadiusS))) {
                SkinBand(it.art, Modifier.fillMaxSize())
            }
            Column(verticalArrangement = Arrangement.spacedBy(S1)) {
                TierName(it.art)
                About(it.art, it.facts)
            }
            if (discarding) {
                Say(t("cases.discard.ask"), Modifier.semantics { liveRegion = LiveRegionMode.Assertive })
                Row(Modifier.fillMaxWidth(), Arrangement.spacedBy(S3)) {
                    Button(t("cases.discard.keep"), { discarding = false }, Modifier.weight(1f))
                    Button(t("cases.discard.do"), { core.cases.drop(server.address, it.item.id) }, Modifier.weight(1f), Kind.DANGER, enabled = server.ready)
                }
            } else Row(Modifier.fillMaxWidth(), Arrangement.spacedBy(S3)) {
                Button(t("cases.discard"), { discarding = true }, kind = Kind.QUIET)
                if (worn) Button(t("cases.takeOff"), { core.cases.wear(server.address, null) }, Modifier.weight(1f), enabled = server.ready)
                else Button(t("cases.wear"), { core.cases.wear(server.address, it.item.id) }, Modifier.weight(1f), Kind.PRIMARY, enabled = server.ready)
            }
        }
    }
}
