package de.schatter.android.ui.server

import de.schatter.android.core.ChannelKind
import de.schatter.android.core.Role
import de.schatter.android.core.Server
import de.schatter.android.core.WireJson
import de.schatter.android.core.flag
import de.schatter.android.core.long
import de.schatter.android.core.text
import de.schatter.android.ui.t
import kotlinx.serialization.json.JsonArray
import kotlinx.serialization.json.JsonNull
import kotlinx.serialization.json.JsonObject
import kotlinx.serialization.json.JsonPrimitive

// What an entry of the audit log says, in words (`describe` in client/src/components/Moderation.svelte).
// Entries come from every client there is, through a server that may be newer than this app, or lie:
// nothing in one is taken for granted, and what is not understood is said to be that.

/** The longest action that is read: what a server logs is a few fields, held to 4 kB. */
private const val MAX_ACT = 4096

/** What an entry states, or null if it is nothing this app can read. */
internal fun readAct(act: String): JsonObject? =
    if (act.length > MAX_ACT) null else try { WireJson.parseToJsonElement(act) as? JsonObject } catch (_: Exception) { null }

private class Perm(val label: String, val everyone: Boolean)

/** The lists of who may do what (`PERMS` in ChannelSettings.svelte), and whether everyone may where none is set. */
private val PERMS = mapOf(
    "view" to Perm("dialogs.perm.view", true),
    "send" to Perm("dialogs.perm.send", true),
    "react" to Perm("dialogs.perm.react", true),
    "mention_everyone" to Perm("dialogs.perm.mentionEveryone", false),
    "manage_messages" to Perm("dialogs.perm.manageMessages", false),
    "attach" to Perm("dialogs.perm.attach", true),
    "speak" to Perm("dialogs.perm.speak", true),
    "share" to Perm("dialogs.perm.share", true),
)

private fun JsonObject.given(key: String): Boolean = this[key].let { it != null && it != JsonNull }

/** A text, and not a number that reads like one. */
private fun JsonObject.words(key: String, max: Int = 100): String? =
    (this[key] as? JsonPrimitive)?.takeIf { it.isString }?.let { plain(it.content, max) }

/** Who a list names: a person, a group or a role and up. */
private fun subjectName(server: Server, subject: String): String {
    val id = subject.drop(2)
    return when (subject.take(2)) {
        "u:" -> called(server, id)
        "g:" -> server.groups.firstOrNull { it.id == id }?.let { plain(it.name, 100) } ?: t("core.acl.deletedGroup")
        else -> when (id) {
            "member" -> t(if (server.has("guests")) "core.acl.guestsUp" else "core.acl.everyone")
            "regular" -> t("core.acl.membersUp")
            "mod" -> t("core.acl.modsUp")
            "admin" -> t("core.acl.admins")
            "owner" -> t("core.acl.owner")
            else -> plain(subject, 40)
        }
    }
}

