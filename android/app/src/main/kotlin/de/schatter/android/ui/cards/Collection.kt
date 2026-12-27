package de.schatter.android.ui.cards

import android.os.SystemClock
import androidx.activity.compose.BackHandler
import androidx.compose.animation.core.Animatable
import androidx.compose.animation.core.tween
import androidx.compose.foundation.background
import androidx.compose.foundation.border
import androidx.compose.foundation.focusGroup
import androidx.compose.foundation.horizontalScroll
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.BoxScope
import androidx.compose.foundation.layout.BoxWithConstraints
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.ColumnScope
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
import androidx.compose.foundation.relocation.BringIntoViewRequester
import androidx.compose.foundation.relocation.bringIntoViewRequester
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.runtime.Composable
import androidx.compose.runtime.DisposableEffect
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
import androidx.compose.ui.draw.alpha
import androidx.compose.ui.draw.clip
import androidx.compose.ui.draw.drawWithContent
import androidx.compose.ui.focus.FocusRequester
import androidx.compose.ui.focus.focusRequester
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.geometry.Rect
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.platform.LocalInputModeManager
import androidx.compose.ui.input.InputMode
import androidx.compose.runtime.withFrameNanos
import androidx.compose.ui.graphics.Brush
import androidx.compose.ui.geometry.Size
import androidx.compose.runtime.mutableIntStateOf
import androidx.compose.foundation.lazy.grid.rememberLazyGridState
import androidx.compose.ui.graphics.graphicsLayer
import androidx.compose.ui.layout.boundsInRoot
import androidx.compose.ui.layout.onGloballyPositioned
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
import de.schatter.android.core.MAX_TIER
import de.schatter.android.core.Server
import de.schatter.android.core.caseStepMs
import de.schatter.android.core.casesCounting
import de.schatter.android.core.casesDone
import de.schatter.android.core.casesOn
import de.schatter.android.core.fusable
import de.schatter.android.core.fuseTakes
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
    val volume = if (settings.sounds) settings.cueVolume.coerceIn(0f, 1f) else 0f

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
    /** Items being fused, in place of the case; and why there are none, said when the button was pressed. */
    var crucible by remember { mutableStateOf<Crucible?>(null) }
    var explain by remember { mutableStateOf(false) }
    var madeId by remember { mutableStateOf<String?>(null) }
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

    /** The shelf as it was when items were given to be fused, until what came of them is shown. */
    var frozen by remember { mutableStateOf<List<Item>?>(null) }
    var only by rememberSaveable { mutableStateOf<Int?>(null) }
    var order by rememberSaveable { mutableStateOf(Order.NEW) }
    var chosen by rememberSaveable { mutableStateOf<String?>(null) }

    val items = before?.let { ids -> cases.items.filter { it.id in ids } } ?: cases.items

    // ------------------------------------------------------------- fusing

    val takes = server.fuseTakes
    /** Where the pictures on the shelf are, of those in view: a piece flies from there. */
    val places = remember { mutableMapOf<String, Rect>() }
    var pouring by remember { mutableStateOf<Job?>(null) }
    var heating by remember { mutableStateOf<Job?>(null) }
    val picking = crucible?.takeIf { it.heat != Heat.REVEAL }
    val counts = (0 until MAX_TIER).map { cases.fusable(it).size }
    val enough = takes > 0 && counts.any { it >= takes }

    /** What is held at this moment, not what was when the button was drawn. */
    fun heldNow() = core.server(server.address)?.cases ?: CaseState()

    /** The buttons under the crucible were just put there by a tap on "Fuse more": the second of a double one is not for them. */
    var fresh by remember { mutableStateOf(false) }
    /** The crucible was left: whoever goes by the keys goes on from the button that led in. */
    var left by remember { mutableStateOf(false) }
    val modes = LocalInputModeManager.current

    fun leave() {
        left = crucible != null
        pouring?.cancel()
        heating?.cancel()
        crucible = null
        refusal = null
    }

    fun fuseTier(rank: Int) {
        // From what came of the last ones: the light comes back.
        val dark = if (calm) 0f else crucible?.night ?: 0f
        val again = crucible?.heat == Heat.REVEAL
        leave()
        left = false
        fresh = again
        if (again) scope.launch {
            delay(300)
            fresh = false
        }
        madeId = null
        val fresh = Crucible(takes, rank, dark)
        crucible = fresh
        if (dark > 0) heating = scope.launch { fresh.dim(0f) }
    }

    fun startFusing(wanted: Int? = null) {
        explain = !server.casesOn || !enough
        if (explain) return
        job?.cancel()
        opening.reset()
        // The tier the shelf was showing, where there are enough of it; else the commonest there are.
        fuseTier(wanted ?: only?.takeIf { (counts.getOrNull(it) ?: 0) >= takes } ?: counts.indexOfFirst { it >= takes })
    }

    fun tap(n: Int, out: Boolean) {
        if (volume > 0) scope.launch { Sound.play("""{"fused":"laid","n":$n,"of":$takes,"out":$out}""", null, true, volume) }
    }

    /** How often one more was to go into a full crucible: it is said each time. */
    var tooMany by remember { mutableIntStateOf(0) }

    fun lay(c: Crucible, item: Item) {
        if (c.holds(item.id)) return
        if (c.full) {
            tooMany++
            scope.launch { c.nudge(calm, haptic) }
            return
        }
        tap(c.pieces.size, false)
        scope.launch { c.put(item.id, item.art(), places[item.id], calm, haptic) }
    }

    fun takeOut(c: Crucible, i: Int) {
        pouring?.cancel()
        val piece = c.slots.getOrNull(i) ?: return
        tap((c.pieces.size - 1).coerceAtLeast(0), true)
        scope.launch { c.take(i, places[piece.id], calm, haptic) }
    }

    /** The oldest that are left, one after another, until every place has one. */
    fun fill(c: Crucible) {
        refusal = null
        pouring?.cancel()
        pouring = scope.launch {
            for (item in heldNow().fusable(c.rank)) {
                if (c.full || c.heat != Heat.CHOOSE) break
                if (c.holds(item.id)) continue
                lay(c, item)
                delay(65)
            }
        }
    }

    fun fuse(c: Crucible) {
        if (!c.full || c.heat != Heat.CHOOSE) return
        pouring?.cancel()
        refusal = null
        frozen = heldNow().items
        heating = scope.launch {
            val waiting = launch(start = CoroutineStart.UNDISPATCHED) { c.ask(calm) }
            val answer = core.cases.fuse(server.address, c.pieces.map(Piece::id))
            waiting.cancel()
            val item = answer.item
            if (item != null) {
                madeId = item.id
                c.run(item.art(), calm, volume, haptic)
            } else {
                refusal = answer.refused
                frozen = null
                c.back()
            }
        }
    }
    // It is shown: the shelf has it now, and no longer what went into it.
    LaunchedEffect(crucible?.heat) { if (crucible?.heat == Heat.REVEAL) frozen = null }
    // What another device of ours gave away meanwhile, or put on the card, is not to be given up from here.
    LaunchedEffect(cases, crucible) { if (frozen == null) crucible?.let { c -> c.keep(cases.fusable(c.rank).mapTo(HashSet(), Item::id)) } }
    BackHandler(picking?.heat == Heat.CHOOSE) { leave() }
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

    val current = crucible
    if (current != null && picking != null) {
        val there = frozen ?: cases.items
        // What is given does not change the numbers before it is shown what came of it.
        val before = if (frozen == null) counts else (0 until MAX_TIER).map { cases.copy(items = there).fusable(it).size }
        Fusing(server, current, there, before, places, refusal, calm, tooMany, { if (!fresh) fuseTier(it) }, { if (!fresh) leave() }, { if (!fresh) fill(it) }, { if (!fresh) fuse(it) }, { takeOut(current, it) }) { item ->
            pouring?.cancel()
            refusal = null
            val i = current.slots.indexOfFirst { it?.id == item.id }
            if (i >= 0) takeOut(current, i) else lay(current, item)
        }
        return
    }

    // What came of it has been seen in the crucible; what stands round it changes for that, and fades in.
    val around = remember(current) { Animatable(if (current == null || calm) 1f else 0f) }
    LaunchedEffect(around) { around.animateTo(1f, tween(300)) }
    val seen = Modifier.graphicsLayer { alpha = around.value }

    val page = rememberLazyGridState()
    val entry = remember { FocusRequester() }
    LaunchedEffect(left) {
        if (!left) return@LaunchedEffect
        if (modes.inputMode == InputMode.Keyboard) {
            // The shelf's own row, after the case, how cases are earned and one's card.
            page.scrollToItem(3)
            withFrameNanos { }
            runCatching { entry.requestFocus() }
        }
        left = false
    }

    Column(Modifier.fillMaxSize()) { Top(); LazyVerticalGrid(
        GridCells.Adaptive(132.dp), Modifier.fillMaxSize(), page,
        contentPadding = PaddingValues(S4, S2, S4, S5 + WindowInsets.navigationBars.asPaddingValues().calculateBottomPadding()),
        horizontalArrangement = Arrangement.spacedBy(S2), verticalArrangement = Arrangement.spacedBy(S2),
    ) {
        if (current != null) wide("fused") {
            Fused(server, current, counts, madeId, enough && server.casesOn, { around.value }, ::startFusing, ::leave)
        } else wide("stage") {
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
        wide("how") { Box(seen) { How(server) } }
        wide("mine") { Box(seen) { Mine(server, cases.worn != null) } }
        wide("shelf") {
            Column(seen.fillMaxWidth().padding(top = S4), Arrangement.spacedBy(S2)) {
                Heading(if (room != null) t("cases.items.titleOf", "count" to items.size, "max" to room) else t("cases.items.title", "count" to items.size))
                Say(t(if (items.isEmpty()) "cases.items.none" else "cases.items.hint"), style = Small, color = look.text2)
                if (takes > 0 && current == null) Button(t("cases.fuse.start"), { startFusing() }, Modifier.fillMaxWidth().focusRequester(entry), enabled = !busy)
                val why = remember { BringIntoViewRequester() }
                // It stands under the button, which may be the last thing in view.
                LaunchedEffect(explain) { if (explain) why.bringIntoView() }
                if (explain && current == null) Say(
                    if (server.casesOn) tooFew(takes, counts) else t("cases.refused.off"),
                    Modifier.bringIntoViewRequester(why).fillMaxWidth().clip(RoundedCornerShape(RadiusS)).background(look.surfaceSide).padding(S3).semantics { liveRegion = LiveRegionMode.Polite },
                    Small,
                )
                if (items.size > 1) {
                    Tiers(held.toList(), tier) { only = it }
                    Segments(listOf(Order.NEW to t("cases.items.newest"), Order.RARE to t("cases.items.rarest")), order, { order = it }, Modifier.semantics { contentDescription = t("cases.items.order") })
                }
            }
        }
        items(shelf, key = { it.item.id }, contentType = { "item" }) { Tile(it, worn = it.item.id == cases.worn, chosen = it.item.id == chosen || current != null && it.item.id == madeId, modifier = seen) { chosen = it.item.id } }
    } }

    // What the web client shows beside the shelf comes up from below. One that is gone is not the chosen one.
    val picked = all.firstOrNull { it.item.id == chosen }
    if (picked != null) Picked(server, picked, worn = cases.worn == picked.item.id) { chosen = null }
}

