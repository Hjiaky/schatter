package de.schatter.android.ui.server

import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.ExperimentalLayoutApi
import androidx.compose.foundation.layout.FlowRow
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.padding
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableLongStateOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.platform.LocalDensity
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.semantics.heading
import androidx.compose.ui.semantics.selected
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.unit.Dp
import de.schatter.android.AppState
import de.schatter.android.core.Core
import de.schatter.android.core.Server
import de.schatter.android.ui.Words
import de.schatter.android.ui.app
import de.schatter.android.ui.parts.Button
import de.schatter.android.ui.parts.Label
import de.schatter.android.ui.parts.Say
import de.schatter.android.ui.parts.press
import de.schatter.android.ui.t
import de.schatter.android.ui.theme.*
import kotlinx.coroutines.delay
import kotlinx.coroutines.launch
import kotlinx.serialization.json.JsonObjectBuilder
import kotlinx.serialization.json.JsonPrimitive
import kotlinx.serialization.json.putJsonArray
import java.text.DateFormat
import java.util.Date

// What the pages of moderation share: how a stranger's words are shown, how something is asked for
// and done, and the few controls the shared parts do not have.

/**
 * What someone wrote or a server says, on one line and at most [max] characters long, without the
 * signs that turn text around: it stands inside a sentence, which it must not rewrite. What is
 * written from right to left stays that way, by itself.
 */
internal fun plain(text: String, max: Int): String {
    // Cut first, so that no more than that is looked at.
    val short = StringBuilder()
    var seen = 0
    var rtl = false
    var at = 0
    while (at < text.length && seen <= max) {
        val c = text.codePointAt(at)
        at += Character.charCount(c)
        if (c in 0x202A..0x202E || c in 0x2066..0x2069) continue
        val kept = if (Character.isISOControl(c) || c == 0x2028 || c == 0x2029) ' '.code else c
        val way = Character.getDirectionality(c)
        if (way == Character.DIRECTIONALITY_RIGHT_TO_LEFT || way == Character.DIRECTIONALITY_RIGHT_TO_LEFT_ARABIC) rtl = true
        if (seen == max) { short.append('…'); break }
        short.appendCodePoint(kept)
        seen++
    }
    val line = short.toString().trim()
    return if (rtl) "\u2068$line\u2069" else line
}

/** What to call someone in a sentence. */
internal fun called(server: Server, user: String): String = plain(server.nameOf(user), 64)

/** A date and a time, as the web client writes them (`formatFull`); one no calendar has is not shown. */
internal fun fullTime(ms: Long): String =
    if (ms !in 0..253_402_300_799_000) "–" else DateFormat.getDateTimeInstance(DateFormat.MEDIUM, DateFormat.MEDIUM, Words.locale).format(Date(ms))

internal fun fullDate(ms: Long): String =
    if (ms !in 0..253_402_300_799_000) "–" else DateFormat.getDateInstance(DateFormat.MEDIUM, Words.locale).format(Date(ms))

/** How far a question to the server has come. */
internal enum class Loading { NOTHING_YET, WAITING, DONE, FAILED }

/** Asks for the names of people who are no members (any more), each once. */
internal class Names(private val core: Core, private val server: String) {
    private val asked = HashSet<String>()

    fun want(users: List<String?>) {
        val known = core.server(server) ?: return
        val new = users.filterNotNull().distinct()
            .filter { it.length == 64 && it !in known.members && it !in known.former && it !in asked }
            // Two people an entry of a page; a server that makes up more is not asked about them.
            .take(200).takeIf { asked.size < 10_000 }.orEmpty()
        asked += new
        // The server answers at most 50 a request.
        for (some in new.chunked(50)) core.ask(server, "members_get") { putJsonArray("ids") { some.forEach { add(JsonPrimitive(it)) } } }
    }
}

