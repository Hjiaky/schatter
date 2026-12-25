package de.schatter.android.ui.shell

import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.BoxScope
import androidx.compose.foundation.layout.PaddingValues
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.items
import androidx.compose.foundation.text.KeyboardActions
import androidx.compose.foundation.text.KeyboardOptions
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.semantics.heading
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.input.ImeAction
import androidx.compose.ui.unit.dp
import androidx.lifecycle.compose.collectAsStateWithLifecycle
import de.schatter.android.core.Member
import de.schatter.android.core.Server
import de.schatter.android.core.mayWriteTo
import de.schatter.android.ui.Place
import de.schatter.android.ui.Words
import de.schatter.android.ui.app
import de.schatter.android.ui.parts.Avatar
import de.schatter.android.ui.parts.Field
import de.schatter.android.ui.parts.IconButton
import de.schatter.android.ui.parts.Say
import de.schatter.android.ui.parts.Sheet
import de.schatter.android.ui.parts.press
import de.schatter.android.ui.t
import de.schatter.android.ui.theme.*
import java.text.Collator

/** Whether a conversation can be begun on a server: a guest only answers. */
internal fun canBegin(s: Server) = s.ready && s.has("dm") && !s.isGuest

/** The plus beside the title of the conversations; nothing where none can be begun. */
@Composable
fun NewDmButton(servers: List<Server>) {
    val nav = app.nav
    if (servers.any(::canBegin)) IconButton("plus", t("sidebar.dm.new"), { nav.up(Place.NewDm) })
}

/** Everyone on a server one can write to, online first, then by name. */
@Composable
private fun people(s: Server): List<Member> = remember(s.members, s.dms, s.me, s.info, Words.language) {
    val byName = Collator.getInstance(Words.locale)
    s.members.values.filter { !it.gone && it.id != s.me?.id && s.mayWriteTo(it.id) }
        .map { it to byName.getCollationKey(it.name) }
        .sortedWith(compareByDescending<Pair<Member, java.text.CollationKey>> { it.first.online }.thenBy { it.second })
        .map { it.first }
}

/**
 * Whom to write to, over every server that has direct messages (client/src/components/NewDm.svelte).
 * The keyboard waits until the field is pressed: until then it would lie over the people.
 */
@Composable
fun BoxScope.NewDmSheet() {
    val app = app
    val all by app.core.servers.collectAsStateWithLifecycle()
    var query by remember { mutableStateOf("") }
    val servers = all.filter { it.ready && it.has("dm") }
    val asked = query.trim()
    val groups = servers.map { s -> s to people(s).filter { it.name.contains(asked, ignoreCase = true) } }.filter { it.second.isNotEmpty() }
    fun write(s: Server, m: Member) {
        app.nav.down()
        app.openDm(s.address, m.id)
    }
    Sheet(app.nav::down, t("sidebar.dm.new")) {
        Field(
            query, { query = it.take(64) }, Modifier.padding(horizontal = S5).padding(bottom = S3), placeholder = t("sidebar.dm.search"),
            // The keyboard's own button takes the first of what is left.
            keyboard = KeyboardOptions(autoCorrectEnabled = false, imeAction = ImeAction.Go),
            actions = KeyboardActions(onGo = { groups.firstOrNull()?.let { (s, m) -> write(s, m.first()) } }),
        )
        val names = groups.associate { (s, _) -> s.address to namesakes(s) }
        // As tall as it goes, however few are left: the field stays where it is while one types.
        LazyColumn(Modifier.weight(1f).fillMaxWidth(), contentPadding = PaddingValues(start = S3, end = S3, bottom = S4)) {
            if (groups.isEmpty()) item { Say(t("sidebar.dm.nobody"), Modifier.padding(S3), color = look.text2) }
            for ((s, members) in groups) {
                if (servers.size > 1) item(s.address) {
                    Say(s.name, Modifier.padding(start = S3, end = S3, top = S3, bottom = S1).semantics { heading() }, SmallStrong, look.text2, lines = 1)
                }
                items(members, key = { "${it.id} ${s.address}" }) { m ->
                    Row(
                        Modifier.fillMaxWidth().press({ write(s, m) }).heightIn(min = 48.dp).padding(horizontal = S3),
                        Arrangement.spacedBy(S3), Alignment.CenterVertically,
                    ) {
                        Avatar(s, m.id, 32.dp, dim = !m.online, faces = faces())
                        Name(s, m.id, m.id in names.getValue(s.address), color = if (m.online) look.text else look.text3)
                    }
                }
            }
            if (groups.isNotEmpty()) item("notice") { DmNotice(Modifier.padding(S3)) }
        }
    }
}
