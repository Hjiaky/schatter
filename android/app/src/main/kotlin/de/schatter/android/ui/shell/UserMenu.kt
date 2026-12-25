package de.schatter.android.ui.shell

import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.BoxScope
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.ui.Modifier
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.semantics.toggleableState
import androidx.compose.ui.state.ToggleableState
import androidx.lifecycle.compose.collectAsStateWithLifecycle
import de.schatter.android.ui.Place
import de.schatter.android.ui.app
import de.schatter.android.ui.parts.Count
import de.schatter.android.ui.parts.Icon
import de.schatter.android.ui.parts.MenuItem
import de.schatter.android.ui.parts.Sheet
import de.schatter.android.ui.t
import de.schatter.android.ui.theme.*

/** What belongs to oneself: the user panel of Sidebar.svelte, and the bell. */
@Composable
fun BoxScope.UserMenuSheet() {
    val app = app
    val nav = app.nav
    val settings by app.store.settings.collectAsStateWithLifecycle()
    val servers by app.core.servers.collectAsStateWithLifecycle()
    val server = app.server(servers)
    val identities by app.identities.collectAsStateWithLifecycle()
    Sheet(nav::down, server?.me?.name ?: identities.firstOrNull()?.name ?: t("sidebar.user.menu")) {
        Entries {
            Box(Modifier.semantics(mergeDescendants = true) { toggleableState = if (settings.dnd) ToggleableState.On else ToggleableState.Off }) {
                MenuItem(t("sidebar.user.dnd"), { app.store.set { it.copy(dnd = !it.dnd) } }, "speaker-off", trailing = { if (settings.dnd) Icon("check", color = look.accent) })
            }
            MenuItem(t("chat.inbox.open"), { nav.to(Place.Inbox) }, "bell", trailing = { Count(app.inbox.unread) })
            if (server != null && collects(server)) MenuItem(t("sidebar.user.collection"), { nav.to(Place.Collection(server.address)) }, "case", trailing = { Count(waiting(server)) })
            MenuItem(t("sidebar.user.settings"), { nav.to(Place.Settings()) }, "sliders")
        }
    }
}
