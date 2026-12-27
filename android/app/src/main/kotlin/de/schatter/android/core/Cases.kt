package de.schatter.android.core

import android.os.SystemClock
import kotlinx.coroutines.flow.filter
import kotlinx.coroutines.flow.first
import kotlinx.coroutines.flow.map
import kotlinx.coroutines.flow.merge
import kotlinx.coroutines.flow.onSubscription
import kotlinx.coroutines.withTimeoutOrNull
import kotlinx.serialization.json.JsonArray
import kotlinx.serialization.json.JsonElement
import kotlinx.serialization.json.JsonNull
import kotlinx.serialization.json.JsonObject
import kotlinx.serialization.json.JsonObjectBuilder
import kotlinx.serialization.json.JsonPrimitive
import kotlinx.serialization.json.longOrNull
import kotlinx.serialization.json.put

// What one has of cases on a server (client/src/lib/cases.ts, and what server.svelte.ts makes of
// it). A server's word is not taken as it comes: the core has let through what adds up, and here
// it is taken whole or not at all once more, so that nothing held is ever a shelf that cannot be.

/** The rarest tier; a tier is its rank, from 0, the commonest. */
const val MAX_TIER = 4
/** The highest heat, in per mille. */
const val MAX_HEAT = 1000
/** Items of ours that are kept, whatever a server lists or adds one at a time; a server holds a member to 640. */
const val MAX_ITEMS = 1024
/** Unopened cases shown at most; a server holds a member to 200. */
const val MAX_CASES = 100_000
private const val MAX_SEED = 0xFFFF_FFFFL
private const val DAY_MS = 86_400_000L

private fun JsonObject.there(key: String): JsonElement? = this[key]?.takeIf { it !is JsonNull }

private fun JsonObject.whole(key: String, max: Long): Long? =
    (this[key] as? JsonPrimitive)?.takeIf { !it.isString }?.longOrNull?.takeIf { it in 0..max }

/** Whether these are an item's three numbers. */
fun soundItem(tier: Int, seed: Long, heat: Int) = tier in 0..MAX_TIER && seed in 0..MAX_SEED && heat in 0..MAX_HEAT

private val ITEM_ID = Regex("[0-9a-zA-Z]{1,64}")

/** An item out of a case, if it is one. */
fun readItem(e: JsonElement?): Item? {
    val o = e as? JsonObject ?: return null
    return Item(
        id = (o["id"] as? JsonPrimitive)?.takeIf { it.isString }?.content?.takeIf(ITEM_ID::matches) ?: return null,
        tier = o.whole("tier", MAX_TIER.toLong())?.toInt() ?: return null,
        seed = o.whole("seed", MAX_SEED) ?: return null,
        heat = o.whole("heat", MAX_HEAT.toLong())?.toInt() ?: return null,
    )
}

/** The counts and what is worn, with [items] as the shelf; null if that cannot be. */
private fun counted(o: JsonObject, items: List<Item>): CaseState? {
    val n = o.whole("n", MAX_CASES.toLong()) ?: return null
    val worn = o.there("worn")?.let { w ->
        (w as? JsonPrimitive)?.takeIf { it.isString }?.content?.takeIf { id -> items.any { it.id == id } } ?: return null
    }
    return CaseState(n.toInt(), o.whole("today", MAX_CASES.toLong())?.toInt() ?: 0, o.whole("ms", DAY_MS) ?: 0, worn, items)
}

/** What `ready` says of them, whole, or null: a shelf too long, an entry that is no item, one twice, wearing what is not there. */
fun readCases(e: JsonElement?): CaseState? {
    val o = e as? JsonObject ?: return null
    val list = o["items"] as? JsonArray ?: return null
    if (list.size > MAX_ITEMS) return null
    val items = list.map { readItem(it) ?: return null }
    if (items.distinctBy(Item::id).size != items.size) return null
    return counted(o, items)
}

/**
 * What is held after a `cases` frame, which says what changed: the counts and what is worn now,
 * at most one item that is new and one that is gone. Null if that cannot be.
 */
fun CaseState.after(frame: JsonObject): CaseState? {
    val counts = frame["cases"] as? JsonObject ?: return null
    var shelf = items
    frame.there("drop")?.let { drop ->
        val id = (drop as? JsonPrimitive)?.takeIf { it.isString }?.content
        shelf = items.filter { it.id != id }
        if (shelf.size != items.size - 1) return null
    }
    frame.there("add")?.let { add ->
        val item = readItem(add) ?: return null
        if (shelf.size >= MAX_ITEMS || items.any { it.id == item.id }) return null
        shelf = shelf + item
    }
    return counted(counts, shelf)
}

/** Cases that came: how many, and whether as a [gift] or for time in voice. */
data class CaseGain(val n: Int, val gift: Boolean)

/** What a `cases` frame says is new, of the [held] there are then; null where it says nothing sound. */
fun readGain(frame: JsonObject, held: Int): CaseGain? {
    val n = frame.whole("gained", held.toLong())?.toInt()?.takeIf { it > 0 } ?: return null
    return when (frame.text("by")) {
        "gift" -> CaseGain(n, true)
        "time" -> CaseGain(n, false)
        else -> null
    }
}

