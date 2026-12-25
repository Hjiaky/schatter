package de.schatter.android.ui.server

import de.schatter.android.ui.t

// What a name may be (client/src/lib/protocol.ts, `nameProblem`): what the server would refuse
// is said while it can still be changed, and not sent.

private val SPACE = listOf(
    0x09..0x0d, 0x20..0x20, 0x85..0x85, 0xa0..0xa0, 0x1680..0x1680, 0x2000..0x200a, 0x2028..0x2029,
    0x202f..0x202f, 0x205f..0x205f, 0x3000..0x3000,
)

private val NOT_IN_NAMES = listOf(
    // Control characters.
    0x00..0x1f, 0x7f..0x9f,
    // Soft hyphen, direction marks and overrides, zero-width characters.
    0xad..0xad, 0x61c..0x61c, 0x180e..0x180e, 0x200b..0x200f, 0x202a..0x202e, 0x2060..0x2069, 0xfeff..0xfeff,
    0x2028..0x2029,
    // Fillers that are letters to Unicode and blank to the eye.
    0x115f..0x1160, 0x2800..0x2800, 0x3164..0x3164, 0xffa0..0xffa0,
    // Tags, variation selectors beyond the emoji one, interlinear marks.
    0xe0000..0xe0fff, 0xfff9..0xfffb,
    // Half of a surrogate pair.
    0xd800..0xdfff,
)

private fun List<IntRange>.has(c: Int) = any { c in it }

/** What was typed, on one line and without room at its ends. */
fun cleanName(raw: String): String =
    raw.replace(Regex("[\\x00-\\x1f\\x7f-\\x9f]"), " ").replace(Regex("[\\s\\u00a0\\u1680\\u2000-\\u200a\\u2028\\u2029\\u202f\\u205f\\u3000\\ufeff]+"), " ").trim()

/** What to say to someone whose [name] a server that takes [max] characters would refuse, or null. */
fun nameError(name: String, max: Int): String? {
    // Characters as the server counts them: an emoji outside the basic plane is one, not two.
    val chars = name.codePoints().toArray().toList().dropWhile(SPACE::has).dropLastWhile(SPACE::has)
    return when {
        chars.isEmpty() -> t("core.name.empty")
        chars.size > max -> t("core.name.long", "max" to max)
        chars.any(NOT_IN_NAMES::has) -> t("core.name.invisible")
        else -> null
    }
}

/** At most [max] characters of a text, never half of one. */
fun atMost(text: String, max: Int): String =
    if (text.codePointCount(0, text.length) <= max) text else text.substring(0, text.offsetByCodePoints(0, max))
