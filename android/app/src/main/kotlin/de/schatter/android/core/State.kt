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
)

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
    /** Only of channels that are, or were lately, on the screen. */
    val logs: Map<String, Log> = emptyMap(),
    /** Conversations whose other side did not take what was last written there. */
    val undelivered: Set<String> = emptySet(),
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
    fun can(perm: String, channel: String): Boolean = channel(channel)?.can?.let { it.isEmpty() || perm in it } ?: true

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
) {
    val on: Boolean get() = status != CallStatus.IDLE
}

@Serializable
data class LinkState(
    val rtt: Float? = null,
    @SerialName("loss_up") val lossUp: Float? = null,
    @SerialName("loss_down") val lossDown: Float? = null,
)
