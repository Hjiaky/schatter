package de.schatter.android.core

import kotlinx.serialization.json.put

// Direct messages (client/src/lib/server.svelte.ts): what is known of them, and what one can do.

/** As many as [Server.waiting] keeps of one conversation: past 99 a count says "99+". */
private const val MAX_WAITING = 100
/** Conversations [Server.waiting] takes that no state has named yet. */
private const val MAX_UNNAMED = 64

/** Put away. A newer message than those there were then brings it back, without anyone saying so. */
val Dm.putAway: Boolean get() = archived != null && lastSeq <= archived

/** The conversations in the list, or those put away: the most recently active first. */
fun Server.conversations(putAway: Boolean = false): List<Dm> =
    dms.filter { it.putAway == putAway }.sortedByDescending { it.lastSeq }

fun Server.conversationWith(user: String): Dm? = dms.firstOrNull { it.peer == user }

fun Server.unread(dm: Dm): Boolean = dm.lastSeq > (dm.readSeq ?: 0)

/** Messages to us that wait in a conversation. A server sends no count of them: those that came while the app ran. */
fun Server.mentions(dm: Dm): Int = waiting[dm.channel].orEmpty().count { it > (dm.readSeq ?: 0) }

/** Messages to us that wait in any conversation here, put away or not. */
val Server.dmMentions: Int get() = dms.sumOf { mentions(it) }

/** Whether something in the list of conversations was not read yet. */
val Server.dmUnread: Boolean get() = dms.any { !it.putAway && unread(it) }

/** Whether one may write to [user] alone, or poke them: a guest only whom they have a conversation with. */
fun Server.mayWriteTo(user: String): Boolean = !isGuest || conversationWith(user) != null

/**
 * A message came. In a conversation every one is meant for us; one that its author did not sign,
 * or that someone blocked wrote, is not counted. The conversation itself may be told only after it.
 */
internal fun Server.took(m: Message): Server {
    if (channel(m.channel) != null) return this
    val heard = if (m.channel in undelivered) copy(undelivered = undelivered - m.channel) else this
    val before = waiting[m.channel]
    if (m.author == me?.id || !m.verified || m.author in blocked) return heard
    if (before == null && dm(m.channel) == null && waiting.size >= MAX_UNNAMED) return heard
    return heard.copy(waiting = waiting + (m.channel to (before.orEmpty() - m.seq + m.seq).takeLast(MAX_WAITING)))
}

/** Lets go of what was read, and of conversations that are none. */
internal fun Server.tidied(): Server {
    if (waiting.isEmpty()) return this
    val known = dms.associateBy(Dm::channel)
    val left = waiting.mapNotNull { (channel, seqs) ->
        val dm = known[channel] ?: return@mapNotNull null
        seqs.filter { it > (dm.readSeq ?: 0) }.ifEmpty { null }?.let { channel to it }
    }.toMap()
    return if (left == waiting) this else copy(waiting = left)
}

/**
 * Puts a conversation away or takes it out again; the server answers with how it is now. It is put
 * away up to the newest message there is here: one on its way is newer and brings it straight back.
 */
fun Core.putAway(server: String, dm: Dm, on: Boolean) =
    ask(server, "dm_archive") { put("channel", dm.channel); put("on", on); if (on) put("seq", dm.lastSeq) }

fun Core.block(server: String, user: String, on: Boolean) = ask(server, "block") { put("user", user); put("on", on) }

/** Whether anyone may begin a conversation with us. Those there are go on. */
fun Core.takeDms(server: String, on: Boolean) = ask(server, "dm_policy") { put("allow", if (on) "everyone" else "nobody") }
