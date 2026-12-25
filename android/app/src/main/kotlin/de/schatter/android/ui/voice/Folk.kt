package de.schatter.android.ui.voice

import androidx.compose.runtime.Composable
import androidx.compose.runtime.remember
import de.schatter.android.AppState
import de.schatter.android.core.CallState
import de.schatter.android.core.CallStatus
import de.schatter.android.core.Server
import de.schatter.android.core.VoiceState
import de.schatter.android.ui.Words
import de.schatter.android.ui.t
import java.text.Collator

// What is said of the people in a voice channel, once for every place that shows them.

/** Why nobody hears someone, where that is not their own doing. */
enum class Silenced {
    /** The channel lets them listen only. */
    CHANNEL,
    MODERATOR,
}

fun Server.silenced(v: VoiceState): Silenced? {
    // A server from before `listen_only` says `gagged` for both. For ourselves, what the channel
    // lets us do tells them apart.
    val ours = v.user == me?.id && v.channel != null && !can("speak", v.channel)
    return if (v.listenOnly || ours) Silenced.CHANNEL else if (v.gagged) Silenced.MODERATOR else null
}

/** Who is in a voice channel, by name. */
@Composable
fun occupants(server: Server, channel: String): List<VoiceState> = remember(server.voice, server.members, server.former, channel, Words.language) {
    val order = Collator.getInstance(Words.locale)
    server.voice.values.filter { it.channel == channel }.sortedWith { a, b -> order.compare(server.nameOf(a.user), server.nameOf(b.user)).takeIf { it != 0 } ?: a.user.compareTo(b.user) }
}

/** What stands beside a name: an icon, and what it means. */
class Mark(val icon: String, val words: String)

/** The one thing that matters most of what there is to say of someone, as in the channel list of the web client. */
fun markOf(server: Server, v: VoiceState): Mark? = when {
    server.silenced(v) == Silenced.CHANNEL -> Mark("mic-off", t("sidebar.occupant.listenOnly"))
    server.silenced(v) == Silenced.MODERATOR -> Mark("mic-off", t("sidebar.occupant.mutedByModerator"))
    v.deafened -> Mark("headphones-off", t("sidebar.occupant.deafened"))
    v.muted -> Mark("mic-off", t("sidebar.occupant.muted"))
    v.screen -> Mark("screen", t("sidebar.occupant.sharing"))
    else -> null
}

/** What somebody else wrote, held apart so that it cannot turn the words around it. */
fun isolated(text: String) = "\u2068$text\u2069"

fun CallState.isIn(server: String, channel: String) = on && this.server == server && this.channel == channel

/** Why nobody hears the person who holds the phone. */
fun CallState.silenced(server: Server?): Silenced? =
    server?.me?.let { server.voice[it.id] }?.takeIf { on && it.channel == channel }?.let(server::silenced)

/** How the call is, in words. */
fun CallState.line(server: Server?): String = t(
    when (status) {
        CallStatus.CONNECTED -> when (silenced(server)) {
            Silenced.CHANNEL -> "sidebar.voice.listenOnly"
            Silenced.MODERATOR -> "sidebar.occupant.mutedByModerator"
            null -> "sidebar.voice.connected"
        }
        CallStatus.RECONNECTING -> "sidebar.voice.reconnecting"
        else -> "sidebar.voice.connecting"
    },
)

/** What the microphone does, while that is the person's own choice and the call is there to hear it. */
fun CallState.microphone(server: Server?): String? = when {
    status != CallStatus.CONNECTED || silenced(server) != null -> null
    deafened -> t("sidebar.voice.stateDeafened")
    muted -> t("sidebar.voice.stateMuted")
    else -> t("sidebar.voice.stateOn")
}

/**
 * Joins a voice channel, out of the one the person is in.
 *
 * TODO(voice on the phone): `AppState.joinVoice` takes this over, which asks for the microphone first.
 */
fun AppState.joinCall(server: String, channel: String) =
    core.voice.join(server, channel, muted = if (core.call.value.on) core.call.value.muted else store.settings.value.joinMuted)
