package de.schatter.android.ui.settings

import android.Manifest
import android.os.Build
import androidx.activity.compose.rememberLauncherForActivityResult
import androidx.activity.result.contract.ActivityResultContracts
import androidx.compose.foundation.layout.Column
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.core.app.NotificationManagerCompat
import androidx.lifecycle.compose.LifecycleResumeEffect
import androidx.lifecycle.compose.collectAsStateWithLifecycle
import de.schatter.android.ui.Place
import de.schatter.android.ui.app
import de.schatter.android.ui.parts.Toggle
import de.schatter.android.ui.t

/** The tab `messages` of SettingsDialog.svelte. The blinking icon of a taskbar is nothing a phone has. */
@Composable
internal fun MessagesPage() {
    val app = app
    val store = app.store
    val s by store.settings.collectAsStateWithLifecycle()
    val servers by app.core.servers.collectAsStateWithLifecycle()
    fun may() = NotificationManagerCompat.from(app.context).areNotificationsEnabled()
    var allowed by remember { mutableStateOf(may()) }
    LifecycleResumeEffect(Unit) { allowed = may(); onPauseOrDispose { } }
    val ask = rememberLauncherForActivityResult(ActivityResultContracts.RequestPermission()) { allowed = may() }
    SettingsFrame(t("settings.tab.messages")) {
        Section(t("settings.messages.notifications")) {
            Toggle(t("android.settings.messages.notify"), s.notifications, { on ->
                store.set { it.copy(notifications = on) }
                // Asked for only here, when it is switched on.
                if (on && !allowed && Build.VERSION.SDK_INT >= 33) ask.launch(Manifest.permission.POST_NOTIFICATIONS)
            })
            if (s.notifications && !allowed) {
                Wrong(t("android.settings.messages.denied"))
                PhoneSettings()
            }
            Toggle(t("settings.messages.preview"), s.notifyPreview, { on -> store.set { it.copy(notifyPreview = on) } }, enabled = s.notifications)
            Toggle(t("settings.messages.reactions"), s.notifyReactions, { on -> store.set { it.copy(notifyReactions = on) } }, enabled = s.notifications)
        }
        val choosing = servers.filter { it.ready && it.has("notify") }
        if (choosing.isNotEmpty()) Section(t("android.settings.messages.which")) {
            Column { for (server in choosing) Opens(server.name, { app.nav.up(Place.Notifications(server.address, null)) }, icon = "bell") }
            Hint(t("android.settings.messages.whichHint"))
        }
        // Who may write to one, a section for each server: `DmSettings(server)` of package "conversations" goes here.
        Section(t("settings.messages.photos")) {
            Toggle(t("settings.messages.location"), s.stripLocation, { on -> store.set { it.copy(stripLocation = on) } })
        }
    }
}
