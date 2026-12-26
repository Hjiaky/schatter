package de.schatter.android.ui.people

import androidx.compose.animation.core.animateFloatAsState
import androidx.compose.animation.core.tween
import androidx.compose.foundation.background
import androidx.compose.foundation.border
import androidx.compose.foundation.gestures.detectTapGestures
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.BoxScope
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.WindowInsets
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.offset
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.statusBars
import androidx.compose.foundation.layout.widthIn
import androidx.compose.foundation.layout.windowInsetsPadding
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.foundation.text.KeyboardActions
import androidx.compose.foundation.text.KeyboardOptions
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.key
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.alpha
import androidx.compose.ui.draw.clip
import androidx.compose.ui.draw.shadow
import androidx.compose.ui.focus.FocusRequester
import androidx.compose.ui.focus.focusRequester
import androidx.compose.ui.input.pointer.pointerInput
import androidx.compose.ui.semantics.LiveRegionMode
import androidx.compose.ui.semantics.liveRegion
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.input.ImeAction
import androidx.compose.ui.text.input.KeyboardCapitalization
import androidx.compose.ui.unit.dp
import androidx.lifecycle.compose.collectAsStateWithLifecycle
import de.schatter.android.AppState
import de.schatter.android.core.Server
import de.schatter.android.core.ServerFrame
import de.schatter.android.core.text
import de.schatter.android.ui.Place
import de.schatter.android.ui.app
import de.schatter.android.ui.parts.Avatar
import de.schatter.android.ui.parts.Button
import de.schatter.android.ui.parts.Field
import de.schatter.android.ui.parts.IconButton
import de.schatter.android.ui.parts.Kind
import de.schatter.android.ui.parts.Say
import de.schatter.android.ui.parts.Sheet
import de.schatter.android.ui.parts.SheetBody
import de.schatter.android.ui.parts.press
import de.schatter.android.ui.said
import de.schatter.android.ui.t
import de.schatter.android.ui.theme.*
import kotlinx.coroutines.launch

/** Characters of the line a poke carries (`MAX_POKE_TEXT` in core/src/wire.rs). */
const val MAX_POKE = 100

/** Notes kept for one server, and how many are on the screen at once: a phone has room for no more. */
private const val KEPT = 4
private const val SHOWN = 2
/** Pokes remembered so that one that comes twice is shown once. */
private const val SEEN = 200

private fun cut(text: String, most: Int): String =
    if (text.codePointCount(0, text.length) <= most) text else text.substring(0, text.offsetByCodePoints(0, most))

/** The line as it is sent: trimmed and cut; null if something in it breaks the line or turns the text around. */
fun pokeLine(text: String): String? = cut(text.trim(), MAX_POKE).takeIf { line ->
    line.none { it.isISOControl() || it in '\u202A'..'\u202E' || it in '\u2066'..'\u2069' || it == '\u2028' || it == '\u2029' }
}

/** Someone asks for one's attention: a poke that came and was not put away yet. */
data class PokeNote(val server: String, val id: String, val from: String, val text: String)

/**
 * The pokes that came, of every server, the newest first (`onPoke` in
 * client/src/lib/server.svelte.ts). The core has checked who signed them and what they say. One
 * note for each person, few for each server: whoever pokes a hundred times fills no screen.
 */
class Pokes(private val app: AppState) {
    var notes: List<PokeNote> by mutableStateOf(emptyList())
        private set
    private val seen = LinkedHashSet<Pair<String, String>>()

    init { app.scope.launch { app.core.frames.collect(::take) } }

    private fun take(news: ServerFrame) {
        if (news.t != "poke") return
        val f = news.frame
        val note = PokeNote(news.server, f.text("id") ?: return, f.text("from") ?: return, pokeLine(f.text("text") ?: "") ?: return)
        if (app.core.server(note.server)?.blocked?.contains(note.from) == true) return
        if (!seen.add(note.server to note.id)) return
        if (seen.size > SEEN) seen.remove(seen.first())
        val others = notes.filterNot { it.server == note.server && it.from == note.from }
        val (here, elsewhere) = (listOf(note) + others).partition { it.server == note.server }
        notes = here.take(KEPT) + elsewhere
    }

    fun dismiss(note: PokeNote) { notes = notes.filterNot { it.server == note.server && it.id == note.id } }

    /** Pokes [user], and says whether it reached them. [line] is one of [pokeLine]. */
    fun send(server: String, user: String, line: String) {
        app.scope.launch {
            val wrong = app.core.poke(server, user, line)
            val name = app.core.server(server)?.nameOf(user) ?: return@launch
            app.nav.remark = if (wrong == null) t("people.poke.sent", "name" to name) else t("people.poke.failed", "name" to name, "reason" to said(wrong))
        }
    }
}

