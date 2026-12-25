package de.schatter.android.ui.chat

// The marks a message is formatted with, put around what is selected in the composer, as in
// client/src/lib/format.ts, line for line. Nothing is formatted here: the text gets the
// characters a person would have typed.

/** Every format there is, as it is typed: what stands before the words and what after. `↵` is a new line. */
enum class Format(val id: String, val open: String, val close: String, internal val mark: String? = null) {
    BOLD("bold", "**", "**", "**"),
    ITALIC("italic", "*", "*", "*"),
    SPOILER("spoiler", "||", "||", "||"),
    CODE("code", "`", "`", "`"),
    BLOCK("block", "```↵", "↵```"),
    QUOTE("quote", "> ", ""),
}

/** One change to a text: [insert] takes the place of [from]..[to], then [start]..[end] is selected. */
data class Change(val from: Int, val to: Int, val insert: String, val start: Int, val end: Int)

/** How many stars stand in a row before [i] ([step] -1) or from [i] on (1). */
private fun stars(text: CharSequence, i: Int, step: Int): Int {
    var n = 0
    var k = if (step < 0) i - 1 else i
    while (text.getOrNull(k) == '*') { n++; k += step }
    return n
}

/** Whether [mark] already stands on both sides of [s]..[e]. Three stars are bold and italic, two only bold. */
private fun marked(text: CharSequence, mark: String, s: Int, e: Int): Boolean {
    if (mark[0] != '*') return s >= mark.length && text.startsWith(mark, s - mark.length) && text.startsWith(mark, e)
    val n = minOf(stars(text, s, -1), stars(text, e, 1))
    return if (mark.length == 1) n == 1 || n >= 3 else n >= 2
}

/**
 * The change that gives the selection [start]..[end] of [text] a format, or takes it away where
 * it has it. Without a selection the marks are put down with the caret between them.
 */
fun format(text: String, start: Int, end: Int, kind: Format): Change {
    var s = minOf(start, end).coerceIn(0, text.length)
    var e = maxOf(start, end).coerceIn(0, text.length)
    val mark = kind.mark

    if (kind == Format.QUOTE) {
        // Whole lines; a selection that ends at the start of a line does not take that line.
        if (e > s && text[e - 1] == '\n') e--
        val from = if (s == 0) 0 else text.lastIndexOf('\n', s - 1) + 1
        val to = text.indexOf('\n', e).let { if (it < 0) text.length else it }
        val lines = text.substring(from, to).split('\n')
        val quoted = lines.all { it.startsWith("> ") || it == ">" }
        val insert = lines.joinToString("\n") { if (quoted) it.drop(2) else "> $it" }
        val after = from + insert.length
        return Change(from, to, insert, if (s == e) after else from, after)
    }

    if (mark == null) {
        // The fences stand on lines of their own.
        val before = if (s > 0 && text[s - 1] != '\n') "\n" else ""
        val after = if (e < text.length && text[e] != '\n') "\n" else ""
        val inner = s + before.length + 4
        return Change(s, e, "$before```\n${text.substring(s, e)}\n```$after", inner, inner + e - s)
    }

    // A mark hugs its words: the whitespace at the ends of the selection stays outside.
    while (s < e && text[s].isWhitespace()) s++
    while (e > s && text[e - 1].isWhitespace()) e--
    val n = mark.length
    if (marked(text, mark, s, e) && (s < e || text.startsWith(mark + mark, s - n))) {
        return Change(s - n, e + n, text.substring(s, e), s - n, e - n)
    }
    return Change(s, e, mark + text.substring(s, e) + mark, s + n, e + n)
}
