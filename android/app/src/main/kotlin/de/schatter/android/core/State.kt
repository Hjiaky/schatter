package de.schatter.android.core

import kotlinx.serialization.SerialName
import kotlinx.serialization.Serializable

/** One of the person's identities. [id] is its public key, the user id on every server. */
@Serializable
data class Own(val id: String, val secret: String, val name: String) {
    /** Never the secret, wherever this ends up being printed. */
    override fun toString() = "Own($id, $name)"
}

@Serializable
enum class Status {
    @SerialName("connecting") CONNECTING,
    @SerialName("ready") READY,
    /** Lost, and tried again by itself. */
    @SerialName("offline") OFFLINE,
    /** Given up on until the person asks. */
    @SerialName("unreachable") UNREACHABLE,
    @SerialName("needs_invite") NEEDS_INVITE,
    @SerialName("failed") FAILED,
}

/** The messages of an open channel, oldest first. */
data class Log(
    val messages: List<Message> = emptyList(),
    val moreBefore: Boolean = false,
    val moreAfter: Boolean = false,
    /** Whether a page has come: before that, empty says nothing. */
    val loaded: Boolean = false,
    /** Of an encrypted channel: what happened in it, the oldest first. */
    val lines: List<Line> = emptyList(),
) {
    /**
     * The messages after an update that says only what changed (`Changes` in android/rust/src/chat.rs):
     * without those [gone], and with each of [fresh] at its place in [at]. Null where that does not
     * come to [total]: this side has missed something, and has to be told all of it.
     */
    fun changed(gone: Set<String>, at: List<Int>, fresh: List<Message>, total: Int): List<Message>? {
        val next = ArrayList<Message>(total.coerceIn(0, messages.size + fresh.size))
        if (gone.isEmpty()) next.addAll(messages) else messages.filterTo(next) { it.id !in gone }
        for ((i, m) in at.zip(fresh)) {
            if (i > next.size || i < 0) return null
            if (i < next.size && next[i].id == m.id) next[i] = m else next.add(i, m)
        }
        return next.takeIf { it.size == total && at.size == fresh.size }
    }
}

/** A message of one's own that the server has not confirmed; [failed] says why it will not. */
@Serializable
data class Unsent(
    val id: String,
    val channel: String,
    val content: String,
    val meta: String? = null,
    val ts: Long,
    val blocks: List<Node> = emptyList(),
    val failed: String? = null,
) {
    /** As a message, to be drawn like one; its place is after all others. */
    fun message(me: String) =
        Message(seq = Long.MAX_VALUE, id = id, channel = channel, author = me, content = content, meta = meta, ts = ts, at = ts, verified = true, blocks = blocks)
}