/**
 * The time towards the next case: what the server last said, which it does only at a login and
 * when a case is earned, and since when it has been counting (by the phone's clock), if it is.
 */
data class CaseClock(val ms: Long = 0, val since: Long? = null) {
    fun at(now: Long): Long = ms + (since?.let { (now - it).coerceAtLeast(0) } ?: 0)
}

/** Whether cases are on: something can be earned and opened. What one has is there without. */
val Server.casesOn: Boolean get() = has("cases")

/** Whether one may switch cases and give some away: the owner, on a server that has them. */
val Server.canSwitchCases: Boolean get() = me?.role == Role.OWNER && has("cases_switch")

/** Counted time that makes a case, as the server says; null if it does not. */
val Server.caseStepMs: Long? get() = info?.limits?.caseMinutes?.takeIf { it > 0 }?.let { it * 60_000L }

/** Every case a day gives is earned. */
val Server.casesDone: Boolean get() = info?.limits?.casesDaily.let { it != null && it > 0 && (cases?.today ?: 0) >= it }

/** Whether the server counts our time towards a case now, as it decides (server/src/cases.rs). */
val Server.casesCounting: Boolean
    get() = ready && casesOn && atLeast(Role.REGULAR) && !casesDone && voice[me?.id]?.channel != null

/** Starts or stops the clock where that changed. */
internal fun Server.clocked(now: Long = SystemClock.elapsedRealtime()): Server {
    val counting = casesCounting
    if (counting == (caseClock.since != null)) return this
    return copy(caseClock = if (counting) caseClock.copy(since = now) else CaseClock(caseClock.at(now)))
}

/** After a `cases` frame, taken whole or not at all. */
internal fun Server.withCases(frame: JsonObject): Server {
    val held = (cases ?: CaseState()).after(frame) ?: return this
    return copy(cases = held, caseClock = CaseClock(held.ms), caseGain = readGain(frame, held.n) ?: caseGain)
}

/** Items fused into one at most, whatever a server says: the places there are round the crucible. */
const val MAX_TAKES = 20

/** How many items of a tier are fused into one of the next; 0 on a server that fuses none, or names a number that cannot be laid out. */
val Server.fuseTakes: Int get() = info?.limits?.caseCraft?.takeIf { has("case_craft") && it in 2..MAX_TAKES }?.toInt() ?: 0

/** The items of [tier] that can be fused, the oldest first: all but the one worn, and none of the rarest tier. */
fun CaseState.fusable(tier: Int): List<Item> = if (tier in 0 until MAX_TIER) items.filter { it.tier == tier && it.id != worn } else emptyList()

/** What came of a case one asked to open, or of items one asked to fuse: an item, or why there is none, as a key of the words. */
class Opened(val item: Item?, val refused: String? = null)

private val NOT_FUSED = mapOf("not_found" to "cases.fuse.refused.gone", "worn" to "cases.fuse.refused.worn", "cases_off" to "cases.refused.off")
private val REFUSED = mapOf("no_case" to "cases.refused.none", "full" to "cases.refused.full", "cases_off" to "cases.refused.off")

/** Cases and the items out of them. What they change is told in [Server.cases]. */
class Cases internal constructor(private val core: Core) {
    /**
     * Opens one of our cases: the server rolls, and nothing is known before it answers. One that
     * does not within ten seconds is given up on; its answer is nobody's then, and the item is on
     * the shelf all the same.
     */
    suspend fun open(server: String): Opened = asked(server, "case_open", "case_opened", REFUSED, "cases.refused") { }

    /** Fuses [ids] into one item of the next tier, for good: the server rolls it. Waited for as a case is. */
    suspend fun fuse(server: String, ids: List<String>): Opened =
        asked(server, "case_craft", "case_crafted", NOT_FUSED, "cases.fuse.refused") { put("ids", JsonArray(ids.map(::JsonPrimitive))) }

    private suspend fun asked(server: String, t: String, answered: String, refusals: Map<String, String>, words: String, more: JsonObjectBuilder.() -> Unit): Opened {
        if (core.server(server)?.ready != true) return Opened(null, "$words.silent")
        val answers = core.frames.onSubscription { core.ask(server, t, more) }.filter {
            it.server == server &&
                ((it.t == answered && readItem(it.frame["item"]) != null) || (it.t == "error" && it.frame.text("ref") == t))
        }
        // A new connection answers nothing asked on the old one: nobody waits for it any longer.
        val gone = core.onlines.filter { it == server }
        val answer = withTimeoutOrNull(10_000) { merge(answers.map { it.frame }, gone.map { null }).first() }
            ?: return Opened(null, "$words.silent")
        val item = readItem(answer["item"])
        return if (item != null) Opened(item) else Opened(null, refusals[answer.text("code")] ?: "$words.other")
    }

    /** Wears an item of ours on our card, or none. */
    fun wear(server: String, id: String?) = core.ask(server, "case_wear") { if (id != null) put("id", id) }

    /** Throws an item of ours away for good. */
    fun drop(server: String, id: String) = core.ask(server, "case_drop") { put("id", id) }

    /** The owner gives [user] [n] cases. Null when the server did, or what it said instead. */
    suspend fun gift(server: String, user: String, n: Int): String? = core.act(server, "case_gift") { put("user", user); put("n", n) }
}
