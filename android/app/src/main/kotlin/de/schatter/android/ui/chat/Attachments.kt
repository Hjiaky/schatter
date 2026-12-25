package de.schatter.android.ui.chat

import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.padding
import androidx.compose.runtime.Composable
import androidx.compose.runtime.remember
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import de.schatter.android.core.Message
import de.schatter.android.core.Server
import de.schatter.android.ui.parts.Icon
import de.schatter.android.ui.parts.Say
import de.schatter.android.ui.theme.*

/** The files of a message, named only. NOT BUILT YET (package "files"). */
@Composable
fun Attachments(server: Server, message: Message) {
    val files = remember(message.meta) { Meta.of(message).files }
    if (files.isEmpty()) return
    Column(Modifier.padding(vertical = S1), Arrangement.spacedBy(S1)) {
        for (name in files) Row(horizontalArrangement = Arrangement.spacedBy(S2), verticalAlignment = Alignment.CenterVertically) {
            Icon("file", color = look.text3)
            Say(name, color = look.text2, lines = 1)
        }
    }
}
