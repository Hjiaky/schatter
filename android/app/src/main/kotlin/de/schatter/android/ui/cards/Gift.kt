package de.schatter.android.ui.cards

import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.BoxScope
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.widthIn
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.items
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableIntStateOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.semantics.LiveRegionMode
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.liveRegion
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.style.TextAlign
import androidx.compose.ui.unit.dp
import androidx.lifecycle.compose.collectAsStateWithLifecycle
import de.schatter.android.core.Server
import de.schatter.android.core.canSwitchCases
import de.schatter.android.core.casesOn
import de.schatter.android.ui.app
import de.schatter.android.ui.parts.Avatar
import de.schatter.android.ui.parts.Button
import de.schatter.android.ui.parts.Field
import de.schatter.android.ui.parts.IconButton
import de.schatter.android.ui.parts.Kind
import de.schatter.android.ui.parts.Label
import de.schatter.android.ui.parts.Say
import de.schatter.android.ui.parts.Sheet
import de.schatter.android.ui.parts.SheetBody
import de.schatter.android.ui.parts.press
import de.schatter.android.ui.said
import de.schatter.android.ui.t
import de.schatter.android.ui.theme.*
import de.schatter.android.ui.tn
import kotlinx.coroutines.launch

/**
 * The owner gives a member cases (client/src/components/GiftCases.svelte): to [user], or without
 * one to whoever is chosen first. Whether they may is the server's to say; this only asks, and
 * shows what the server answered where it refused.
 */
@Composable
fun BoxScope.GiftCasesSheet(server: String, user: String?) {
    val app = app
    val servers by app.core.servers.collectAsStateWithLifecycle()
    val s = servers.firstOrNull { it.address == server } ?: return
    var to by rememberSaveable { mutableStateOf(user) }
    val person = to?.takeIf { it in s.members }
    Sheet(app.nav::down, if (person == null) t("cases.gift.choose") else t("cases.gift.giveNone")) {
        if (person == null) People(s) { to = it }
        else SheetBody { Give(s, person, if (user == null) ({ to = null }) else null) }
    }
}

/** Whoever cases can be given to, by name. */
@Composable
private fun People(server: Server, onPick: (String) -> Unit) {
    var search by rememberSaveable { mutableStateOf("") }
    val people = remember(server.members, search) {
        server.members.values.filter { !it.gone && it.name.contains(search.trim(), ignoreCase = true) }.sortedWith(compareBy(String.CASE_INSENSITIVE_ORDER) { it.name })
    }
    Column(Modifier.padding(horizontal = S5)) { Field(search, { search = it }, placeholder = t("cases.gift.to")) }
    LazyColumn(Modifier.fillMaxWidth().heightIn(max = 420.dp).padding(vertical = S3)) {
        items(people, key = { it.id }) { m ->
            Row(
                Modifier.fillMaxWidth().padding(horizontal = S3).press({ onPick(m.id) }).heightIn(min = Touch + S2).padding(horizontal = S3),
                Arrangement.spacedBy(S3), Alignment.CenterVertically,
            ) {
                Avatar(server, m.id, 32.dp)
                Say(m.name, Modifier.weight(1f), lines = 1)
            }
        }
    }
}

@Composable
private fun Give(server: Server, user: String, onOther: (() -> Unit)?) {
    val core = app.core
    val scope = rememberCoroutineScope()
    /** Cases one action gives at most, as the server says; ten where it says nothing. */
    val most = server.info?.limits?.caseGift?.takeIf { it > 0 } ?: 10
    var chosen by rememberSaveable { mutableIntStateOf(1) }
    val n = chosen.coerceIn(1, most)
    var asking by remember { mutableStateOf(false) }
    /** What came of it: how many were given, or what the server said instead. */
    var given by remember { mutableStateOf<Int?>(null) }
    var refused by remember { mutableStateOf<String?>(null) }

    Row(Modifier.fillMaxWidth(), Arrangement.spacedBy(S3), Alignment.CenterVertically) {
        Avatar(server, user, 32.dp)
        Say(server.nameOf(user), Modifier.weight(1f), BodyStrong, lines = 1)
        if (onOther != null) IconButton("pencil", t("cases.gift.choose"), onOther)
    }
    val label = t("cases.gift.count", "most" to most)
    Row(Modifier.fillMaxWidth(), Arrangement.spacedBy(S2), Alignment.CenterVertically) {
        Label(label, Modifier.weight(1f))
        IconButton("minus", t("android.cases.fewer"), { chosen = n - 1 }, enabled = n > 1)
        Say(n.toString(), Modifier.widthIn(min = 24.dp).semantics { contentDescription = "$label: $n"; liveRegion = LiveRegionMode.Polite }, BodyStrong, align = TextAlign.Center)
        IconButton("plus", t("android.cases.more"), { chosen = n + 1 }, enabled = n < most)
    }
    Button(
        tn("cases.gift.give", n),
        {
            asking = true; given = null; refused = null
            scope.launch {
                refused = core.cases.gift(server.address, user, n)
                if (refused == null) given = n
                asking = false
            }
        },
        Modifier.fillMaxWidth(), Kind.PRIMARY, enabled = !asking && server.ready && server.canSwitchCases && server.casesOn,
    )
    val told = given
    val wrong = refused
    val live = Modifier.semantics { liveRegion = LiveRegionMode.Polite }
    when {
        !server.casesOn -> Say(t("cases.gift.off"), live, Small, look.text2)
        // What a server says instead may be as long as it likes.
        wrong != null -> Say(said(wrong), live, Small, look.danger, lines = 6)
        told != null -> Say(tn("cases.gift.given", told, "name" to server.nameOf(user)), live, Small, look.text2)
        else -> Say(t("cases.gift.note"), style = Small, color = look.text2)
    }
}