/** Does what a moderator does; what the server said against it goes by as a remark. Whether it was done. */
internal suspend fun AppState.did(server: String, k: String, fields: JsonObjectBuilder.() -> Unit): Boolean {
    val wrong = core.act(server, k, fields) ?: return true
    nav.remark = plain(wrong.ifEmpty { "core.conn.noResponse" }, 300)
    return false
}

/** A button that does something at the server, and waits for its answer before it does it again. */
@Composable
internal fun Doing(text: String, modifier: Modifier = Modifier, run: suspend () -> Unit) {
    val scope = app.scope
    var busy by remember { mutableStateOf(false) }
    Button(text, {
        busy = true
        scope.launch { try { run() } finally { busy = false } }
    }, modifier, enabled = !busy)
}

/** The time, which moves on when one of [ends] has come: so a timeout goes from the screen when it is over. */
@Composable
internal fun nowUntil(ends: List<Long>): Long {
    var now by remember { mutableLongStateOf(System.currentTimeMillis()) }
    LaunchedEffect(ends) {
        now = System.currentTimeMillis()
        while (true) {
            val next = ends.filter { it > now }.minOrNull() ?: break
            delay((next - now).coerceIn(200, 60_000))
            now = System.currentTimeMillis()
        }
    }
    return now
}

@Composable
internal fun Hint(text: String, modifier: Modifier = Modifier) = Say(text, modifier.padding(vertical = S2), Small, look.text3)

@Composable
internal fun Heading(text: String, above: Dp = S5) =
    Say(text, Modifier.padding(top = above, bottom = S1).semantics { heading() }, SmallStrong, look.text2)

/** Nothing came: says so, and asks again when pressed. */
@Composable
internal fun Failed(again: () -> Unit) = Column(Modifier.fillMaxWidth().padding(vertical = S2), Arrangement.spacedBy(S3)) {
    Say(t("core.conn.noResponse"), color = look.text2)
    Button(t("sidebar.conn.tryAgain"), again)
}

/** Someone or something, and a button that is about them: beside it, or below where the letters are large. */
@Composable
internal fun WithButton(what: @Composable (Modifier) -> Unit, button: @Composable (Modifier) -> Unit) {
    if (LocalDensity.current.fontScale > 1.2f) {
        Column(Modifier.fillMaxWidth().padding(vertical = S2), Arrangement.spacedBy(S2)) {
            what(Modifier.fillMaxWidth())
            button(Modifier.fillMaxWidth())
        }
    } else {
        Row(Modifier.fillMaxWidth().padding(vertical = S1), Arrangement.spacedBy(S3), Alignment.CenterVertically) {
            what(Modifier.weight(1f))
            button(Modifier)
        }
    }
}

/** One of several, too many or too long for [de.schatter.android.ui.parts.Segments]. */
@OptIn(ExperimentalLayoutApi::class)
@Composable
internal fun <T> Choices(label: String, options: List<Pair<T, String>>, chosen: T, onChoose: (T) -> Unit) = Column(verticalArrangement = Arrangement.spacedBy(S2)) {
    Label(label)
    FlowRow(horizontalArrangement = Arrangement.spacedBy(S2), verticalArrangement = Arrangement.spacedBy(S2)) {
        for ((value, text) in options) {
            val on = value == chosen
            Box(
                Modifier.press({ onChoose(value) }, ground = if (on) look.chipOn else look.fill, role = Role.RadioButton)
                    .semantics { selected = on }.heightIn(min = Touch).padding(horizontal = S3),
                Alignment.Center,
            ) { Say(text, style = if (on) SmallStrong else Small, color = if (on) look.text else look.text2) }
        }
    }
}

/** Something that can be done, and what will happen then. */
@Composable
internal fun Deed(text: String, what: String, danger: Boolean, onClick: () -> Unit) = Column(
    Modifier.fillMaxWidth().press(onClick, radius = Radius, ground = look.fill).heightIn(min = Touch).padding(horizontal = S4, vertical = S3),
    Arrangement.spacedBy(S1),
) {
    Say(text, style = BodyStrong, color = if (danger) look.danger else look.text)
    Say(what, style = Small, color = look.text2)
}
