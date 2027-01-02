package de.schatter.android.ui.shell

import androidx.compose.foundation.layout.BoxScope
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.lifecycle.compose.collectAsStateWithLifecycle
import de.schatter.android.AppState
import de.schatter.android.core.Channel
import de.schatter.android.core.ChannelKind
import de.schatter.android.core.Role
import de.schatter.android.core.Server
import de.schatter.android.core.isEncrypted
import de.schatter.android.ui.Place
import de.schatter.android.ui.app
import de.schatter.android.ui.parts.MenuItem
import de.schatter.android.ui.parts.Sheet
import de.schatter.android.ui.t
import kotlinx.coroutines.launch
import kotlinx.serialization.json.put

/** What one can do with a channel: the menu of its row in Sidebar.svelte. */
@Composable
fun BoxScope.ChannelMenuSheet(server: String, channel: String) {
    val app = app
    val nav = app.nav
    val s = serverOf(server) ?: return
    val c = s.channel(channel) ?: return LaunchedEffect(Unit) { nav.down() }
    val call by app.core.call.collectAsStateWithLifecycle()
    val voice = c.kind == ChannelKind.VOICE
    val shown = if (voice) c.name else "#${c.name}"
    Sheet(nav::down, shown) {
        Entries {
            if (voice && !isEncrypted(channel) && s.ready && !(call.on && call.server == server && call.channel == channel))
                MenuItem(t("voice.people.join"), { nav.down(); app.open(server, channel); app.joinVoice(server, channel) }, "speaker")
            if (s.ready && s.hasChat(c) && (s.unread(c) || c.mentions > 0)) MenuItem(t("sidebar.channel.markRead"), { nav.down(); app.core.chat.read(server, channel, c.lastSeq) }, "check")
            MenuItem(t("sidebar.channel.copyName"), { nav.down(); copy(app, shown) }, "copy")
            if (s.ready && !voice && managesFiles(s, c)) MenuItem(t("sidebar.menu.files"), { nav.to(Place.Files(server, channel)) }, "file")
            if (s.ready && s.has("read") && s.hasChat(c) && s.can("view", channel)) MenuItem(t("sidebar.menu.notifications"), { nav.instead(Place.Notifications(server, channel)) }, "bell")
            if (isEncrypted(channel)) MenuItem(t("encrypted.readers"), { nav.to(Place.Readers(server, channel)) }, "users")
            if (s.ready && s.atLeast(Role.ADMIN)) {
                if (s.has("acl")) MenuItem(t("sidebar.user.settings"), { nav.to(Place.ChannelSettings(server, channel)) }, "sliders")
                MenuItem(t("common.delete"), { askDelete(app, s, c, shown) }, "trash", danger = true)
            }
        }
    }
}

private fun askDelete(app: AppState, server: Server, c: Channel, shown: String) {
    val body = when {
        c.kind == ChannelKind.TEXT -> "sidebar.confirm.deleteTextBody"
        server.hasChat(c) -> "sidebar.confirm.deleteVoiceTextBody"
        else -> "sidebar.confirm.deleteVoiceBody"
    }
    app.nav.instead(
        Place.Confirm(t("sidebar.confirm.deleteTitle", "name" to shown), t(body), t("common.delete")) {
            app.scope.launch { app.core.act(server.address, "channel_delete") { put("id", c.id) }?.let { app.nav.remark = it } }
        },
    )
}