/** A server in the list, and what is known of it. [address] is what it is called everywhere here. */
data class Server(
    val address: String,
    /** Its name when it was last seen, until it says it again. */
    val savedName: String = "",
    val status: Status = Status.CONNECTING,
    /** Why it is not [Status.READY]: a key of the words. */
    val why: String? = null,
    val detail: String? = null,
    val tries: Int = 1,
    /** It answered with another key than before. */
    val changed: Boolean = false,
    val me: Member? = null,
    val info: ServerInfo? = null,
    val channels: List<Channel> = emptyList(),
    val dms: List<Dm> = emptyList(),
    /** The conversations in which what is written goes out sealed, by channel. */
    val sealed: Set<String> = emptySet(),
    /** The encrypted channels. */
    val enc: EncState = EncState(),
    /** Devices of one's own that are new and were not put away yet: [Core.sawDevice]. */
    val freshDevices: List<Gadget> = emptyList(),
    /** How many messages wait in conversations, by channel. */
    val dmMentions: Map<String, Int> = emptyMap(),
    val groups: List<Group> = emptyList(),
    val members: Map<String, Member> = emptyMap(),
    val former: Map<String, String> = emptyMap(),
    val voice: Map<String, VoiceState> = emptyMap(),
    /** Levels of notification by scope, as the server keeps them. */
    val prefs: Map<String, String> = emptyMap(),
    val blocked: Set<String> = emptySet(),
    val dmOpen: Boolean = false,
    val soundboard: Soundboard = Soundboard(),
    val storage: Storage? = null,
    val cases: CaseState? = null,
    val casesGroup: String? = null,
    /** The time towards the next case, and the cases that came and were not looked at (Cases.kt). */
    val caseClock: CaseClock = CaseClock(),
    val caseGain: CaseGain? = null,
    /** Only of channels that are, or were lately, on the screen. */
    val logs: Map<String, Log> = emptyMap(),
    /** Conversations whose other side did not take what was last written there. */
    val undelivered: Set<String> = emptySet(),
    val unsent: List<Unsent> = emptyList(),
) {
    val name: String get() = info?.name ?: savedName.ifEmpty { address.substringAfter("://") }
    val ready: Boolean get() = status == Status.READY
    val isGuest: Boolean get() = info?.guests == true && has("guests") && me?.role == Role.MEMBER

    fun has(feature: String) = info?.has(feature) == true
    fun channel(id: String) = channels.firstOrNull { it.id == id }
    fun dm(channel: String) = dms.firstOrNull { it.channel == channel }

    fun nameOf(user: String): String = members[user]?.name ?: former[user] ?: user.take(8)

    fun isBot(user: String) = members[user]?.bot == true

    /** Whether one may do [perm] in a channel. One the server says nothing of is allowed, as in the web client. */
    fun can(perm: String, channel: String): Boolean =
        if (isEncrypted(channel)) canIn(perm, channel) else channel(channel)?.can?.let { it.isEmpty() || perm in it } ?: true

    /** In an encrypted channel, where no word counts as none, and nothing is done that cannot go there. */
    private fun canIn(perm: String, channel: String): Boolean {
        val said = channel(channel)?.can.orEmpty()
        return when (perm) {
            "send", "react" -> encrypted(channel)?.access.let { access ->
                perm in said && access?.writes == true && enc.trouble == null && has("mls") && (enc.out == null || (enc.out == "full" && access.open))
            }
            // The server cannot look: who may call everybody the others decide, by this.
            "mention_everyone" -> encrypted(channel)?.keeper == true || atLeast(Role.MOD)
            "attach" -> false
            else -> perm in said
        }
    }

    /** An encrypted channel this person is or was in, also one the server no longer lists. */
    fun encrypted(channel: String): EncChannel? = enc.channels.firstOrNull { it.channel == channel }

    /** Whether a channel is written in: a voice channel is where the server lists `voice_text`. */
    fun hasChat(c: Channel) = c.kind != ChannelKind.VOICE || has("voice_text")

    fun unread(c: Channel) = hasChat(c) && c.readSeq != null && c.lastSeq > c.readSeq
    fun unread(d: Dm) = d.lastSeq > (d.readSeq ?: 0)

    /** Whether one is at least [role]. */
    fun atLeast(role: Role): Boolean = me?.let { it.role >= role } == true
}

@Serializable
enum class CallStatus {
    @SerialName("idle") IDLE,
    @SerialName("connecting") CONNECTING,
    @SerialName("connected") CONNECTED,
    @SerialName("reconnecting") RECONNECTING,
}

@Serializable
data class CallState(
    val status: CallStatus = CallStatus.IDLE,
    val server: String = "",
    val channel: String = "",
    val muted: Boolean = false,
    val deafened: Boolean = false,
    val watching: List<String> = emptyList(),
    val why: String? = null,
    /** What the server said when it refused: to be shown in place of [why]. */
    val detail: String? = null,
) {
    val on: Boolean get() = status != CallStatus.IDLE
}

/** In which size something watched comes (`voice.size`). */
@Serializable
data class SizeState(
    /** There are several to choose from. */
    val several: Boolean = false,
    /** `auto`, `large` or `small`. */
    val choice: String = "auto",
    /** Smaller than there is room for: because of this phone's `line`, or of its `sender`. */
    val why: String? = null,
)

@Serializable
data class LinkState(
    val rtt: Float? = null,
    @SerialName("loss_up") val lossUp: Float? = null,
    @SerialName("loss_down") val lossDown: Float? = null,
)
