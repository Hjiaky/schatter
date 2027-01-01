package de.schatter.android.ui.server

import androidx.compose.foundation.background
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.unit.dp
import de.schatter.android.core.Channel
import de.schatter.android.core.ChannelKind
import de.schatter.android.core.Core
import de.schatter.android.core.Group
import de.schatter.android.core.Server
import de.schatter.android.core.isEncrypted
import de.schatter.android.core.text
import de.schatter.android.ui.parts.Avatar
import de.schatter.android.ui.parts.Button
import de.schatter.android.ui.parts.Field
import de.schatter.android.ui.parts.Heading
import de.schatter.android.ui.parts.Hint
import de.schatter.android.ui.parts.Icon
import de.schatter.android.ui.parts.Kind
import de.schatter.android.ui.parts.PageList
import de.schatter.android.ui.parts.Section
import de.schatter.android.ui.parts.Tick
import de.schatter.android.ui.parts.TwoButtons
import de.schatter.android.ui.t
import de.schatter.android.ui.theme.*
import kotlinx.serialization.json.JsonArray
import kotlinx.serialization.json.JsonObject
import kotlinx.serialization.json.JsonPrimitive
import kotlinx.serialization.json.contentOrNull
import kotlinx.serialization.json.put

// Who may do what in a channel (client/src/components/ChannelSettings.svelte, SubjectPicker.svelte,
// VisibleTo.svelte and client/src/lib/visibility.ts).

/**
 * Something a list can be kept for: what it is called, the kinds of channel it applies to, and
 * whether everyone may where no list says otherwise (else moderators and up).
 */
class Perm(val id: String, val label: String, val kinds: Set<ChannelKind>, val everyone: Boolean)

private val TEXT = setOf(ChannelKind.TEXT)
private val VOICE = setOf(ChannelKind.VOICE)

/** Everything a list can be kept for, in the web client's order. */
val Perms = listOf(
    Perm("view", "dialogs.perm.view", TEXT + VOICE, true),
    Perm("send", "dialogs.perm.send", TEXT, true),
    Perm("react", "dialogs.perm.react", TEXT, true),
    Perm("mention_everyone", "dialogs.perm.mentionEveryone", TEXT, false),
    Perm("manage_messages", "dialogs.perm.manageMessages", TEXT, false),
    Perm("attach", "dialogs.perm.attach", TEXT, true),
    Perm("speak", "dialogs.perm.speak", VOICE, true),
    Perm("share", "dialogs.perm.share", VOICE, true),
)

/** Those that apply to [channel]; to a voice channel that is written in, a text channel's as well. Null: all. */
fun permsOf(server: Server, channel: Channel?): List<Perm> = Perms.filter { p ->
    // Who reads an encrypted channel is decided in it, by its keepers, and not by a list here; files are not taken there.
    !(channel != null && isEncrypted(channel.id) && p.id in listOf("view", "attach", "mention_everyone")) &&
    (    channel == null || channel.kind in p.kinds || (channel.kind == ChannelKind.VOICE && server.has("voice_text") && ChannelKind.TEXT in p.kinds))
}

/** Who may, by what: the lists that are set for a channel, or for all of them (`""`). */
typealias Lists = Map<String, List<String>>

/** Asks for the lists of a channel; null if no answer came. */
suspend fun Core.lists(server: String, channel: String): Lists? =
    askFor(server, "acl_get", "acl", { it.text("channel") == channel }) { put("channel", channel) }
        ?.let { frame ->
            (frame["lists"] as? JsonObject).orEmpty().mapValues { (_, list) ->
                (list as? JsonArray).orEmpty().mapNotNull { (it as? JsonPrimitive)?.contentOrNull }
            }
        }

/** What an entry of a list means, for people. */
fun subjectName(server: Server, subject: String): String {
    val id = subject.drop(2)
    return when (subject.take(2)) {
        "u:" -> server.nameOf(id)
        "g:" -> server.groups.firstOrNull { it.id == id }?.name ?: t("core.acl.deletedGroup")
        else -> when (id) {
            "member" -> if (server.has("guests")) t("core.acl.guestsUp") else t("core.acl.everyone")
            "regular" -> t("core.acl.membersUp")
            "mod" -> t("core.acl.modsUp")
            "admin" -> t("core.acl.admins")
            "owner" -> t("core.acl.owner")
            else -> subject.take(40)
        }
    }
}