/** What fusing takes, and what there is, where that is too few. */
private fun tooFew(takes: Int, counts: List<Int>): String {
    val there = counts.withIndex().filter { it.value > 0 }.joinToString { (tier, n) -> pieces(n, tier) }
    return t("cases.fuse.few", "n" to takes, "list" to there.ifEmpty { t("cases.fuse.fewNone") })
}

private fun pieces(n: Int, tier: Int) = t("cases.fuse.pieces", "count" to n, "tier" to Tiers[tier].name)

/**
 * Picking what is given up, and the server asked (client/src/components/Collection.svelte,
 * `fusingStage`): the crucible stays in view, and the shelf of the tier that is fused goes by
 * under it. Where there is no room for that, it goes by with the shelf.
 */
@Composable
private fun Fusing(
    server: Server, c: Crucible, items: List<Item>, counts: List<Int>, places: MutableMap<String, Rect>, refusal: String?, calm: Boolean, tooMany: Int,
    onTier: (Int) -> Unit, onLeave: () -> Unit, onFill: (Crucible) -> Unit, onFuse: (Crucible) -> Unit, onTake: (Int) -> Unit, onPick: (Item) -> Unit,
) {
    val worn = server.cases?.worn
    val choosing = c.heat == Heat.CHOOSE
    val shelf = remember(items, c.rank) {
        val kept = items.filter { it.tier == c.rank }
        val arts = kept.map(Item::art)
        val facts = factsOf(arts)
        List(kept.size) { Shelved(kept[it], arts[it], facts[it]) }
    }
    val said = { p: Piece ->
        val facts = factsOf(p.art)
        t("cases.item.said", "tier" to p.art.rank.name, "finish" to facts.finishName, "pattern" to facts.pattern, "heat" to p.art.heatText())
    }
    val filling = remember { FocusRequester() }
    val stage: @Composable () -> Unit = {
        Column(Modifier.fillMaxWidth().widthIn(max = 560.dp).padding(bottom = S2), Arrangement.spacedBy(S2)) {
            // The same words again would be silent: every second time a space that nobody hears is put after them.
            val told = if (!choosing) t("cases.fuse.asking")
            else t("cases.fuse.countSaid", "count" to c.pieces.size, "n" to c.takes) + if (c.full) ". " + t("cases.fuse.full") + if (tooMany % 2 == 1) "\u00a0" else "" else ""
            CrucibleScene(c, said = said, onTake = onTake, onEmpty = filling) { MadeOf(c, it) }
            Box(Modifier.semantics { liveRegion = LiveRegionMode.Polite; contentDescription = told })
            Recipe(c, counts, choosing, done = false) { if (it != c.rank) onTier(it) }
            if (choosing) FlowRow(Modifier.fillMaxWidth(), Arrangement.spacedBy(S2), Arrangement.spacedBy(S2)) {
                Button(t("cases.fuse.do"), { onFuse(c) }, Modifier.weight(1.2f), Kind.PRIMARY, enabled = c.full && server.casesOn && server.ready)
                Button(t("cases.fuse.fill"), { onFill(c) }, Modifier.weight(1f).focusRequester(filling), enabled = !c.full && counts[c.rank] > c.pieces.size)
                Button(t("common.cancel"), onLeave, Modifier.weight(1f), Kind.QUIET)
            } else Button(t(if (c.heat == Heat.ASKING) "cases.fuse.asking" else "cases.fuse.skip"), c::skip, Modifier.fillMaxWidth(), enabled = c.heat != Heat.ASKING)
            if (refusal != null) Say(t(refusal, "max" to 0), Modifier.semantics { liveRegion = LiveRegionMode.Assertive }, Small, look.danger)
            else if (choosing && !server.casesOn) Say(t("cases.refused.off"), style = Small, color = look.danger)
            else if (choosing && counts[c.rank] < c.takes) Say(tooFew(c.takes, counts), style = Small, color = look.text2)
        }
    }
    var origin by remember { mutableStateOf(Offset.Zero) }
    BoxWithConstraints(Modifier.fillMaxSize().onGloballyPositioned { origin = it.boundsInRoot().topLeft }.drawWithContent { drawContent(); flights(c, origin) }) {
        val pinned = maxHeight >= 640.dp && LocalDensity.current.fontScale < 1.5f
        val shelfAt = rememberLazyGridState()
        // Where the crucible goes by with the shelf, it is fetched when something happens in it.
        LaunchedEffect(choosing) { if (!choosing && !pinned) if (calm) shelfAt.scrollToItem(0) else shelfAt.animateScrollToItem(0) }
        val ground = look.surface
        Column(Modifier.fillMaxSize()) {
            Top()
            // As far down as it stands afterwards, among the rest of the page (`contentPadding`).
            if (pinned) Box(Modifier.fillMaxWidth().padding(horizontal = S4).padding(top = S2), Alignment.TopCenter) { stage() }
            LazyVerticalGrid(
                GridCells.Adaptive(132.dp),
                // What goes by under the crucible does not end as if it were cut off.
                Modifier.fillMaxSize().drawWithContent {
                    drawContent()
                    if (pinned && shelfAt.canScrollBackward) drawRect(Brush.verticalGradient(listOf(ground, ground.copy(alpha = 0f)), 0f, S4.toPx()), size = Size(size.width, S4.toPx()))
                },
                shelfAt,
                contentPadding = PaddingValues(S4, S2, S4, S5 + WindowInsets.navigationBars.asPaddingValues().calculateBottomPadding()),
                horizontalArrangement = Arrangement.spacedBy(S2), verticalArrangement = Arrangement.spacedBy(S2),
            ) {
                if (!pinned) wide("stage") { stage() }
                wide("hint") { Say(t(if (choosing && c.full) "cases.fuse.full" else "cases.fuse.hint"), Modifier.fillMaxWidth(), Small, look.text2) }
                items(shelf, key = { it.item.id }, contentType = { "item" }) {
                    val id = it.item.id
                    val on = c.holds(id)
                    DisposableEffect(id) { onDispose { places.remove(id) } }
                    Tile(
                        it, worn = id == worn, chosen = false, taken = on, enabled = choosing && id != worn, over = choosing && c.full && !on && id != worn,
                        Modifier.onGloballyPositioned { at -> places[id] = at.boundsInRoot().let { b -> Rect(b.left, b.top, b.right, b.top + b.width * 0.32f) } },
                    ) { onPick(it.item) }
                }
            }
        }
    }
}

