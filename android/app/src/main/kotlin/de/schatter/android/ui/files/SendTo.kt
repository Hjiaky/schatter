package de.schatter.android.ui.files

import android.content.Intent
import android.net.Uri
import androidx.compose.foundation.layout.BoxScope
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.items
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.ui.Modifier
import androidx.core.content.IntentCompat
import androidx.lifecycle.compose.collectAsStateWithLifecycle
import de.schatter.android.core.ChannelKind
import de.schatter.android.ui.app
import de.schatter.android.ui.chat.mayAttach
import de.schatter.android.ui.parts.Label
import de.schatter.android.ui.parts.MenuItem
import de.schatter.android.ui.parts.Say
import de.schatter.android.ui.parts.Sheet
import de.schatter.android.ui.t
import de.schatter.android.ui.theme.*

/** The files another app shared with [intent]; no more than a person would mean. */
fun sharedFiles(intent: Intent): List<Uri> = when (intent.action) {
    Intent.ACTION_SEND -> listOfNotNull(IntentCompat.getParcelableExtra(intent, Intent.EXTRA_STREAM, Uri::class.java))
    Intent.ACTION_SEND_MULTIPLE -> IntentCompat.getParcelableArrayListExtra(intent, Intent.EXTRA_STREAM, Uri::class.java).orEmpty().filterNotNull().take(100)
    else -> emptyList()
}

/** Where files shared from another app go: into the composer of a channel, to be looked at and sent from there. */
@Composable
fun BoxScope.SendToSheet(files: List<Uri>) {
    val app = app
    val servers by app.core.servers.collectAsStateWithLifecycle()
    val places = servers.map { s -> s to s.channels.filter { it.kind != ChannelKind.DM && s.hasChat(it) && mayAttach(s, it.id) }.sortedBy { it.position } }
        .filter { (_, channels) -> channels.isNotEmpty() }
    Sheet(app.nav::down, t("android.share.title")) {
        if (places.isEmpty()) Say(t("android.share.nowhere"), Modifier.padding(horizontal = S5).padding(bottom = S5), color = look.text2)
        LazyColumn(Modifier.weight(1f, fill = false).padding(bottom = S4)) {
            for ((server, channels) in places) {
                item(server.address) { Label(server.name, Modifier.fillMaxWidth().padding(horizontal = S5, vertical = S2)) }
                items(channels, { server.address + it.id }) { c ->
                    MenuItem(c.name, {
                        app.nav.down()
                        app.staged.of(server.address, c.id).add(files)
                        app.open(server.address, c.id)
                    }, iconOf(c))
                }
            }
        }
    }
}
