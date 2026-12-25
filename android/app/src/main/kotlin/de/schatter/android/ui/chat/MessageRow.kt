package de.schatter.android.ui.chat

import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.width
import androidx.compose.runtime.Composable
import androidx.compose.ui.Modifier
import androidx.compose.ui.unit.dp
import de.schatter.android.core.Message
import de.schatter.android.core.Server
import de.schatter.android.ui.Place
import de.schatter.android.ui.app
import de.schatter.android.ui.parts.Avatar
import de.schatter.android.ui.parts.Say
import de.schatter.android.ui.parts.press
import de.schatter.android.ui.theme.*
import java.text.DateFormat
import java.util.Date

/** One message; [first] of its author's in a run, which has their picture and name. NOT FINISHED (package "message row"). */
@Composable
fun MessageRow(server: Server, message: Message, first: Boolean) {
    val app = app
    Row(
        Modifier.fillMaxWidth().press({}, radius = 0.dp, onLong = { app.nav.up(Place.MessageMenu(server.address, message)) })
            .padding(horizontal = S4).padding(top = if (first) S4 else 2.dp, bottom = 2.dp),
        Arrangement.spacedBy(S3),
    ) {
        Box(Modifier.width(36.dp)) { if (first) Avatar(server, message.author, 36.dp) }
        Column(Modifier.weight(1f)) {
            if (first) Row(horizontalArrangement = Arrangement.spacedBy(S2)) {
                Say(server.nameOf(message.author), style = BodyStrong, lines = 1)
                Say(DateFormat.getTimeInstance(DateFormat.SHORT).format(Date(message.at)), style = Small, color = look.text3)
            }
            RichText(server, message.blocks)
        }
    }
}
