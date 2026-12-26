package de.schatter.android.ui.chat

import androidx.compose.foundation.layout.BoxScope
import androidx.compose.runtime.Composable
import de.schatter.android.core.Message
import de.schatter.android.ui.app
import de.schatter.android.ui.t

/** Chooses a reaction to a message. One that is ours already stays: it is taken back at the message. */
@Composable
fun BoxScope.ReactSheet(server: String, message: Message) {
    val app = app
    EmojiSheet(t("chat.reactionAdd"), search = false) { emoji ->
        // As it is by now, not as it was when the sheet came up.
        val now = app.core.server(server)?.logs?.get(message.channel)?.messages?.firstOrNull { it.id == message.id } ?: message
        if (now.reactions.none { it.e == emoji && it.me }) app.core.chat.react(server, message.channel, message.id, emoji, true)
    }
}