/** What was done, to go after the name of who did it. */
internal fun describe(server: Server, a: JsonObject?): String {
    val unknown = t("dialogs.audit.unknown")
    if (a == null) return unknown
    val who = a.words("user", 256)?.let { called(server, it) }
    val reason = a.words("reason", 300)?.ifEmpty { null }
    val name = a.words("name")
    val on = a.flag("on")
    // The names of a channel and a group that are still there; the log outlives both.
    fun channelOf(key: String) = a.text(key)?.let(server::channel)?.takeIf { it.kind != ChannelKind.DM }?.let { plain(it.name, 100) }
    fun groupOf(key: String) = a.text(key)?.let { id -> server.groups.firstOrNull { it.id == id } }?.let { plain(it.name, 100) }

    /** About someone: an entry that names nobody is none this app knows. */
    fun about(key: String, vararg more: Pair<String, Any?>) = if (who == null) unknown else t(key, "name" to who, *more)
    /** With something's name in it. */
    fun named(key: String, vararg more: Pair<String, Any?>) = if (name == null) unknown else t(key, "name" to name, *more)

    return when (a.text("k")) {
        "leave" -> t("dialogs.audit.leave")
        "role" -> about(
            when (a.text("role")) {
                "owner" -> "dialogs.audit.roleOwner"
                "admin" -> "dialogs.audit.roleAdmin"
                "mod" -> "dialogs.audit.roleMod"
                "regular" -> "dialogs.audit.roleRegular"
                "member" -> "dialogs.audit.roleMember"
                else -> "dialogs.audit.roleOther"
            },
        )
        "bot" -> about(if (on) "dialogs.audit.botOn" else "dialogs.audit.botOff")
        "timeout" -> {
            val until = a.long("until")
            when {
                !a.given("until") || until == 0L -> about("dialogs.audit.timeoutEnded")
                until == null -> unknown
                reason == null -> about("dialogs.audit.timeout", "date" to fullTime(until))
                else -> about("dialogs.audit.timeoutReason", "date" to fullTime(until), "reason" to reason)
            }
        }
        "kick" -> if (reason == null) about("dialogs.audit.kick") else about("dialogs.audit.kickReason", "reason" to reason)
        "ban" -> {
            val purged = (a.long("purge") ?: 0) > 0
            if (reason == null) about(if (purged) "dialogs.audit.banPurge" else "dialogs.audit.ban")
            else about(if (purged) "dialogs.audit.banPurgeReason" else "dialogs.audit.banReason", "reason" to reason)
        }
        "unban" -> about("dialogs.audit.unban")
        "voice_mute" -> about(if (on) "dialogs.audit.voiceMuted" else "dialogs.audit.voiceUnmuted")
        "voice_kick" -> about("dialogs.audit.voiceKick")
        "invite_create" -> t("dialogs.audit.inviteCreate")
        "invite_revoke" -> t("dialogs.audit.inviteRevoke")
        "channel_create" -> named(
            when (a.text("kind")) {
                "text" -> "dialogs.audit.channelText"
                "voice" -> "dialogs.audit.channelVoice"
                else -> "dialogs.audit.channelOther"
            },
        )
        "channel_delete" -> t("dialogs.audit.channelDelete")
        "channel_update" -> {
            // One entry can change several things; a mix the clients never send is said in general.
            val channel = channelOf("id")
            when (listOf("name", "topic", "position").filter { a.given(it) }) {
                listOf("name") -> named("dialogs.audit.channelRename")
                listOf("name", "topic") -> named("dialogs.audit.channelRenameTopic")
                listOf("topic") -> if (channel == null) t("dialogs.audit.channelTopicGone") else t("dialogs.audit.channelTopic", "channel" to channel)
                listOf("position") -> if (channel == null) t("dialogs.audit.channelMoveGone") else t("dialogs.audit.channelMove", "channel" to channel)
                else -> t("dialogs.audit.channelChange")
            }
        }
        "acl_set" -> {
            val list = PERMS[a.text("perm")] ?: return t("dialogs.audit.aclOther")
            val subjects = (a["subjects"] as? JsonArray).orEmpty().mapNotNull { (it as? JsonPrimitive)?.takeIf(JsonPrimitive::isString)?.content }
            val named = plain(subjects.take(50).joinToString(", ") { subjectName(server, it) }, 300)
            val perm = t(list.label)
            if (a.text("channel") == "") {
                // The list for all channels taken away: who may is what a server starts with.
                val start = t(if (list.everyone) "dialogs.acl.everyone" else "dialogs.acl.modsAndUp")
                return t("dialogs.audit.aclDefaults", "perm" to perm, "who" to named.ifEmpty { start })
            }
            val may = named.ifEmpty { t("dialogs.audit.aclBackToDefault") }
            val channel = channelOf("channel")
            if (channel == null) t("dialogs.audit.aclChannelGone", "perm" to perm, "who" to may)
            else t("dialogs.audit.aclChannel", "channel" to channel, "perm" to perm, "who" to may)
        }
        "group_create" -> named("dialogs.audit.groupCreate")
        "group_update" -> {
            val group = groupOf("id")
            when {
                a.given("name") -> named(if (a.given("color")) "dialogs.audit.groupRenameColour" else "dialogs.audit.groupRename")
                !a.given("color") -> t("dialogs.audit.groupChange")
                group == null -> t("dialogs.audit.groupColourGone")
                else -> t("dialogs.audit.groupColour", "group" to group)
            }
        }
        "group_delete" -> t("dialogs.audit.groupDelete")
        "group_member" -> {
            val group = groupOf("group")
            if (group == null) about(if (on) "dialogs.audit.groupAddGone" else "dialogs.audit.groupRemoveGone")
            else about(if (on) "dialogs.audit.groupAdd" else "dialogs.audit.groupRemove", "group" to group)
        }
        "server_update" -> when {
            name != null && !a.given("invites_by") -> t("dialogs.audit.renameServer", "server" to name)
            !a.given("name") && a.text("invites_by") == "member" -> t("dialogs.audit.invitesByMember")
            !a.given("name") && a.text("invites_by") == "mod" -> t("dialogs.audit.invitesByMod")
            else -> t("dialogs.audit.serverChange")
        }
        "tables" -> t(if (on) "dialogs.audit.tablesOn" else "dialogs.audit.tablesOff")
        "guests" -> t(if (!on) "dialogs.audit.guestsOff" else if (a.flag("promote")) "dialogs.audit.guestsOnPromote" else "dialogs.audit.guestsOn")
        "cases" -> {
            val group = groupOf("group")
            when {
                a.given("on") && a.given("group") || !a.given("on") && !a.given("group") -> t("dialogs.audit.casesChange")
                a.given("on") -> t(if (on) "dialogs.audit.casesOn" else "dialogs.audit.casesOff")
                a.text("group") == "" -> t("dialogs.audit.casesGroupNone")
                group == null -> t("dialogs.audit.casesGroupGone")
                else -> t("dialogs.audit.casesGroup", "group" to group)
            }
        }
        "case_gift" -> about("dialogs.audit.caseGift", "n" to (a.long("n") ?: 0))
        "file_move" -> {
            val from = a.words("from", 300)
            val folder = a.words("folder", 300)
            if (from == null || folder == null || name == null) unknown
            else t("dialogs.audit.fileMove", "from" to from, "to" to "${if (folder == "/") "" else folder}/$name")
        }
        "file_delete" -> named("dialogs.audit.fileDelete")
        "message_delete" -> a.words("author", 256).let { author ->
            if (author == null) t("dialogs.audit.messageDeleteSomeone") else t("dialogs.audit.messageDelete", "name" to called(server, author))
        }
        else -> unknown
    }
}
