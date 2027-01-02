package de.schatter.android.core

import kotlinx.coroutines.flow.first
import kotlinx.coroutines.flow.map
import kotlinx.coroutines.flow.merge
import kotlinx.coroutines.flow.onSubscription
import kotlinx.coroutines.withTimeoutOrNull
import kotlinx.serialization.SerialName
import kotlinx.serialization.Serializable
import kotlinx.serialization.json.JsonArray
import kotlinx.serialization.json.JsonElement
import kotlinx.serialization.json.JsonObjectBuilder
import kotlinx.serialization.json.JsonPrimitive
import kotlinx.serialization.json.contentOrNull
import kotlinx.serialization.json.put
import kotlinx.serialization.json.putJsonArray

// Encrypted channels as the core tells of them (core/src/wire.rs, "encrypted channels";
// android/rust/src/encrypted.rs). Nothing here knows how they are encrypted.

private val ENCRYPTED = Regex("[0-9a-f]{32}")

/** Whether a channel is an encrypted one: its id says so, whatever a server says of it (`is_enc_channel` in proto/). */
fun isEncrypted(channel: String): Boolean = ENCRYPTED.matches(channel)

/** Why a message in an encrypted channel does not open. */
@Serializable
enum class Shut {
    /** Its key is on the way. */
    @SerialName("wait") WAIT,
    @SerialName("no_key") NO_KEY,
    @SerialName("split") SPLIT,
    @SerialName("author") AUTHOR,
    @SerialName("old") OLD,
    @SerialName("form") FORM,
    @SerialName("damaged") DAMAGED,
}

/** How a channel stands: [how] is `open`, `waiting`, `unproven`, `closed` or `broken`. */
@Serializable
data class Access(
    @SerialName("is") val how: String,
    /** Of one that waits: for a keeper, to let this person in again. */
    val keeper: Boolean = false,
    /** Who is new since what this phone could follow. */
    val strangers: List<String> = emptyList(),
    /** Of a broken one a word; of a closed one how it ended, which is not used. */
    val why: JsonElement? = null,
) {
    val open: Boolean get() = how == "open"
    /** What is written is kept and goes out once the channel has its key. */
    val writes: Boolean get() = open || (how == "waiting" && !keeper)
}

@Serializable
data class Gadget(val key: String, val kind: String, val ts: Long = 0, val here: Boolean = false, val seen: Long? = null)

@Serializable
data class Reader(val user: String, val keeper: Boolean = false, val devices: List<Gadget> = emptyList())

@Serializable
data class EncChannel(
    val channel: String,
    /** What it was called last. */
    val name: String = "",
    val access: Access,
    /** No longer listed, and nobody is seen to have ended it. */
    val missing: Boolean = false,
    /** Who can read it, out of the channel itself. Empty where this phone is not in. */
    val readers: List<Reader> = emptyList(),
    val code: String = "",
    val keeper: Boolean = false,
    /** On the server's list and not in the channel; known once the list was asked for. */
    val waiting: List<String> = emptyList(),
    /** Whom a repair lets in again. */
    val repair: List<String> = emptyList(),
    /** More is unread than was looked through for mentions. */
    val more: Boolean = false,
)

/** All that is known of the encrypted channels of a server. */
@Serializable
data class EncState(
    val channels: List<EncChannel> = emptyList(),
    /** One's own; empty until the server has said which channels there are. */
    val devices: List<Gadget> = emptyList(),
    /** Devices that came just now: see [Server.freshDevices]. */
    val new: List<String> = emptyList(),
    /** Why there are none on this phone: `locked`, `in_use` or `storage`. */
    val trouble: String? = null,
    /** This phone is not taken as a device: `full`, `removed` from another one, or `copied`, in use a second time. */
    val out: String? = null,
) {
    /** Why this phone is none of its person's devices any more, until it is used again: a key of the words. */
    val gone: String?
        get() = when (out) {
            "removed" -> "encrypted.ownGone"
            "copied" -> "encrypted.copied"
            else -> null
        }
}

