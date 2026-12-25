package de.schatter.android.ui.voice

import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.ui.Modifier
import androidx.lifecycle.compose.collectAsStateWithLifecycle
import de.schatter.android.core.Server
import de.schatter.android.ui.Nav
import de.schatter.android.ui.app
import de.schatter.android.ui.parts.Bar
import de.schatter.android.ui.parts.Button
import de.schatter.android.ui.parts.IconButton
import de.schatter.android.ui.parts.Kind
import de.schatter.android.ui.parts.Say
import de.schatter.android.ui.t
import de.schatter.android.ui.theme.*

/** A voice channel (client/src/components/VoiceStage.svelte). NOT BUILT YET (package "voice stage"). */
@Composable
fun VoiceScreen(server: Server, channel: String) {
    val app = app
    Bar {
        IconButton("menu", t("sidebar.nav.open"), { app.nav.drawer = Nav.Drawer.NAV })
        Say(server.channel(channel)?.name ?: "", style = BodyStrong)
    }
    Column(Modifier.padding(S5)) { Button(t("voice.people.join"), { app.core.voice.join(server.address, channel) }, Modifier.fillMaxWidth(), Kind.PRIMARY) }
}

/** The call one is in, below the channels: where, and mute, deafen, leave. NOT BUILT YET (package "voice stage"). */
@Composable
fun VoicePanel() {
    val call by app.core.call.collectAsStateWithLifecycle()
    if (!call.on) return
}
