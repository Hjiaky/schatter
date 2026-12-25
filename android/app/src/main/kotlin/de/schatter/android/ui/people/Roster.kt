package de.schatter.android.ui.people

import android.icu.text.Collator
import de.schatter.android.core.Group
import de.schatter.android.core.Member
import de.schatter.android.core.Role
import java.text.Normalizer
import java.util.Locale

/**
 * What a name is compared by to tell whether two people bear the same (`nameKey` in
 * client/src/lib/protocol.ts): without regard to case, to the form of a letter or to white space.
 */
fun nameKey(name: String): String {
    fun form(s: String) = Normalizer.normalize(s, Normalizer.Form.NFKC)
    return form(form(name).uppercase(Locale.ROOT).lowercase(Locale.ROOT)).replace(SPACES, " ").trim()
}

private val SPACES = Regex("[\\s\\p{Z}\\uFEFF]+")

/** The ids whose name another one bears as well: there the names do not say who is who. */
fun sharedNames(people: Iterable<Pair<String, String>>): Set<String> {
    val first = HashMap<String, String>()
    val shared = HashSet<String>()
    for ((id, name) in people) {
        val other = first.putIfAbsent(nameKey(name), id) ?: continue
        if (other != id) { shared += other; shared += id }
    }
    return shared
}

/** The start of a key, beside a name that two people bear. */
fun shortId(id: String): String = "${id.take(4)}·${id.drop(4).take(4)}"

/** A key as it is shown to be compared: 16 hex in four groups. Eight could be ground out to look like another's. */
fun fingerprint(id: String): String = id.take(16).chunked(4).joinToString(" ")

/** Someone in the list of members, with what does not change from row to row worked out once. */
class Listed(val member: Member, val key: String, val tag: String?, val groups: List<Group>)

/** Who is here, as the web client lists them (Members.svelte): by role, then by name. */
class Roster(val online: List<Listed>, val offline: List<Listed>, val guests: List<Listed>) {
    val size get() = online.size + offline.size + guests.size

    /** Those whose name has [text] in it, or whose key begins with it. */
    fun find(text: String): List<Listed> {
        val key = nameKey(text)
        val hex = key.filterNot { it == ' ' || it == '·' }
        return (online + offline + guests).filter { key in it.key || (hex.length >= 4 && it.member.id.startsWith(hex)) }
    }
}

/**
 * Sorts [members] into the list. [former]: the names of people who left, which count for telling
 * namesakes apart. [guests]: whether the server has a role above guest; else nobody is one.
 */
fun rosterOf(members: Collection<Member>, former: Map<String, String>, groups: List<Group>, guests: Boolean, locale: Locale): Roster {
    // A member's name counts, not the one they had when they were away.
    val names = former + members.associate { it.id to it.name }
    val shared = sharedNames(names.toList())
    val collator = Collator.getInstance(locale)
    val order = groups.withIndex().associate { it.value.id to it }
    val sorted = members
        .map { m ->
            val theirs = if (m.groups.isEmpty()) emptyList() else m.groups.mapNotNull(order::get).sortedBy { it.index }.map { it.value }
            Listed(m, nameKey(m.name), if (m.id in shared) shortId(m.id) else null, theirs) to collator.getCollationKey(m.name)
        }
        .sortedWith(
            compareByDescending<Pair<Listed, android.icu.text.CollationKey>> { it.first.member.role }.thenBy { it.second }.thenBy { it.first.member.id },
        )
        .map { it.first }
    fun guest(l: Listed) = guests && l.member.role < Role.REGULAR
    val (below, listed) = sorted.partition(::guest)
    val (online, offline) = listed.partition { it.member.online }
    return Roster(online, offline, below.sortedByDescending { it.member.online })
}
