package de.schatter.android.ui

import de.schatter.android.core.Line
import de.schatter.android.core.Role
import de.schatter.android.core.Server
import de.schatter.android.core.Shut
import de.schatter.android.ui.people.shortId
import kotlinx.serialization.json.JsonPrimitive
import kotlinx.serialization.json.contentOrNull

// What is said of an encrypted channel, in one place for every screen that says it, in the words of
// the web client (client/src/lib/mls/words.ts).

/** Devices one person can have on a server, and what one channel has room for (mls/src/rules.rs). */
const val MAX_OWN = 10
const val MAX_PEOPLE = 100
const val MAX_DEVICES = 200

private val KINDS = setOf("web", "desktop", "native", "android", "bot")

/** What a device says it is. */
fun kindName(kind: String): String = "encrypted.kind.${if (kind in KINDS) kind else "native"}".let { t(it) }

/** What a channel is called, or was: the server's row, or what this phone remembers of an encrypted one. */
fun Server.nameOfChannel(channel: String): String? =
    channel(channel)?.name ?: encrypted(channel)?.name?.ifEmpty { null }

/** What stands instead of a message that is not shown: in an encrypted channel why, in a conversation that it is so. */
fun shutText(why: Shut?): String = t(
    when (why) {
        null -> "chat.sealed.shut"
        Shut.WAIT -> "encrypted.waiting"
        Shut.NO_KEY -> "encrypted.shut.noKey"
        Shut.SPLIT -> "encrypted.shut.split"
        Shut.AUTHOR -> "encrypted.shut.author"
        Shut.OLD -> "encrypted.shut.old"
        Shut.FORM -> "encrypted.shut.form"
        Shut.DAMAGED -> "encrypted.shut.damaged"
    },
)

/** What happened in an encrypted channel, in a sentence; null for something this app does not know. */
fun lineText(server: Server, line: Line): String? {
    val who = line.people.joinToString(", ") { server.nameOf(it) }
    val by = line.by?.let(server::nameOf)
    val kind = kindName(line.kind)
    return when (line.what) {
        "let_in" -> t("encrypted.line.letIn", "name" to by, "who" to who)
        "taken_out" -> t("encrypted.line.takenOut", "who" to who)
        "device" -> t("encrypted.line.device", "name" to who, "kind" to kind)
        "device_gone" -> t("encrypted.line.deviceGone", "name" to who, "kind" to kind)
        "keeper" -> t("encrypted.line.keeper", "name" to by, "who" to who)
        "keeper_gone" -> t("encrypted.line.keeperGone", "who" to who)
        "restarted" -> t("encrypted.line.restarted", "name" to by)
        "missed" -> t("encrypted.missed")
        "bad" -> if (by == null) t("encrypted.badNobody", "name" to who) else t("encrypted.bad", "name" to who, "who" to by)
        else -> null
    }
}

/** Why there are no encrypted channels on this phone. */
fun troubleText(trouble: String): String = t(if (trouble == "storage") "android.encrypted.storage" else "android.encrypted.again")

/** How an encrypted channel stands for whoever looks at it. */
enum class Stands { OPEN, WAITING, KEEPER, UNPROVEN, BROKEN, CLOSED, OFF }

/** [text]: what is said of it; null where all is well. */
class Standing(val how: Stands, val text: String? = null) {
    /** What is written can go, now or soon. */
    val writes: Boolean get() = how == Stands.OPEN || how == Stands.WAITING
}

/** How an encrypted channel the server lists stands (`standing` in words.ts). */
fun Server.standing(channel: String): Standing {
    if (!can("view", channel)) return Standing(Stands.CLOSED, t(if (atLeast(Role.ADMIN)) "encrypted.closedAdmin" else "encrypted.closed"))
    enc.trouble?.let { return Standing(Stands.OFF, troubleText(it)) }
    if (!has("mls")) return Standing(Stands.OFF, t("encrypted.off"))
    val access = encrypted(channel)?.access
    if (enc.out == "removed") return Standing(Stands.OFF, t("encrypted.ownGone"))
    if (enc.out == "full" && access?.open != true) return Standing(Stands.OFF, t("encrypted.ownFull", "count" to MAX_OWN))
    return when (access?.how) {
        "open" -> Standing(Stands.OPEN)
        "unproven" -> Standing(Stands.UNPROVEN, t("encrypted.strangers", "names" to access.strangers.joinToString(", ") { "${nameOf(it)} (${shortId(it)})" }))
        "broken" -> Standing(
            Stands.BROKEN,
            when ((access.why as? JsonPrimitive)?.contentOrNull) {
                "set_back" -> t("encrypted.broken.setBack")
                "rules" -> t("encrypted.broken.rules")
                "full" -> t("encrypted.broken.full")
                "storage" -> troubleText("storage")
                else -> t("encrypted.broken.split")
            },
        )
        "closed" -> Standing(Stands.CLOSED, t("encrypted.closed"))
        "waiting" -> if (access.keeper) Standing(Stands.KEEPER, t("encrypted.waitingKeeper")) else Standing(Stands.WAITING, t("encrypted.waiting"))
        // Nothing is known of it yet, or something this app does not know.
        else -> Standing(Stands.OFF, t("encrypted.waiting"))
    }
}

/** Whether the server may still be about to list an encrypted channel that is not in its list: it has not said yet which there are. */
fun Server.mayCome(channel: String): Boolean {
    val known = encrypted(channel)
    return enc.trouble == null && enc.out != "removed" && if (known == null) !ready || (has("mls") && enc.devices.isEmpty()) else !known.missing && known.access.how != "closed"
}
