package de.schatter.android

import de.schatter.android.core.Member
import de.schatter.android.core.Role
import de.schatter.android.core.Server
import de.schatter.android.core.ServerInfo
import de.schatter.android.core.WireJson
import de.schatter.android.ui.chat.Format
import de.schatter.android.ui.chat.Pick
import de.schatter.android.ui.chat.Query
import de.schatter.android.ui.chat.Resolved
import de.schatter.android.ui.chat.candidates
import de.schatter.android.ui.chat.commandsFor
import de.schatter.android.ui.chat.encodeMeta
import de.schatter.android.ui.chat.format
import de.schatter.android.ui.chat.mentionAt
import de.schatter.android.ui.chat.resolveMentions
import de.schatter.android.ui.chat.showMentions
import kotlinx.serialization.json.jsonObject
import org.junit.Assert.assertEquals
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Test
import java.util.Locale

/** What becomes of a text on its way out, held to what the web client does (client/src/lib, client/scripts). */
class ComposingTest {
    private val ann = Pick("Ann", "a".repeat(64))
    private val anna = Pick("Anna", "b".repeat(64))

    @Test
    fun aNamePickedBecomesWhoItIs() {
        assertEquals(Resolved("hi <@${anna.id}>, and <@${ann.id}>!", listOfNotNull(anna.id, ann.id)), resolveMentions("hi @Anna, and @Ann!", listOf(ann, anna)))
        // Typed and not picked, it is a word; so is a pick whose name was deleted again.
        assertEquals(Resolved("hi @Mei"), resolveMentions("hi @Mei", listOf(ann)))
        // Twice in the text, once in the list.
        assertEquals(Resolved("<@${ann.id}><@${ann.id}>", listOfNotNull(ann.id)), resolveMentions("@Ann@Ann", listOf(ann)))
        assertEquals(Resolved("@everyone @here", all = true, here = true), resolveMentions("@everyone @here", listOf(Pick.ALL, Pick.HERE)))
        assertEquals(Resolved("@everyone"), resolveMentions("@everyone", emptyList()))
        // A name that is the start of a key does not reach into a token already written.
        assertEquals("<@${ann.id}> <@${anna.id}>", resolveMentions("@Ann @a", listOf(ann, Pick("a", anna.id))).content)
    }

    @Test
    fun andBackForAnEdit() {
        val content = "ask <@${ann.id}> or <@${anna.id}>, <@${ann.id}>"
        val (text, picks) = showMentions(content) { if (it == ann.id) "Ann" else "Anna" }
        assertEquals("ask @Ann or @Anna, @Ann", text)
        assertEquals(content, resolveMentions(text, picks).content)
    }

    /** The strings are what `encodeMeta` of client/src/lib/server.svelte.ts returned for the same. */
    @Test
    fun metaIsWrittenAsTheWebClientWritesIt() {
        val file = WireJson.parseToJsonElement("""{"h":"aa","n":"Käse \"alt\".png","s":3,"m":"image/png","w":1,"ht":2,"t":"bb","sp":true}""").jsonObject
        assertEquals(
            """{"re":"R","at":["b","c"],"all":true,"here":true,"files":[{"h":"aa","n":"Käse \"alt\".png","s":3,"m":"image/png","w":1,"ht":2,"t":"bb","sp":true}]}""",
            encodeMeta("R", listOf("b", "c", "b"), all = true, here = true, files = listOf(file)),
        )
        assertNull(encodeMeta())
        assertEquals("""{"files":[{"h":"aa"}],"ttl":3600}""", encodeMeta(files = listOf(WireJson.parseToJsonElement("""{"h":"aa"}""").jsonObject), ttl = 3600))
        // Only of files: a message itself stays.
        assertNull(encodeMeta(ttl = 3600))
        assertEquals((0..19).joinToString(",", """{"at":[""", "]}") { "\"u$it\"" }, encodeMeta(at = List(25) { "u$it" }))
    }

    @Test
    fun aMentionStartsAWord() {
        assertEquals(Query(3, 6, "ol"), mentionAt("hi @ol", 6))
        assertEquals(Query(0, 1, ""), mentionAt("@", 1))
        assertEquals(Query(3, 4, ""), mentionAt("hi @ol", 4))
        for (none in listOf("mail@x", "hi", "@a b", "@" + "x".repeat(33))) assertNull(none, mentionAt(none, none.length))
    }

