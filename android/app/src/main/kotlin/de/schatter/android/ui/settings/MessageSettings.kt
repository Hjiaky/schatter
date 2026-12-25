package de.schatter.android.ui.settings

import androidx.compose.foundation.layout.Column
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.lifecycle.compose.collectAsStateWithLifecycle
import de.schatter.android.ui.Place
import de.schatter.android.ui.app
import de.schatter.android.ui.parts.Toggle
import de.schatter.android.ui.shell.DmSettings
import de.schatter.android.ui.t

/** The tab `messages` of SettingsDialog.svelte. The blinking icon of a taskbar is nothing a phone has. */
@Composable
internal fun MessagesPage() {
    val app = app
    val store = app.store
    val s by store.settings.collectAsStateWithLifecycle()
    val servers by app.core.servers.collectAsStateWithLifecycle()
    SettingsFrame(t("settings.tab.messages")) {
        Section(t("settings.messages.notifications")) { NotifySettings() }
        val choosing = servers.filter { it.ready }
        if (choosing.isNotEmpty()) Section(t("android.settings.messages.which")) {
            Column { for (server in choosing) Opens(server.name, { app.nav.up(Place.Notifications(server.address, null)) }, icon = "bell") }
            Hint(t("android.settings.messages.whichHint"))
        }
        val writing = choosing.filter { it.has("dm") }
        for (server in writing) Section(if (writing.size > 1) t("sidebar.section.directMessages") + " · " + server.name else t("sidebar.section.directMessages")) { DmSettings(server) }
        Section(t("settings.messages.photos")) {
            Toggle(t("settings.messages.location"), s.stripLocation, { on -> store.set { it.copy(stripLocation = on) } })
        }
    }
}
