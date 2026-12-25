package de.schatter.android.ui.settings

// What a server takes for a name (client/src/lib/protocol.ts and util.ts), said before it is sent.

/** The characters a name has at most where no server says less. */
const val NAME_MOST = 32

private val GAPS = listOf(
    0x09..0x0d, 0x20..0x20, 0x85..0x85, 0xa0..0xa0, 0x1680..0x1680, 0x2000..0x200a, 0x2028..0x2029, 0x202f..0x202f, 0x205f..0x205f, 0x3000..0x3000,
)

/** `NOT_IN_NAMES`: what cannot be seen, or turns the text around. */
private val HIDDEN = listOf(
    0x00..0x1f, 0x7f..0x9f, 0xad..0xad, 0x61c..0x61c, 0x180e..0x180e, 0x200b..0x200f, 0x202a..0x202e, 0x2060..0x2069, 0xfeff..0xfeff,
    0x2028..0x2029, 0x115f..0x1160, 0x2800..0x2800, 0x3164..0x3164, 0xffa0..0xffa0, 0xe0000..0xe0fff, 0xfff9..0xfffb, 0xd800..0xdfff,
)

private fun List<IntRange>.has(c: Int) = any { c in it }

/** A name as it is sent: control characters become spaces, a run of spaces one, none at the ends. */
fun cleanName(raw: String): String = buildString {
    // JavaScript's `\s`: the gaps, and the mark at the start of a file.
    for (c in raw.codePoints()) {
        if (c < 0x20 || c in 0x7f..0x9f || GAPS.has(c) || c == 0xfeff) { if (isNotEmpty() && last() != ' ') append(' ') } else appendCodePoint(c)
    }
}.trim(' ')

/** Why a server that allows [most] characters refuses this name, as a key of the words (`{max}` is [most]), or null where it takes it. */
fun nameProblem(name: String, most: Int): String? {
    val chars = name.codePoints().toArray().dropWhile(GAPS::has).dropLastWhile(GAPS::has)
    return when {
        chars.isEmpty() -> "core.name.empty"
        chars.size > most -> "core.name.long"
        chars.any(HIDDEN::has) -> "core.name.invisible"
        else -> null
    }
}

/** A person's key as it is shown to be compared: 16 signs in four groups. Fewer could be ground out by someone who wants a key that looks like another's. */
fun fingerprint(id: String): String = id.take(16).chunked(4).joinToString(" ")
