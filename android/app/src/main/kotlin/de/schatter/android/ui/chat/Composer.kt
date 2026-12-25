package de.schatter.android.ui.chat

import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import de.schatter.android.core.Server
import de.schatter.android.ui.app
import de.schatter.android.ui.parts.Field
import de.schatter.android.ui.parts.IconButton
import de.schatter.android.ui.t
import de.schatter.android.ui.theme.*

/** Where one writes. NOT FINISHED (package "composer"). */
@Composable
fun Composer(server: Server, channel: String) {
    val app = app
    var text by remember(server.address, channel) { mutableStateOf("") }
    val name = server.channel(channel)?.let { "#${it.name}" } ?: server.dm(channel)?.let { server.nameOf(it.peer) } ?: ""
    Row(Modifier.fillMaxWidth().padding(S2), Arrangement.spacedBy(S1), Alignment.Bottom) {
        Field(text, { text = it }, Modifier.weight(1f), placeholder = t("chat.composer.placeholder", "label" to name), lines = 8)
        IconButton("send", t("chat.send"), {
            if (text.isNotBlank()) { app.core.chat.say(server.address, channel, text.trim()); text = "" }
        }, color = if (text.isBlank()) look.text3 else look.accent)
    }
}
