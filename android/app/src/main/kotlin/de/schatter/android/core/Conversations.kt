package de.schatter.android.core

import kotlinx.serialization.json.put

// Direct messages (client/src/lib/server.svelte.ts): what is known of them, and what one can do.

/** Put away. A newer message than those there were then brings it back, without anyone saying so. */
val Dm.putAway: Boolean get() = archived != null && lastSeq <= archived

/** The conversations in the list, or those put away: the most recently active first. */
fun Server.conversations(putAway: Boolean = false): List<Dm> =
    dms.filter { it.putAway == putAway }.sortedByDescending { it.lastSeq }

fun Server.conversationWith(user: String): Dm? = dms.firstOrNull { it.peer == user }

/** Messages to us that wait in a conversation. */
fun Server.mentions(dm: Dm): Int = dmMentions[dm.channel] ?: 0

/** Whether one may write to [user] alone, or poke them: a guest only whom they have a conversation with. */
fun Server.mayWriteTo(user: String): Boolean = !isGuest || conversationWith(user) != null

/**
 * Puts a conversation away or takes it out again; the server answers with how it is now. It is put
 * away up to the newest message there is here: one on its way is newer and brings it straight back.
 */
fun Core.putAway(server: String, dm: Dm, on: Boolean) =
    ask(server, "dm_archive") { put("channel", dm.channel); put("on", on); if (on) put("seq", dm.lastSeq) }

fun Core.block(server: String, user: String, on: Boolean) = ask(server, "block") { put("user", user); put("on", on) }

/** Whether anyone may begin a conversation with us. Those there are go on. */
fun Core.takeDms(server: String, on: Boolean) = ask(server, "dm_policy") { put("allow", if (on) "everyone" else "nobody") }
