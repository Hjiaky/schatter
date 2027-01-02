package de.schatter.android.ui.shell

import android.content.ClipData
import android.content.ClipboardManager
import android.content.Context
import android.os.Build
import androidx.compose.foundation.layout.BoxScope
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.ColumnScope
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.verticalScroll
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.ui.Modifier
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
import de.schatter.android.ui.theme.*
import kotlinx.coroutines.launch

/** The entries of a menu: they scroll where there are more than fit. */
@Composable
internal fun ColumnScope.Entries(content: @Composable ColumnScope.() -> Unit) =
    Column(Modifier.weight(1f, fill = false).verticalScroll(rememberScrollState()).padding(bottom = S3), content = content)

/** A server of the list as it is now; where it has gone, so does the sheet about it. */
@Composable
internal fun serverOf(address: String): Server? {
    val app = app
    val servers by app.core.servers.collectAsStateWithLifecycle()
    val server = servers.firstOrNull { it.address == address }
    if (server == null) LaunchedEffect(Unit) { app.nav.down() }
    return server
}

internal fun copy(app: AppState, text: String) {
    val board = app.context.getSystemService(Context.CLIPBOARD_SERVICE) as ClipboardManager
    board.setPrimaryClip(ClipData.newPlainText("Schatter", text))
    // Since Android 13 the system says it itself.
    if (Build.VERSION.SDK_INT < Build.VERSION_CODES.TIRAMISU) app.nav.remark = "common.copied"
}

/** Channels whose files one may manage: those written in. */
internal fun managesFiles(s: Server, c: Channel) = s.has("files") && c.kind != ChannelKind.DM && !isEncrypted(c.id) && s.hasChat(c) && s.can("manage_messages", c.id)

private fun canInvite(s: Server): Boolean {
    val me = s.me ?: return false
    if (!s.has("mod")) return s.atLeast(Role.ADMIN)
    if (s.isGuest) return false
    return s.atLeast(Role.MOD) || (s.info?.memberInvites == true && me.mutedUntil == null)
}

/** What one can do with a server (client/src/components/ServerMenu.svelte). */
@Composable
fun BoxScope.ServerMenuSheet(server: String) {
    val app = app
    val nav = app.nav
    val s = serverOf(server) ?: return
    val admin = s.atLeast(Role.ADMIN)
    Sheet(nav::down, s.name) {
        Entries {
            if (s.ready) {
                if (canInvite(s)) MenuItem(t("sidebar.menu.invite"), { nav.to(Place.Invites(server)) }, "plus")
                if (s.channels.any { managesFiles(s, it) }) MenuItem(t("sidebar.menu.files"), { nav.to(Place.Files(server, null)) }, "file")
                if (admin && s.has("acl")) MenuItem(t("sidebar.menu.groups"), { nav.to(Place.Groups(server)) }, "users")
                if (s.has("read")) MenuItem(t("sidebar.menu.notifications"), { nav.instead(Place.Notifications(server, null)) }, "bell")
                if (s.atLeast(Role.MOD) && s.has("mod")) MenuItem(t("sidebar.menu.moderation"), { nav.to(Place.Moderation(server, null)) }, "lock")
                if (admin) {
                    MenuItem(t("sidebar.channel.newText"), { nav.to(Place.ChannelSettings(server, null, ChannelKind.TEXT)) }, "hash")
                    MenuItem(t("sidebar.channel.newVoice"), { nav.to(Place.ChannelSettings(server, null, ChannelKind.VOICE)) }, "speaker")
                }
                if (s.me?.role == Role.OWNER) MenuItem(t("sidebar.menu.serverSettings"), { nav.to(Place.ServerSettings(server)) }, "sliders")
            } else MenuItem(t("sidebar.conn.tryNow"), { nav.down(); app.core.retry(server) }, "play")
            MenuItem(t("sidebar.menu.copyAddress"), { nav.down(); copy(app, server) }, "copy")
            if (s.ready && s.has("act") && s.me?.role != Role.OWNER) MenuItem(t("sidebar.menu.leaveServer"), { askLeave(app, s) }, "external", danger = true)
            MenuItem(t("sidebar.menu.removeFromList"), { askRemove(app, s) }, "x", danger = true)
        }
    }
}

/** Asks whether one gives up being a member. Off the list it goes once the server has done it. */
private fun askLeave(app: AppState, server: Server) = app.nav.instead(
    Place.Confirm(t("sidebar.confirm.leaveTitle", "name" to server.name), t("sidebar.confirm.leaveBody"), t("sidebar.confirm.leave")) {
        app.scope.launch {
            val wrong = app.core.act(server.address, "leave")
            if (wrong == null) app.leave(server.address) else app.nav.remark = wrong
        }
    },
)