/** The names of a list, as far as a line can hold them. */
fun namesOf(server: Server, list: List<String>): String =
    list.take(20).joinToString(", ") { subjectName(server, it) } + if (list.size > 20) " …" else ""

/** Who may [perm] now, in words. [own]: the channel's lists, [fallback]: those for all, null on that page itself. */
fun summary(server: Server, perm: Perm, own: Lists, fallback: Lists?): String {
    own[perm.id]?.takeIf { it.isNotEmpty() }?.let { return namesOf(server, it) }
    fallback?.get(perm.id)?.takeIf { it.isNotEmpty() }?.let { return t("dialogs.acl.serverDefault", "names" to namesOf(server, it)) }
    // In guest mode the default leaves guests out of these, whatever a list says of the last two.
    if (server.guestMode && perm.id in listOf("view", "attach", "share")) return t("dialogs.acl.membersAndUp")
    return if (perm.everyone) t("dialogs.acl.everyone") else t("dialogs.acl.modsAndUp")
}

/** Who sees a channel, as one choice instead of a list. */
enum class Visible(val subject: String?) { DEFAULT(null), ALL("r:member"), REGULAR("r:regular"), MOD("r:mod"), CUSTOM(null) }

/** What a channel's `view` list comes to; [fallback]: the server's for all channels. */
fun visibleOf(own: List<String>?, fallback: List<String>?, guestMode: Boolean): Visible = when {
    own.isNullOrEmpty() -> if (!fallback.isNullOrEmpty()) Visible.DEFAULT else if (guestMode) Visible.REGULAR else Visible.ALL
    // Whoever else is named beside everyone is named for nothing.
    Visible.ALL.subject in own -> Visible.ALL
    own.size > 1 -> Visible.CUSTOM
    else -> Visible.entries.firstOrNull { it.subject == own[0] } ?: Visible.CUSTOM
}

/** The list that makes a channel visible like that; null takes the list away. */
fun subjectsFor(choice: Visible, chosen: List<String>): List<String>? = when (choice) {
    Visible.DEFAULT -> null
    Visible.CUSTOM -> chosen.ifEmpty { null }
    else -> listOfNotNull(choice.subject)
}

/** Who sees a channel, every choice in view. [named]: who [Visible.CUSTOM] is now. */
@Composable
fun VisibleTo(server: Server, value: Visible, fallback: List<String>, named: List<String>, enabled: Boolean, onChoose: (Visible) -> Unit) =
    Section(t("dialogs.visible.label")) {
        @Composable
        fun choice(v: Visible, text: String, hint: String? = null) = Tick(text, value == v, { onChoose(v) }, hint, one = true, enabled = enabled)
        Column {
            // The server's own list is a choice only where it has one: without it, what applies is one of the others.
            if (fallback.isNotEmpty()) choice(Visible.DEFAULT, t("dialogs.acl.serverDefault", "names" to namesOf(server, fallback)))
            choice(Visible.ALL, t("dialogs.visible.all"), if (server.guestMode) t("dialogs.visible.allNote") else null)
            choice(Visible.REGULAR, t("dialogs.visible.regular"))
            choice(Visible.MOD, t("dialogs.visible.mod"))
            choice(Visible.CUSTOM, t("dialogs.visible.custom"), if (value == Visible.CUSTOM && named.isNotEmpty()) namesOf(server, named) else null)
        }
    }

/** Everyone whose name has [query] in it, by name; [first] before the others. */
fun peopleFor(server: Server, query: String, first: Set<String> = emptySet()) =
    server.members.values.filter { !it.gone && it.name.contains(query.trim(), ignoreCase = true) }
        .sortedWith(compareBy({ it.id !in first }, { it.name.lowercase() }, { it.id }))

/**
 * Who a list names: roles, groups and people, searched and ticked. [onSave] with null goes back to
 * the default, which is offered where [canReset]. A page of its own, under [title].
 */