/**
 * The tiers to fuse, with how many there are of each, and what comes of what. It stays as it is
 * when what came of it is there, so that nothing under the crucible moves; a tier is the way to
 * the next while it is [live]. Once it is [done] the recipe says what is no more: it goes, and its
 * place stays.
 */
@Composable
private fun Recipe(c: Crucible, counts: List<Int>, live: Boolean, done: Boolean, onTier: (Int) -> Unit) = Column(Modifier.fillMaxWidth(), Arrangement.spacedBy(S2)) {
    Row(Modifier.fillMaxWidth().horizontalScroll(rememberScrollState()).semantics { contentDescription = t("cases.fuse.tiers") }, Arrangement.spacedBy(S2)) {
        counts.forEachIndexed { tier, n ->
            val on = tier == c.rank
            val label = t("cases.fuse.tierSaid", "tier" to Tiers[tier].name, "count" to n)
            Row(
                Modifier.semantics { selected = on }
                    .press({ onTier(tier) }, live && n >= c.takes || on, ground = if (on) look.chipOn else look.fill, role = Role.RadioButton, label = label)
                    .heightIn(min = Touch).padding(horizontal = S3),
                Arrangement.spacedBy(S2), Alignment.CenterVertically,
            ) {
                Swatch(Tiers[tier])
                Say(Tiers[tier].name, style = Small, color = if (on) look.text else look.text2, lines = 1)
                Say(n.toString(), style = Small, color = look.text3, lines = 1)
            }
        }
    }
    FlowRow(if (done) Modifier.alpha(0f).clearAndSetSemantics { } else Modifier, horizontalArrangement = Arrangement.spacedBy(S2), itemVerticalAlignment = Alignment.CenterVertically) {
        for (part in listOf(c.takes to c.rank, 1 to c.rank + 1)) {
            Row(horizontalArrangement = Arrangement.spacedBy(S2), verticalAlignment = Alignment.CenterVertically) {
                Swatch(Tiers[part.second])
                Say(pieces(part.first, part.second), style = Small)
            }
            if (part.second == c.rank) Say(t("cases.fuse.become"), style = Small, color = look.text2)
        }
        Say(t("cases.fuse.final"), style = Small, color = look.text2)
    }
}