/** Something that happened in a channel, made by this phone out of the channel itself. It stands after the message [after]. */
@Serializable
data class Line(
    val at: Long = 0,
    val after: Long = 0,
    @SerialName("is") val what: String,
    val by: String? = null,
    private val who: JsonElement? = null,
    private val user: String? = null,
    val kind: String = "",
) {
    /** Whom it is about. */
    val people: List<String>
        get() = when (who) {
            is JsonArray -> who.mapNotNull { (it as? JsonPrimitive)?.contentOrNull }
            is JsonPrimitive -> listOfNotNull(who.contentOrNull)
            else -> listOfNotNull(user)
        }
}

/** What one does in encrypted channels. Each gives null when it is done, or what was said instead, as [Core.act]. */
class Encrypteds internal constructor(private val core: Core) {
    /** How long the core itself waits for a press to be taken, and a little more. */
    private val patience = 125_000L

    /** Makes one; [made] hears which it is, before it is there. */
    suspend fun create(server: String, name: String, made: (String) -> Unit): String? =
        press(server, "create", { put("name", name) }, made)

    suspend fun letIn(server: String, channel: String, user: String) = people(server, "let_in", channel, listOf(user))
    suspend fun takeOut(server: String, channel: String, user: String) = people(server, "take_out", channel, listOf(user))
    suspend fun keepers(server: String, channel: String, all: List<String>) = people(server, "keepers", channel, all)
    suspend fun leave(server: String, channel: String) = press(server, "leave", { put("channel", channel) })
    suspend fun repair(server: String, channel: String, without: Collection<String>) =
        press(server, "repair", { put("channel", channel); putJsonArray("without") { without.forEach { add(JsonPrimitive(it)) } } })

    /** The person looked at who is new in a channel, [strangers] as they were shown, and it is right. Refused where somebody else is new by then. */
    suspend fun accept(server: String, channel: String, strangers: List<String>) = people(server, "accept", channel, strangers)

    /** Lets go of a channel, with all that could be read there. */
    fun forget(server: String, channel: String) = core.send("encrypted", "forget") { put("server", server); put("channel", channel) }

    fun removeDevice(server: String, key: String) = core.send("encrypted", "remove_device") { put("server", server); put("key", key) }

    /** This phone was taken back from another device: it becomes a new one, and keeps what it can read. */
    fun renew(server: String) = core.send("encrypted", "renew") { put("server", server) }

    /** An identity was removed from this phone: what it could read on any server goes too. After the core was told of those that are left. */
    fun forgetIdentity(user: String) = core.send("encrypted", "forget_identity") { put("user", user) }

    private suspend fun people(server: String, what: String, channel: String, users: List<String>) =
        press(server, what, { put("channel", channel); putJsonArray("users") { users.forEach { add(JsonPrimitive(it)) } } })

    private suspend fun press(server: String, what: String, fields: JsonObjectBuilder.() -> Unit, made: (String) -> Unit = {}): String? {
        val id = core.newId()
        val answer = withTimeoutOrNull(patience) {
            merge(
                core.frames.onSubscription { core.send("encrypted", what) { put("server", server); put("id", id); fields() } }
                    .map { f ->
                        when {
                            f.server != server -> null
                            f.t == "acted" && f.frame.text("id") == id -> ""
                            f.t == "error" && f.frame.text("ref") == id -> f.frame.text("message")?.ifEmpty { null } ?: f.frame.text("code") ?: "core.conn.noResponse"
                            f.t == MADE && f.frame.text("id") == id -> null.also { f.frame.text("channel")?.let(made) }
                            else -> null
                        }
                    },
                // With the connection goes the answer.
                core.servers.map { all -> if (all.any { it.address == server && it.ready }) null else "core.conn.notConnected" },
            ).first { it != null }
        }
        return if (answer == null) "core.conn.noResponse" else answer.ifEmpty { null }
    }

    internal companion object {
        /** Among the frames, so that it comes in its order: which channel a press makes. */
        const val MADE = "encrypted_made"
    }
}