    @Test
    fun whoCanBeMeant() {
        fun member(c: Char, name: String, online: Boolean = true) = Member(c.toString().repeat(64), name, Role.REGULAR, online)
        val me = member('0', "Olaf").copy(role = Role.ADMIN)
        val all = listOf(me, member('1', "Carol"), member('2', "Oli", online = false), member('3', "olga"), member('4', "Ole"))
        fun server(vararg features: String, who: Member = me) =
            Server("https://x.example", me = who, info = ServerInfo("s", "S", features = features.toList()), members = all.associateBy { it.id })
        fun names(s: Server, q: String) = candidates(s, "c", q, Locale.ENGLISH).map { it.label }
        // Those that begin with it, who is there, by name; never oneself.
        assertEquals(listOf("Ole", "olga", "Oli", "Carol"), names(server("mention"), "ol"))
        assertEquals(emptyList<String>(), names(server(), "ol"))
        assertEquals(listOf("Ole", "olga", "Oli", "Carol", "everyone", "here"), names(server("mention", "mod"), "").sortedBy { listOf("Ole", "olga", "Oli", "Carol", "everyone", "here").indexOf(it) })
        assertEquals(listOf("everyone"), names(server("mention", "mod"), "every"))
        assertEquals(emptyList<String>(), names(server("mention", "mod", who = me.copy(role = Role.REGULAR)), "every"))
    }

    /** client/scripts/commands.check.mjs */
    @Test
    fun commandsGoOnFromWhatIsTyped() {
        val offered = listOf(listOf("/status", "/alt"), listOf("/stumm 1h", "/status"), listOf("/hilfe"))
        assertEquals(listOf("/hilfe", "/stumm 1h", "/status", "/alt"), commandsFor("/", offered))
        assertEquals(listOf("/stumm 1h", "/status"), commandsFor("/ST", offered))
        for (none in listOf("/status", "/x", "", "status", " /", "/" + "a".repeat(4000))) assertTrue(none, commandsFor(none, offered).isEmpty())
        assertEquals(12, commandsFor("/", List(40) { listOf("/c$it") }).size)
    }

    /** The text with its selection written as `[ ]`, after a format; client/scripts/format.check.mjs. */
    private fun press(kind: Format, marked: String): String {
        val start = marked.indexOf('[')
        val end = marked.indexOf(']') - 1
        val text = marked.replace("[", "").replace("]", "")
        val c = format(text, start, end, kind)
        val out = text.replaceRange(c.from, c.to, c.insert)
        return out.substring(0, c.start) + "[" + out.substring(c.start, c.end) + "]" + out.substring(c.end)
    }

    @Test
    fun aFormatIsPutAroundTheSelectionAndTakenAway() {
        for ((kind, before, after) in listOf(
            Triple(Format.BOLD, "a [b] c", "a **[b]** c"), Triple(Format.BOLD, "a **[b]** c", "a [b] c"),
            Triple(Format.ITALIC, "[b]", "*[b]*"), Triple(Format.ITALIC, "*[b]*", "[b]"),
            Triple(Format.SPOILER, "a [b]", "a ||[b]||"), Triple(Format.SPOILER, "a ||[b]||", "a [b]"),
            Triple(Format.CODE, "[x = 1]", "`[x = 1]`"), Triple(Format.CODE, "`[x = 1]`", "[x = 1]"),
            Triple(Format.BOLD, "a[ b ]c", "a **[b]** c"),
            Triple(Format.BOLD, "a []", "a **[]**"), Triple(Format.BOLD, "a **[]**", "a []"),
            Triple(Format.ITALIC, "[]", "*[]*"), Triple(Format.ITALIC, "*[]*", "[]"), Triple(Format.BOLD, "[  ]", "  **[]**"),
            Triple(Format.ITALIC, "**[b]**", "***[b]***"), Triple(Format.ITALIC, "***[b]***", "**[b]**"),
            Triple(Format.BOLD, "***[b]***", "*[b]*"), Triple(Format.BOLD, "*[b]*", "***[b]***"),
            Triple(Format.BOLD, "**[]**", "[]"), Triple(Format.ITALIC, "**[]**", "***[]***"),
            Triple(Format.BLOCK, "[a\nb]", "```\n[a\nb]\n```"), Triple(Format.BLOCK, "x [a] y", "x \n```\n[a]\n```\n y"),
            Triple(Format.BLOCK, "[]", "```\n[]\n```"),
            Triple(Format.QUOTE, "a[]b", "> ab[]"), Triple(Format.QUOTE, "one\nt[wo\nth]ree\nfour", "one\n[> two\n> three]\nfour"),
            Triple(Format.QUOTE, "one\n[> two\n> three]\nfour", "one\n[two\nthree]\nfour"),
            Triple(Format.QUOTE, "[one\n]two", "[> one]\ntwo"), Triple(Format.QUOTE, "[> one\ntwo]", "[> > one\n> two]"),
            Triple(Format.QUOTE, "[]", "> []"), Triple(Format.QUOTE, ">[]", "[]"),
        )) assertEquals("$kind of $before", after, press(kind, before))
        for (kind in Format.entries) for ((s, e) in listOf(-5 to 99, 99 to -5, 3 to 1)) {
            val c = format("abc", s, e, kind)
            assertTrue(c.from in 0..c.to && c.to <= 3 && c.start in 0..c.end)
        }
    }
}