@Composable
private fun ColumnScope.MadeOf(c: Crucible, made: Art) {
    val facts = remember(made) { factsOf(made) }
    TierName(made)
    Say(t("cases.item.about", "finish" to facts.finishName, "pattern" to facts.pattern, "heat" to made.heatText()), style = Small, color = look.text2, align = TextAlign.Center)
    Say(t("cases.fuse.made", "count" to c.takes, "tier" to Tiers[c.rank].name), style = Small, color = look.text2, align = TextAlign.Center)
}

/** What came of it, and what can be done then; what stands under the picture is seen as much as [around] says. */
@Composable
private fun Fused(server: Server, c: Crucible, counts: List<Int>, id: String?, more: Boolean, around: () -> Float, onMore: (Int?) -> Unit, onDone: () -> Unit) =
    Column(Modifier.fillMaxWidth().widthIn(max = 560.dp), Arrangement.spacedBy(S2)) {
        val core = app.core
        val said = c.made?.let { t("cases.fuse.madeSaid", "tier" to it.rank.name, "finish" to factsOf(it).finishName) }.orEmpty()
        CrucibleScene(c, Modifier.semantics { liveRegion = LiveRegionMode.Polite; contentDescription = said }, said = { "" }, onTake = { }) { MadeOf(c, it) }
        val cases = server.cases ?: CaseState()
        // "Skip" is gone with what was here before: whoever goes by the keys is on the first of these.
        val first = remember { FocusRequester() }
        LaunchedEffect(Unit) { runCatching { first.requestFocus() } }
        // A tap meant for "Skip" a moment ago is not one for what took its place.
        fun acts(what: () -> Unit) = { if (around() >= 1f) what() }
        // One that nobody sees, as while it is filled: the buttons stand where they stood.
        Box(Modifier)
        Recipe(c, counts, more, done = true) { acts { if (counts[it] >= c.takes) onMore(it) }() }
        Column(Modifier.graphicsLayer { alpha = around() }.focusRequester(first).focusGroup(), Arrangement.spacedBy(S2)) {
            if (id != null && cases.worn == id) Say(t("cases.onCard"), Modifier.fillMaxWidth().semantics { liveRegion = LiveRegionMode.Polite }, Small, look.text2, TextAlign.Center)
            else if (cases.items.any { it.id == id }) Button(t("cases.wear"), acts { core.cases.wear(server.address, id) }, Modifier.fillMaxWidth(), Kind.PRIMARY, enabled = server.ready)
            // One under the other where the writing is large: side by side their words would be cut.
            val wide = Modifier.fillMaxWidth()
            if (LocalDensity.current.fontScale < 1.5f) Row(wide, Arrangement.spacedBy(S2)) {
                if (more) Button(t("cases.fuse.more"), acts { onMore(null) }, Modifier.weight(1f))
                Button(t("common.done"), acts(onDone), Modifier.weight(1f), Kind.QUIET)
            } else {
                if (more) Button(t("cases.fuse.more"), acts { onMore(null) }, wide)
                Button(t("common.done"), acts(onDone), wide, Kind.QUIET)
            }
        }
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
private fun Tile(it: Shelved, worn: Boolean, chosen: Boolean, taken: Boolean = false, enabled: Boolean = true, over: Boolean = false, modifier: Modifier = Modifier, onPick: () -> Unit) {
    val finish = it.facts.finishName
    val said = t(
        if (worn) "cases.item.saidWorn" else "cases.item.said",
        "tier" to it.art.rank.name, "finish" to finish, "pattern" to it.facts.pattern, "heat" to it.art.heatText(),
    )
    val ring = if (chosen) look.text else if (worn) look.accent else Color.Transparent
    // The one on the card is barred, and says so: its picture is dimmed and not its words.
    val barred = worn && !enabled
    Column(modifier.press(onPick, enabled, ground = look.surfaceSide, label = said, dims = !barred).border(2.dp, ring, RoundedCornerShape(RadiusS)).semantics { selected = chosen || taken }) {
        // One that lies in the crucible has left its place here, which stays free for it; one that has no place there any more is dimmed.
        val left = if (taken) 0.12f else if (barred || over) 0.4f else 1f
        SkinBand(it.art, Modifier.fillMaxWidth().aspectRatio(300f / 96).alpha(left), still = true)
        Box(Modifier.fillMaxWidth().height(S1).alpha(left).background(it.art.rank.colour))
        Column(Modifier.padding(horizontal = S2, vertical = S1).alpha(if (taken) 0.55f else 1f).clearAndSetSemantics { }) {
            Say(finish, style = Small, color = if (over) look.text2 else look.text, lines = 1)
            // Whole, also where the writing is large.
            if (worn) Say(t("cases.item.worn"), style = Small, color = look.accent, lines = if (LocalDensity.current.fontScale > 1.2f) 2 else 1)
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
