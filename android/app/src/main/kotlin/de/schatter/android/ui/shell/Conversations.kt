package de.schatter.android.ui.shell

import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.items
import androidx.compose.runtime.Composable
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.unit.dp
import de.schatter.android.core.Dm
import de.schatter.android.core.Server
import de.schatter.android.ui.app
import de.schatter.android.ui.parts.Avatar
import de.schatter.android.ui.parts.Count
import de.schatter.android.ui.parts.Dot
import de.schatter.android.ui.parts.Say
import de.schatter.android.ui.parts.press
import de.schatter.android.ui.t
import de.schatter.android.ui.theme.*

/** Put away for as long as nothing was written in it since. */
private fun archived(d: Dm) = d.archived != null && d.lastSeq <= d.archived

/** The conversations of every server. Stands in for the one of package "conversations". */
@Composable
fun Conversations(servers: List<Server>) {
    val app = app
    val all = servers.flatMap { s -> s.dms.distinctBy { it.channel }.filterNot(::archived).sortedByDescending { it.lastSeq }.map { s to it } }
    if (all.isEmpty()) return Say(t("sidebar.dm.none"), Modifier.padding(S4), Small, look.text2)
    LazyColumn(Modifier.fillMaxSize().padding(horizontal = S2)) {
        items(all, key = { (s, d) -> s.address + d.channel }) { (s, d) ->
            val on = s.address == app.nav.server && app.channelOf(s) == d.channel
            Row(
                Modifier.fillMaxWidth().press({ app.open(s.address, d.channel) }, ground = if (on) look.fill else Color.Transparent).heightIn(min = HRow).padding(horizontal = S2),
                Arrangement.spacedBy(S3), Alignment.CenterVertically,
            ) {
                Avatar(s, d.peer, 28.dp)
                Say(s.nameOf(d.peer), Modifier.weight(1f), color = if (on || s.unread(d)) look.text else look.text2, lines = 1)
                val n = s.dmMentions[d.channel] ?: 0
                if (n > 0) Count(n) else if (s.unread(d)) Dot()
            }
        }
    }
}
