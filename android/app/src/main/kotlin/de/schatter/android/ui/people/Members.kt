package de.schatter.android.ui.people

import android.content.Context
import androidx.compose.foundation.background
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.PaddingValues
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.imePadding
import androidx.compose.foundation.layout.navigationBarsPadding
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.statusBarsPadding
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.LazyListScope
import androidx.compose.foundation.lazy.items
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.produceState
import androidx.compose.runtime.remember
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.draw.rotate
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.semantics.collapse
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.expand
import androidx.compose.ui.semantics.heading
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.unit.dp
import de.schatter.android.core.Role
import de.schatter.android.core.Server
import de.schatter.android.ui.Place
import de.schatter.android.ui.Words
import de.schatter.android.ui.app
import de.schatter.android.ui.parts.Avatar
import de.schatter.android.ui.parts.Field
import de.schatter.android.ui.parts.Icon
import de.schatter.android.ui.parts.Label
import de.schatter.android.ui.parts.Say
import de.schatter.android.ui.parts.press
import de.schatter.android.ui.t
import de.schatter.android.ui.theme.*
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.withContext

/** From this many on the list can be searched. */
private const val MANY = 30
/** Up to this many are sorted where they are drawn; more would cost a frame. */
private const val FEW = 300
/** Groups shown beside a name; the card has them all. */
private const val SWATCHES = 4

private const val GUESTS_OPEN = "guestsOpen"

/** Who is here (client/src/components/Members.svelte). A press opens someone's card. */
@Composable
fun MemberList(server: Server) {
    val roster = rosterFor(server) ?: return
    var text by rememberSaveable(server.address) { mutableStateOf("") }
    val prefs = app.context.let { remember(it) { it.getSharedPreferences("schatter", Context.MODE_PRIVATE) } }
    var guests by remember { mutableStateOf(prefs.getBoolean(GUESTS_OPEN, false)) }
    val many = roster.size > MANY
    val found = remember(roster, text, many) { if (many && text.isNotBlank()) roster.find(text) else null }

    Column(Modifier.fillMaxSize().statusBarsPadding().imePadding()) {
        if (many) Field(text, { text = it.take(64) }, Modifier.padding(start = S3, end = S3, top = S3), placeholder = t("sidebar.dm.search"))
        LazyColumn(Modifier.weight(1f).navigationBarsPadding(), contentPadding = PaddingValues(S2)) {
            if (found != null) {
                if (found.isEmpty()) item("nobody") { Say(t("sidebar.dm.nobody"), Modifier.padding(S2), color = look.text3) }
                people(server, found)
            } else {
                section(server, "people.group.online", roster.online)
                section(server, "people.group.offline", roster.offline)
                if (roster.guests.isNotEmpty()) {
                    item("guests", "head") {
                        GuestsHead(roster.guests.size, guests) {
                            guests = !guests
                            prefs.edit().putBoolean(GUESTS_OPEN, guests).apply()
                        }
                    }
                    if (guests) people(server, roster.guests)
                }
            }
        }
    }
}

/** The list for [server], sorted away from the screen where there are many; null until it is there. */
@Composable
private fun rosterFor(server: Server): Roster? {
    val locale = Words.locale
    val few = server.members.size <= FEW
    fun make() = rosterOf(server.members.values, server.former, server.groups, server.hasRegular, locale)
    val now = remember(server.members, server.former, server.groups, server.info, locale) { if (few) make() else null }
    // What was there stays until the new one is: a list that blinks at every arrival cannot be read.
    val later by produceState<Pair<String, Roster>?>(null, server.members, server.former, server.groups, server.info, locale) {
        if (!few) value = withContext(Dispatchers.Default) { server.address to make() }
    }
    return now ?: later?.takeIf { it.first == server.address }?.second
}

private fun LazyListScope.section(server: Server, title: String, list: List<Listed>) {
    if (list.isEmpty()) return
    item(title, "head") {
        Label("${t(title)} — ${list.size}", Modifier.padding(start = S2, top = S4, bottom = S2).semantics { heading() })
    }
    people(server, list)
}

