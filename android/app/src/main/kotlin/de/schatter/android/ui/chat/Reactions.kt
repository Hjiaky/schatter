package de.schatter.android.ui.chat

import androidx.compose.foundation.horizontalScroll
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.BoxScope
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.items
import androidx.compose.foundation.rememberScrollState
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableIntStateOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.semantics.selected
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.unit.dp
import androidx.lifecycle.compose.collectAsStateWithLifecycle
import de.schatter.android.core.Message
import de.schatter.android.core.ReactionCount
import de.schatter.android.core.flag
import de.schatter.android.core.text
import de.schatter.android.ui.Place
import de.schatter.android.ui.app
import de.schatter.android.ui.parts.Avatar
import de.schatter.android.ui.parts.Button
import de.schatter.android.ui.parts.Say
import de.schatter.android.ui.parts.Sheet
import de.schatter.android.ui.parts.press
import de.schatter.android.ui.t
import de.schatter.android.ui.theme.*
import de.schatter.android.ui.tn
import kotlinx.coroutines.CoroutineStart
import kotlinx.coroutines.launch
import kotlinx.serialization.json.JsonArray
import kotlinx.serialization.json.JsonObject
import kotlinx.serialization.json.JsonPrimitive
import kotlinx.serialization.json.add
import kotlinx.serialization.json.put
import kotlinx.serialization.json.putJsonArray

/** Different emoji on one message, and the longest, as the server allows them. */
private const val EMOJI = 20
private const val EMOJI_LENGTH = 64

/** Who gave which reaction, by emoji: those the core found signed. */
internal typealias Given = Map<String, List<String>>

/** The answer to `reactions_get`, read: each person once for each emoji, in the order of the chips, [shown]. */
internal fun given(items: JsonArray?, shown: List<ReactionCount>): Given {
    val by = LinkedHashMap<String, LinkedHashSet<String>>()
    for (r in shown.take(EMOJI)) by[r.e] = LinkedHashSet()
    for (item in items.orEmpty()) {
        val r = item as? JsonObject ?: continue
        val (user, emoji) = (r.text("user") ?: continue) to (r.text("emoji") ?: continue)
        if (emoji.isEmpty() || emoji.length > EMOJI_LENGTH || (emoji !in by && by.size >= EMOJI)) continue
        by.getOrPut(emoji) { LinkedHashSet() }.add(user)
    }
    return by.filterValues { it.isNotEmpty() }.mapValues { it.value.toList() }
}

/** One given or taken back while one looks. */
internal fun Given.with(user: String, emoji: String, on: Boolean): Given {
    if (emoji.isEmpty() || emoji.length > EMOJI_LENGTH || (emoji !in this && size >= EMOJI)) return this
    val users = this[emoji].orEmpty().filter { it != user } + listOfNotNull(user.takeIf { on })
    return if (users.isEmpty()) this - emoji else this + (emoji to users)
}

/** Who reacted to a message, with name and face, by emoji. Whoever is named signed it. */
@Composable
fun BoxScope.ReactionsSheet(server: String, message: Message) {
    val app = app
    val servers by app.core.servers.collectAsStateWithLifecycle()
    val on = servers.firstOrNull { it.address == server }
    var given by remember { mutableStateOf<Given?>(null) }
    var failed by remember { mutableStateOf(false) }
    var again by remember { mutableIntStateOf(0) }
    var chosen by remember { mutableStateOf<String?>(null) }
    LaunchedEffect(server, message.id, again) {
        failed = false
        val since = mutableListOf<JsonObject>()
        // Heard from before it is asked, so that nothing falls between the answer and what comes after it.
        launch(start = CoroutineStart.UNDISPATCHED) {
            app.core.frames.collect {
                val f = it.frame
                if (it.server != server || it.t != "reaction" || f.text("id") != message.id) return@collect
                val before = given
                if (before == null) since += f else given = before.with(f)
            }
        }
        val answer = app.core.askFor(server, "reactions_get", "reactions", { it.text("id") == message.id }) { put("id", message.id) }
        if (answer == null) {
            failed = true
            return@LaunchedEffect
        }
        val all = since.fold(given(answer["items"] as? JsonArray, message.reactions)) { by, f -> by.with(f) }
        given = all
        // Those who are gone from the server have no name here until it is asked for.
        val known = app.core.server(server)
        val strangers = all.values.flatten().distinct().filter { known?.members?.containsKey(it) == false && it !in known.former }
        for (some in strangers.take(200).chunked(50)) app.core.ask(server, "members_get") { putJsonArray("ids") { some.forEach { add(it) } } }
    }
    Sheet(app.nav::down, t("android.message.reactions")) {
        val all = given
        when {
            on == null -> {}
            failed -> Row(Modifier.fillMaxWidth().padding(horizontal = S5).padding(bottom = S5), Arrangement.spacedBy(S3), Alignment.CenterVertically) {
                Say(t("core.conn.noResponse"), Modifier.weight(1f), color = look.text2)
                Button(t("sidebar.conn.tryNow"), { again++ })
            }
            all == null -> Say(t("chat.loading"), Modifier.padding(horizontal = S5).padding(bottom = S5), color = look.text3)
            all.isEmpty() -> Say(t("android.message.reactionsNone"), Modifier.padding(horizontal = S5).padding(bottom = S5), color = look.text2)
            else -> {
                val emoji = chosen?.takeIf { it in all } ?: all.keys.first()
                Row(Modifier.fillMaxWidth().horizontalScroll(rememberScrollState()).padding(horizontal = S5), Arrangement.spacedBy(S2)) {
                    for ((e, users) in all) Row(
                        Modifier.press(
                            { chosen = e }, radius = Touch / 2, ground = if (e == emoji) look.chipOn else look.fill,
                            label = tn("chat.reactionCount", users.size, "emoji" to e), role = Role.Tab,
                        ).semantics { selected = e == emoji }.heightIn(min = Touch).padding(horizontal = S4),
                        Arrangement.spacedBy(S2), Alignment.CenterVertically,
                    ) {
                        Say(e, lines = 1)
                        Say("${users.size}", style = SmallStrong, color = if (e == emoji) look.text else look.text2, lines = 1)
                    }
                }
                LazyColumn(Modifier.weight(1f, fill = false).fillMaxWidth().padding(vertical = S2)) {
                    items(all.getValue(emoji), key = { it }) { user ->
                        Row(
                            Modifier.fillMaxWidth().padding(horizontal = S3).press({ app.nav.instead(Place.Person(server, user)) })
                                .heightIn(min = 52.dp).padding(horizontal = S3),
                            Arrangement.spacedBy(S3), Alignment.CenterVertically,
                        ) {
                            Avatar(on, user, 32.dp)
                            val name = on.nameOf(user)
                            Say(if (user == on.me?.id) t("people.nameYou", "name" to name) else name, Modifier.weight(1f), lines = 1)
                        }
                    }
                }
            }
        }
        Box(Modifier.padding(bottom = S2))
    }
}

private fun Given.with(frame: JsonObject): Given {
    val (user, emoji) = (frame.text("user") ?: return this) to (frame.text("emoji") ?: return this)
    return with(user, emoji, frame.flag("on"))
}
