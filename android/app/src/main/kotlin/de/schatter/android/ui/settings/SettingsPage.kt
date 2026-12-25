package de.schatter.android.ui.settings

import androidx.compose.foundation.layout.Column
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.ui.unit.dp
import androidx.lifecycle.compose.collectAsStateWithLifecycle
import de.schatter.android.ui.Place
import de.schatter.android.ui.Words
import de.schatter.android.ui.app
import de.schatter.android.ui.t

/**
 * The settings (client/src/components/SettingsDialog.svelte). The tabs of the web client are a
 * list of pages here, each opened as `Place.Settings(tab)`: `profile`, `voice`, `messages`,
 * `look`, `about`; `identity/<id>` is the profile of one identity, `notices` the licences.
 */
@Composable
fun SettingsPage(tab: String) = when {
    tab == "profile" -> ProfilePage(null)
    tab.startsWith("identity/") -> ProfilePage(tab.removePrefix("identity/"))
    tab == "voice" -> VoicePage()
    tab == "messages" -> MessagesPage()
    tab == "look" -> LookPage()
    tab == "about" -> AboutPage()
    tab == "notices" -> NoticesPage()
    else -> SettingsList()
}

@Composable
private fun SettingsList() {
    val app = app
    val settings by app.store.settings.collectAsStateWithLifecycle()
    val identities by app.identities.collectAsStateWithLifecycle()
    fun open(tab: String): () -> Unit = { app.nav.to(Place.Settings(tab)) }
    SettingsFrame(t("settings.title")) {
        Column {
            val own = app.nav.server?.let(app::goesTo) ?: identities.firstOrNull()
            if (own != null) Opens(nameOf(own), open("profile"), now = t("settings.tab.profile")) { OwnFace(own, 40.dp) }
            Opens(t("settings.tab.voice"), open("voice"), icon = "mic", now = t(modeName(settings.mode)))
            Opens(t("settings.tab.messages"), open("messages"), icon = "chat")
            Opens(
                t("settings.tab.look"), open("look"), icon = "sliders",
                now = themeName(settings.theme) + " · " + (Words.languages.firstOrNull { it.first == settings.language }?.second ?: t("settings.language.system")),
            )
            Opens(t("settings.tab.about"), open("about"), icon = "file")
        }
    }
}
