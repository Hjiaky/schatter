package de.schatter.android.core

import kotlinx.serialization.SerialName
import kotlinx.serialization.Serializable
import kotlinx.serialization.json.Json

// The protocol's own shapes as the core passes them on (core/src/wire.rs), field for field. The
// core has checked them; a field this app does not know yet is skipped, and one with a default
// here may be missing.

val WireJson = Json {
    ignoreUnknownKeys = true
    coerceInputValues = true
    explicitNulls = false
}

/** Lowest first, so that `>=` reads as "at least". With guest mode a [MEMBER] is a guest. */
@Serializable
enum class Role {
    /** One this app does not know: below everyone, so nothing is offered on the strength of it. */
    @SerialName("unknown") UNKNOWN,
    @SerialName("member") MEMBER,
    @SerialName("regular") REGULAR,
    @SerialName("mod") MOD,
    @SerialName("admin") ADMIN,
    @SerialName("owner") OWNER,
}

@Serializable
enum class ChannelKind {
    @SerialName("text") TEXT,
    @SerialName("voice") VOICE,
    @SerialName("dm") DM,
}

@Serializable
data class Skin(val tier: Int, val seed: Long, val heat: Int)

@Serializable
data class Member(
    val id: String,
    val name: String,
    val role: Role = Role.UNKNOWN,
    val online: Boolean = false,
    val gone: Boolean = false,
    val bot: Boolean = false,
    @SerialName("muted_until") val mutedUntil: Long? = null,
    val groups: List<String> = emptyList(),
    val avatar: String? = null,
    val card: String? = null,
    val skin: Skin? = null,
)

@Serializable
data class Limits(
    val content: Int = 4000,
    val meta: Int = 0,
    val name: Int = 32,
    @SerialName("channel_name") val channelName: Int = 0,
    @SerialName("server_name") val serverName: Int = 0,
    val reason: Int = 0,
    val avatar: Int = 0,
    @SerialName("avatar_side") val avatarSide: Int = 0,
    val upload: Long = 0,
    @SerialName("upload_chunk") val uploadChunk: Int = 0,
    @SerialName("files_per_msg") val filesPerMsg: Int = 0,
    @SerialName("screen_mbit") val screenMbit: Int = 0,
    @SerialName("eph_files") val ephFiles: Long = 0,
    @SerialName("eph_piece") val ephPiece: Int = 0,
    val card: Int = 0,
    @SerialName("card_width") val cardWidth: Int = 0,
    @SerialName("card_height") val cardHeight: Int = 0,
    val cases: Int = 0,
    val items: Int = 0,
    @SerialName("case_minutes") val caseMinutes: Int = 0,
    @SerialName("cases_daily") val casesDaily: Int = 0,
    @SerialName("case_gift") val caseGift: Int = 0,
    /** Items of one tier that are fused into one of the next. */
    @SerialName("case_craft") val caseCraft: Long = 0,
    val commands: Int = 0,
    val command: Int = 0,
)

@Serializable
data class ServerInfo(
    val id: String,
    val name: String,
    val open: Boolean = false,
    val version: String = "",
    val features: List<String> = emptyList(),
    val limits: Limits = Limits(),
    @SerialName("member_invites") val memberInvites: Boolean = false,
    val guests: Boolean = false,
    val icon: String? = null,
) {
    fun has(feature: String) = feature in features
}

@Serializable
data class Channel(
    val id: String,
    val name: String,
    val kind: ChannelKind,
    val position: Long = 0,
    @SerialName("last_seq") val lastSeq: Long = 0,
    @SerialName("read_seq") val readSeq: Long? = null,
    val mentions: Int = 0,
    val topic: String = "",
    /** What one may do in it (`send`, `speak`, `react`, …); see [Server.can]. */
    val can: List<String> = emptyList(),
    val restricted: Boolean = false,
    val guests: Boolean = false,
)

@Serializable
data class Dm(
    val channel: String,
    val peer: String,
    @SerialName("last_seq") val lastSeq: Long = 0,
    @SerialName("read_seq") val readSeq: Long? = null,
    val archived: Long? = null,
)

@Serializable
data class Group(val id: String, val name: String, val color: String? = null)

@Serializable
data class VoiceState(
    val user: String,
    val channel: String? = null,
    val muted: Boolean = false,
    val deafened: Boolean = false,
    val screen: Boolean = false,
    val gagged: Boolean = false,
    @SerialName("listen_only") val listenOnly: Boolean = false,
    val viewers: List<String> = emptyList(),
    /** What their shared screen shows, as they put it. */
    val title: String? = null,
    val camera: Boolean = false,
) {
    /** What this person's camera is known by among what is watched (`voice::camera`); their screen goes by [user]. */
    val cameraKey: String get() = CAMERA + user
}

const val CAMERA = "camera:"

@Serializable
data class Sound(val id: String, val name: String, val color: String? = null, val role: Role = Role.UNKNOWN, val file: String)

@Serializable
data class SoundSlots(val member: Int = 0, val mod: Int = 0, val admin: Int = 0)

@Serializable
data class Soundboard(val slots: SoundSlots = SoundSlots(), val sounds: List<Sound> = emptyList())

@Serializable
data class Storage(val used: Long, val quota: Long)

@Serializable
data class Item(val id: String, val tier: Int, val seed: Long, val heat: Int)

@Serializable
data class CaseState(
    val n: Int = 0,
    val today: Int = 0,
    val ms: Long = 0,
    val worn: String? = null,
    val items: List<Item> = emptyList(),
)

@Serializable
data class FileRef(val id: String, val h: String, val n: String)

@Serializable
data class Edit(val ts: Long)

@Serializable
data class ReactionCount(val e: String, val n: Int, val me: Boolean = false)

/** A part of a marked up text: see `markup` in android/rust/src/pure.rs. */
@Serializable
data class Node(
    val t: String,
    val text: String = "",
    val id: String = "",
    val c: List<Node> = emptyList(),
    /** What a link opens. */
    val href: String = "",
)

@Serializable
data class Message(
    val seq: Long,
    val id: String,
    val channel: String,
    val author: String,
    val content: String,
    /** What came with the text (files, a reply, mentions), as its author signed it: JSON. */
    val meta: String? = null,
    val ts: Long,
    val at: Long,
    val edit: Edit? = null,
    val reactions: List<ReactionCount> = emptyList(),
    val ping: Boolean = false,
    val files: List<FileRef> = emptyList(),
    /** Whether its author signed it; the core checked. */
    val verified: Boolean = false,
    val blocks: List<Node> = emptyList(),
    /** Buttons a bot put under it. */
    val commands: List<String> = emptyList(),
    val seal: Seal = Seal.PLAIN,
    /** Of one in an encrypted channel that is [Seal.SHUT]: why. */
    val shut: Shut? = null,
)

/** How a message came (core/src/dm.rs): in the clear, sealed and opened, or sealed and not to be opened here. */
@Serializable
enum class Seal {
    @SerialName("plain") PLAIN,
    @SerialName("open") OPEN,
    @SerialName("shut") SHUT,
}
