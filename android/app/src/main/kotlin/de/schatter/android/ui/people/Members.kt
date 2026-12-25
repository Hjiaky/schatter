package de.schatter.android.ui.people

import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.navigationBarsPadding
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.statusBarsPadding
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.items
import androidx.compose.runtime.Composable
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.unit.dp
import de.schatter.android.core.Server
import de.schatter.android.ui.Place
import de.schatter.android.ui.app
import de.schatter.android.ui.parts.Avatar
import de.schatter.android.ui.parts.Say
import de.schatter.android.ui.parts.press
import de.schatter.android.ui.theme.*

/** Who is here (client/src/components/Members.svelte). NOT FINISHED (package "people"). */
@Composable
fun MemberList(server: Server) {
    val app = app
    val people = server.members.values.sortedWith(compareByDescending<de.schatter.android.core.Member> { it.online }.thenBy { it.name.lowercase() })
    LazyColumn(Modifier.fillMaxSize().statusBarsPadding().navigationBarsPadding().padding(S2)) {
        items(people, key = { it.id }) { m ->
            Row(
                Modifier.fillMaxWidth().press({ app.nav.up(Place.Person(server.address, m.id)) }).heightIn(min = HRow).padding(horizontal = S2),
                Arrangement.spacedBy(S3), Alignment.CenterVertically,
            ) {
                Avatar(server, m.id, 32.dp, dim = !m.online)
                Say(m.name, color = if (m.online) look.text else look.text3, lines = 1)
            }
        }
    }
}
