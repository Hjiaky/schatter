package de.schatter.android.ui.setup

import de.schatter.android.core.Server
import de.schatter.android.ui.t

// What a name may be: the web client's rule (`nameProblem`, `cleanName` in client/src/lib), which is
// the server's. A name is told what is wrong with it while it can still be changed.

/** How long a name may be on a server that does not say. */
const val NAME_MAX = 32
/** The longest a name's field takes: an end to what is typed. */
const val NAME_FIELD = 256

enum class NameProblem { EMPTY, LONG, INVISIBLE }

/** What a server trims from the ends: Unicode's white space. */
private fun space(c: Int) = c in 0x09..0x0d || c == 0x20 || c == 0x85 || c == 0xa0 || c == 0x1680 || c in 0x2000..0x200a ||
    c == 0x2028 || c == 0x2029 || c == 0x202f || c == 0x205f || c == 0x3000

/** What a server refuses inside: control characters, and what changes how a name reads without being seen. */
private fun unseen(c: Int) = c in 0..0x1f || c in 0x7f..0x9f || c == 0xad || c == 0x61c || c == 0x180e || c in 0x200b..0x200f ||
    c in 0x2028..0x202e || c in 0x2060..0x2069 || c == 0xfeff || c == 0x115f || c == 0x1160 || c == 0x2800 || c == 0x3164 ||
    c == 0xffa0 || c in 0xfff9..0xfffb || c in 0xe0000..0xe0fff

/** A name as it is sent: control characters become spaces, a run of spaces one, none at the ends. */
fun cleanName(raw: String): String {
    val out = StringBuilder()
    var gap = false
    for (c in raw.codePoints().toArray()) {
        if (space(c) || c in 0..0x1f || c in 0x7f..0x9f) {
            gap = out.isNotEmpty()
        } else {
            if (gap) out.append(' ')
            gap = false
            out.appendCodePoint(c)
        }
    }
    return out.toString()
}

/** Why a server that allows [max] characters refuses this name, or null where it takes it. */
fun nameProblem(name: String, max: Int = NAME_MAX): NameProblem? {
    val chars = name.codePoints().toArray().dropWhile(::space).dropLastWhile(::space)
    return when {
        chars.isEmpty() -> NameProblem.EMPTY
        chars.size > max -> NameProblem.LONG
        chars.any(::unseen) -> NameProblem.INVISIBLE
        else -> null
    }
}

/** What to tell someone about the name they typed, or null where it is one. */
fun nameError(typed: String, max: Int = NAME_MAX): String? = when (nameProblem(cleanName(typed), max)) {
    NameProblem.EMPTY -> t("core.name.empty")
    NameProblem.LONG -> t("core.name.long", "max" to max)
    NameProblem.INVISIBLE -> t("core.name.invisible")
    null -> null
}

/** Characters one's own name may have: it goes to every server, so the least any of them allows. */
fun nameLimit(servers: List<Server>): Int =
    servers.mapNotNull { s -> s.info?.limits?.name?.takeIf { it > 0 } }.minOrNull()?.coerceAtMost(NAME_FIELD) ?: NAME_MAX

/** The start of a key, for a person to compare. */
fun fingerprint(id: String): String = id.take(16).chunked(4).joinToString(" ")
