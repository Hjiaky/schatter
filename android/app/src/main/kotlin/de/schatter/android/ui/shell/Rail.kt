package de.schatter.android.ui.shell

import androidx.compose.foundation.Image
import androidx.compose.foundation.background
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.fillMaxHeight
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.navigationBarsPadding
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.statusBarsPadding
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.verticalScroll
import androidx.compose.runtime.Composable
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.alpha
import androidx.compose.ui.layout.ContentScale
import androidx.compose.ui.unit.dp
import de.schatter.android.core.Server
import de.schatter.android.ui.Place
import de.schatter.android.ui.app
import de.schatter.android.ui.parts.Icon
import de.schatter.android.ui.parts.Say
import de.schatter.android.ui.parts.initials
import de.schatter.android.ui.parts.picture
import de.schatter.android.ui.parts.press
import de.schatter.android.ui.t
import de.schatter.android.ui.theme.*

/** The servers, one below the other (client/src/components/ServerRail.svelte). NOT FINISHED (package "navigation"). */
@Composable
fun Rail(servers: List<Server>) {
    val app = app
    val nav = app.nav
    Column(
        Modifier.width(64.dp).fillMaxHeight().background(look.surfaceRail).statusBarsPadding().navigationBarsPadding()
            .verticalScroll(rememberScrollState()).padding(vertical = S2),
        Arrangement.spacedBy(S2), Alignment.CenterHorizontally,
    ) {
        Box(Modifier.size(Touch).press({ nav.dms = true }, radius = if (nav.dms) RadiusL else 22.dp, ground = if (nav.dms) look.accent else look.fill, label = t("sidebar.section.directMessages")), Alignment.Center) {
            Icon("chat", color = if (nav.dms) look.onAccent else look.text2)
        }
        for (s in servers) {
            val on = !nav.dms && s.address == nav.server
            Box(
                Modifier.size(Touch).press({ app.show(s.address) }, radius = if (on) RadiusL else 22.dp, ground = if (on) look.accent else look.fill, label = s.name, onLong = { nav.up(Place.ServerMenu(s.address)) }),
                Alignment.Center,
            ) {
                val icon = picture(s, "icon", s.info?.icon)
                if (icon != null) Image(icon, null, Modifier.fillMaxSize(), contentScale = ContentScale.Crop)
                else Say(initials(s.name), Modifier.alpha(if (s.ready) 1f else 0.45f), SmallStrong, if (on) look.onAccent else look.text2)
            }
        }
        Box(Modifier.size(Touch).press({ nav.up(Place.AddServer) }, radius = 22.dp, label = t("sidebar.addServer")), Alignment.Center) { Icon("plus", color = look.text3) }
    }
}
