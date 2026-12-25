package de.schatter.android.ui.settings

/** A group of changes: its heading, or null for what stands under the version itself. */
data class Changes(val title: String?, val notes: MutableList<String> = mutableListOf(), val items: MutableList<String> = mutableListOf())

/** A version in the patch notes. */
data class Release(val version: String, val date: String?, val groups: MutableList<Changes> = mutableListOf()) {
    val unreleased get() = version.equals("unreleased", ignoreCase = true)
}

private val RELEASE = Regex("""^##(?!#)\s+(.+?)\s*$""")
private val DATED = Regex("""^(.+?)\s+\((.+)\)$""")
private val GROUP = Regex("""^(?:\*\*(.+)\*\*|###\s+(.+?))\s*$""")
private val ITEM = Regex("""^[-*]\s+(.*)$""")

/**
 * Splits the patch notes (CHANGELOG.md at the top of the repository) into versions, in the order
 * of the file, as client/src/lib/changelog.ts does; the form they have is described there.
 */
fun parseChangelog(text: String): List<Release> {
    val releases = mutableListOf<Release>()
    var group: Changes? = null
    // What the next indented or plain line continues: the last of an item list, of paragraphs, or nothing.
    var open: MutableList<String>? = null
    for (raw in text.lineSequence()) {
        val line = raw.trimEnd()
        val head = RELEASE.matchEntire(line)
        if (head != null) {
            val dated = DATED.matchEntire(head.groupValues[1])
            releases += Release((dated?.groupValues?.get(1) ?: head.groupValues[1]).replace(Regex("^[vV](?=\\d)"), ""), dated?.groupValues?.get(2))
            group = null
            open = null
            continue
        }
        val release = releases.lastOrNull() ?: continue
        if (line.isBlank()) { open = null; continue }
        val title = GROUP.matchEntire(line)
        if (title != null) {
            group = Changes(title.groupValues[1].ifEmpty { title.groupValues[2] }.trim()).also { release.groups += it }
            open = null
            continue
        }
        val now = group ?: Changes(null).also { group = it; release.groups += it }
        val item = ITEM.matchEntire(line)
        val going = open
        if (item != null) {
            now.items += item.groupValues[1].trim()
            open = now.items
        } else if (going != null && (line[0].isWhitespace() || going === now.notes)) {
            going[going.lastIndex] = going.last() + " " + line.trim()
        } else {
            now.notes += line.trim()
            open = now.notes
        }
    }
    for (r in releases) r.groups.removeAll { it.notes.isEmpty() && it.items.isEmpty() }
    return releases
}