/** Poking someone: a line that may stay empty, and the button. */
@Composable
fun BoxScope.PokeSheet(server: String, user: String) {
    val app = app
    val servers by app.core.servers.collectAsStateWithLifecycle()
    val name = servers.firstOrNull { it.address == server }?.nameOf(user) ?: ""
    var text by rememberSaveable { mutableStateOf("") }
    val line = pokeLine(text)
    fun send() {
        app.nav.down()
        app.pokes.send(server, user, line ?: return)
    }
    val focus = remember { FocusRequester() }
    LaunchedEffect(Unit) { focus.requestFocus() }
    Sheet(app.nav::down, t("android.poke.title", "name" to name)) {
        SheetBody {
            Column(verticalArrangement = Arrangement.spacedBy(S2)) {
                Field(
                    text, { text = cut(it, MAX_POKE) }, Modifier.focusRequester(focus), placeholder = t("people.poke.placeholder"),
                    keyboard = KeyboardOptions(capitalization = KeyboardCapitalization.Sentences, imeAction = ImeAction.Send),
                    actions = KeyboardActions(onSend = { if (line != null) send() }),
                )
                if (line == null) Say(t("people.poke.badText"), style = Small, color = look.danger)
                else Say("${text.codePointCount(0, text.length)} / $MAX_POKE", Modifier.align(Alignment.End), Small, look.text3)
            }
            Button(t("people.poke.send"), ::send, Modifier.fillMaxWidth(), Kind.PRIMARY, enabled = line != null)
        }
    }
}

/**
 * The pokes that came, over whatever is on the screen (client/src/components/Pokes.svelte): below
 * the bar, so that the way back stays free, and a remark has its place above them.
 */
@Composable
fun BoxScope.PokeNotes() {
    val pokes = app.pokes
    if (pokes.notes.isEmpty()) return
    val servers by app.core.servers.collectAsStateWithLifecycle()
    val shown = pokes.notes.mapNotNull { note ->
        servers.firstOrNull { it.address == note.server && note.from !in it.blocked }?.let { it to note }
    }.take(SHOWN)
    Column(
        Modifier.align(Alignment.TopCenter).windowInsetsPadding(WindowInsets.statusBars).padding(top = HBar + S2).padding(horizontal = S4)
            .widthIn(max = 420.dp).fillMaxWidth(),
        Arrangement.spacedBy(S2),
    ) {
        for ((server, note) in shown) key(note.server, note.id) { Note(server, note, several = servers.size > 1) }
    }
}

@Composable
private fun Note(server: Server, note: PokeNote, several: Boolean) {
    val app = app
    val name = server.nameOf(note.from)
    val rights = server.rights(note.from)
    var here by remember { mutableStateOf(false) }
    LaunchedEffect(Unit) { here = true }
    val shown by animateFloatAsState(if (here) 1f else 0f, tween(if (LocalCalm.current) 0 else DUR), label = "poke")
    val shape = RoundedCornerShape(Radius)
    Column(
        Modifier.fillMaxWidth().offset(y = (-4).dp * (1 - shown)).alpha(shown)
            .shadow(S2, shape).clip(shape).background(look.surface).border(1.dp, look.ring, shape)
            // A press between the buttons is not one on what lies below.
            .pointerInput(Unit) { detectTapGestures { } }
            .padding(start = S3, top = S2, bottom = S3, end = S1),
        Arrangement.spacedBy(S2),
    ) {
        Row(horizontalArrangement = Arrangement.spacedBy(S3), verticalAlignment = Alignment.CenterVertically) {
            Box(Modifier.press({ app.nav.up(Place.Person(note.server, note.from)) }, radius = Touch / 2, label = t("people.card.label", "name" to name)).padding(S1)) {
                Avatar(server, note.from, 36.dp)
            }
            Column(Modifier.weight(1f).semantics(mergeDescendants = true) { liveRegion = LiveRegionMode.Assertive }) {
                Say(
                    if (several) t("people.poke.titleOn", "name" to name, "server" to server.name) else t("people.poke.titleHere", "name" to name),
                    style = BodyStrong, lines = 2,
                )
                // As it was written: nothing in it is read as markup.
                if (note.text.isNotEmpty()) Say(note.text, color = look.text2, lines = 4)
            }
            IconButton("x", t("sidebar.dismiss"), { app.pokes.dismiss(note) })
        }
        if (rights.poke || rights.message) Beside(Modifier.padding(end = S2)) {
            if (rights.poke) Button(t("android.poke.back"), {
                app.pokes.dismiss(note)
                app.pokes.send(note.server, note.from, "")
            })
            if (rights.message) Button(t("people.message"), {
                app.pokes.dismiss(note)
                app.openDm(note.server, note.from)
            })
        }
    }
}
