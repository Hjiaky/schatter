package de.schatter.android.ui.shell

import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxHeight
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.navigationBarsPadding
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.statusBarsPadding
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.verticalScroll
import androidx.compose.runtime.Composable
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.unit.dp
import de.schatter.android.core.Channel
import de.schatter.android.core.ChannelKind
import de.schatter.android.core.Server
import de.schatter.android.ui.Place
import de.schatter.android.ui.app
import de.schatter.android.ui.parts.Avatar
import de.schatter.android.ui.parts.Bar
import de.schatter.android.ui.parts.Count
import de.schatter.android.ui.parts.Dot
import de.schatter.android.ui.parts.Icon
import de.schatter.android.ui.parts.IconButton
import de.schatter.android.ui.parts.Label
import de.schatter.android.ui.parts.Say
import de.schatter.android.ui.parts.press
import de.schatter.android.ui.t
import de.schatter.android.ui.theme.*
import de.schatter.android.ui.voice.VoicePanel

/** The channels of a server, or the conversations (client/src/components/Sidebar.svelte). NOT FINISHED (package "sidebar"). */
@Composable
fun Sidebar(servers: List<Server>, server: Server?) {
    val app = app
    Column(Modifier.fillMaxHeight().statusBarsPadding().navigationBarsPadding()) {
        Bar(Modifier.padding(start = S3)) {
            if (app.nav.dms) {
                Say(t("sidebar.section.directMessages"), Modifier.weight(1f).padding(horizontal = S1), BodyStrong, lines = 1)
                NewDmButton(servers)
            } else if (server != null) Row(
                Modifier.weight(1f).press({ app.nav.up(Place.ServerMenu(server.address)) }).heightIn(min = Touch).padding(horizontal = S2),
                Arrangement.spacedBy(S2), Alignment.CenterVertically,
            ) {
                Say(server.name, style = BodyStrong, lines = 1)
                Icon("chevron", size = 16.dp)
            }
        }
        if (app.nav.dms) Box(Modifier.weight(1f)) { Conversations(servers) }
        else Column(Modifier.weight(1f).verticalScroll(rememberScrollState()).padding(horizontal = S2)) {
            if (server != null) {
                Channels(server, ChannelKind.TEXT, t("sidebar.section.text"))
                Channels(server, ChannelKind.VOICE, t("sidebar.section.voice"))
            }
        }
        VoicePanel()
        val me = server?.me
        if (me != null) Row(Modifier.fillMaxWidth().padding(S3), Arrangement.spacedBy(S3), Alignment.CenterVertically) {
            Avatar(server, me.id, 36.dp)
            Say(me.name, Modifier.weight(1f), BodyStrong, lines = 1)
            IconButton("more", t("settings.title"), { app.nav.up(Place.UserMenu) })
        }
    }
}

@Composable
private fun Channels(server: Server, kind: ChannelKind, title: String) {
    val app = app
    val list = server.channels.filter { it.kind == kind }
    if (list.isEmpty()) return
    Label(title, Modifier.padding(start = S3, top = S4, bottom = S2))
    for (c in list) {
        val on = app.channelOf(server) == c.id
        Row(
            Modifier.fillMaxWidth().press({ app.open(server.address, c.id) }, ground = if (on) look.fill else Color.Transparent, onLong = { app.nav.up(Place.ChannelMenu(server.address, c.id)) })
                .heightIn(min = HRow).padding(horizontal = S3),
            Arrangement.spacedBy(S3), Alignment.CenterVertically,
        ) {
            val new = unread(c)
            Icon(if (c.restricted) "lock" else if (kind == ChannelKind.VOICE) "speaker" else "hash", size = 18.dp, color = look.text3)
            Say(c.name, Modifier.weight(1f), if (new) BodyStrong else Body, if (on || new) look.text else look.text2, lines = 1)
            if (c.mentions > 0) Count(c.mentions) else if (new) Dot()
        }
        for (v in server.voice.values.filter { it.channel == c.id }) Row(
            Modifier.padding(start = S6, top = S1, bottom = S1), Arrangement.spacedBy(S2), Alignment.CenterVertically,
        ) {
            Avatar(server, v.user, 24.dp)
            Say(server.nameOf(v.user), style = Small, color = look.text2, lines = 1)
        }
    }
}

private fun unread(c: Channel) = c.readSeq != null && c.lastSeq > c.readSeq