private fun LazyListScope.people(server: Server, list: List<Listed>) =
    items(list, { it.member.id }, { "person" }) { PersonRow(server, it) }

@Composable
private fun GuestsHead(count: Int, open: Boolean, toggle: () -> Unit) = Row(
    Modifier.padding(top = S4).fillMaxWidth().press(toggle).folds(open, toggle).heightIn(min = Touch).padding(horizontal = S2),
    Arrangement.spacedBy(S2), Alignment.CenterVertically,
) {
    Label("${t("people.group.guests")} — $count", Modifier.weight(1f))
    Icon("chevron", Modifier.rotate(if (open) 180f else 0f), 16.dp, look.text3)
}

/** Says to a screen reader that this opens and closes what is under it, and whether it is open. */
internal fun Modifier.folds(open: Boolean, toggle: () -> Unit) = semantics {
    if (open) collapse { toggle(); true } else expand { toggle(); true }
}

@Composable
private fun PersonRow(server: Server, listed: Listed) {
    val nav = app.nav
    val m = listed.member
    Row(
        Modifier.fillMaxWidth().press({ nav.up(Place.Person(server.address, m.id)) }).heightIn(min = HRow).padding(horizontal = S2, vertical = S1),
        Arrangement.spacedBy(S2), Alignment.CenterVertically,
    ) {
        Avatar(server, m.id, 32.dp, Modifier.padding(end = S1), dim = !m.online)
        Column(Modifier.weight(1f)) {
            Row(horizontalArrangement = Arrangement.spacedBy(S2), verticalAlignment = Alignment.CenterVertically) {
                Row(Modifier.weight(1f), Arrangement.spacedBy(S2), Alignment.CenterVertically) {
                    Say(m.name, Modifier.weight(1f, fill = false), color = if (m.online) look.text2 else look.text3, lines = 1)
                    if (listed.groups.isNotEmpty()) Row(horizontalArrangement = Arrangement.spacedBy(S1)) {
                        for (g in listed.groups.take(SWATCHES)) Swatch(g.color, g.name)
                    }
                }
                server.voice[m.id]?.takeIf { it.channel != null }?.let { v ->
                    val said = statusOf(server, m.id).text
                    Icon(if (v.screen) "screen" else "speaker", Modifier.semantics { contentDescription = said }, 16.dp, look.live)
                }
                if (m.bot) Label(t("people.bot"))
                if ((m.mutedUntil ?: 0) > System.currentTimeMillis()) Label(t("people.timedOut"))
                else if (m.role > Role.REGULAR) Label(t(roleKey(m.role)))
            }
            // Under the name and not beside it, where large type would leave no room for the name.
            if (listed.tag != null) Say(listed.tag, style = Mono, color = look.text3, lines = 1)
        }
    }
}

/** The words for a role. */
internal fun roleKey(role: Role): String = when (role) {
    Role.OWNER -> "people.role.owner"
    Role.ADMIN -> "people.role.admin"
    Role.MOD -> "people.role.mod"
    Role.REGULAR -> "people.role.regular"
    Role.MEMBER, Role.UNKNOWN -> "people.role.member"
}

/** A colour somebody chose. Only `#rrggbb` is one; anything else is shown as none. */
internal fun cssColour(value: String?): Color? =
    value?.takeIf { it.length == 7 && it[0] == '#' }?.drop(1)?.takeIf { hex -> hex.all { it in '0'..'9' || it in 'a'..'f' || it in 'A'..'F' } }
        ?.let { Color(0xFF000000 or it.toLong(16)) }

/** The colour of a group; [name] is said, where it does not stand beside it. */
@Composable
internal fun Swatch(colour: String?, name: String? = null) = Box(
    Modifier.size(10.dp).clip(CircleShape).background(cssColour(colour) ?: look.fillHover)
        .then(if (name != null) Modifier.semantics { contentDescription = name } else Modifier),
)