@Composable
fun SubjectPicker(
    server: Server,
    title: String,
    before: List<String>,
    onBack: () -> Unit,
    asking: Asking,
    canReset: Boolean = true,
    onSave: (List<String>?) -> Unit,
) {
    var chosen by rememberSaveable { mutableStateOf(before) }
    var query by rememberSaveable { mutableStateOf("") }
    fun fits(name: String) = name.contains(query.trim(), ignoreCase = true)
    val roles = buildList {
        if (server.has("guests")) add("r:regular" to t("dialogs.acl.membersAndUp"))
        add("r:mod" to t("dialogs.acl.modsAndUp"))
        // What the list names and no line below stands for: without one it could not be taken off.
        for (s in before) {
            val known = when (s.take(2)) {
                "u:" -> server.members[s.drop(2)]?.gone == false
                "g:" -> server.groups.any { it.id == s.drop(2) }
                else -> any { it.first == s }
            }
            if (!known) add(s to subjectName(server, s))
        }
    }.distinctBy { it.first }.filter { fits(it.second) }
    val groups = server.groups.filter { fits(it.name) }.distinctBy { it.id }
    // Whom the list names already come first, so that they are found on a large server.
    val named = remember { before.filter { it.startsWith("u:") }.map { it.drop(2) }.toSet() }
    val people = remember(server.members, query) { peopleFor(server, query, named) }
    fun toggle(subject: String) { chosen = if (subject in chosen) chosen - subject else chosen + subject }

    PageList(
        title, onBack,
        foot = {
            Refused(asking)
            val free = server.ready && !asking.busy
            if (canReset) TwoButtons(
                { Button(t("dialogs.acl.onlyThese"), { onSave(chosen) }, it, Kind.PRIMARY, free && chosen.isNotEmpty()) },
                { Button(t("dialogs.acl.useDefault"), { onSave(null) }, it, enabled = free) },
            ) else TwoButtons(
                { Button(t("dialogs.acl.onlyThese"), { onSave(chosen) }, it, Kind.PRIMARY, chosen.isNotEmpty()) },
                { Button(t("common.cancel"), onBack, it) },
            )
        },
    ) {
        item("search") { Field(query, { query = it.take(64) }, Modifier.padding(bottom = S3), placeholder = t("android.access.search")) }
        if (roles.isNotEmpty()) {
            item("roles") { Heading(t("android.access.roles"), Modifier.padding(top = S3, bottom = S1)) }
            items(roles.size, { roles[it].first }) { i ->
                val (subject, name) = roles[i]
                Tick(name, subject in chosen, { toggle(subject) }, lead = { Lead { Icon("users") } })
            }
        }
        if (groups.isNotEmpty()) {
            item("groups") { Heading(t("dialogs.groups.title"), Modifier.padding(top = S3, bottom = S1)) }
            items(groups.size, { "g:" + groups[it].id }) { i ->
                val g = groups[i]
                Tick(g.name, "g:${g.id}" in chosen, { toggle("g:${g.id}") }, lead = { Lead { Swatch(g) } })
            }
        }
        if (people.isNotEmpty()) {
            item("people") { Heading(t("android.access.people"), Modifier.padding(top = S3, bottom = S1)) }
            items(people.size, { "u:" + people[it].id }) { i ->
                val m = people[i]
                Tick(m.name, "u:${m.id}" in chosen, { toggle("u:${m.id}") }, lead = { Avatar(server, m.id, 32.dp) })
            }
        }
        if (roles.isEmpty() && groups.isEmpty() && people.isEmpty()) item("none") { Hint(t("android.access.none"), Modifier.padding(top = S3)) }
    }
}

/** What stands before a line, as wide as a face, so that the names stand below each other. */
@Composable
private fun Lead(content: @Composable () -> Unit) = Box(Modifier.size(32.dp), Alignment.Center) { content() }

private val HEX = Regex("#[0-9a-fA-F]{6}")

/** A server's word for a colour, if it is `#rrggbb`. */
fun colourOf(hex: String?): Color? = hex?.takeIf(HEX::matches)?.let { Color(0xFF000000 or it.drop(1).toLong(16)) }

/** The colour of a group; without one a quiet dot. */
@Composable
fun Swatch(group: Group) = Box(Modifier.size(12.dp).clip(CircleShape).background(colourOf(group.color) ?: look.text3))
