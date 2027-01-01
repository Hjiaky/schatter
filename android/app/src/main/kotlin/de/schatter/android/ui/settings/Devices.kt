package de.schatter.android.ui.settings

import androidx.compose.foundation.background
import androidx.compose.foundation.border
import androidx.compose.foundation.gestures.detectTapGestures
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.BoxScope
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.ExperimentalLayoutApi
import androidx.compose.foundation.layout.FlowRow
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.statusBarsPadding
import androidx.compose.foundation.layout.widthIn
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.input.pointer.pointerInput
import androidx.compose.ui.semantics.LiveRegionMode
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.liveRegion
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.unit.dp
import androidx.lifecycle.compose.collectAsStateWithLifecycle
import de.schatter.android.core.Server
import de.schatter.android.ui.MAX_OWN
import de.schatter.android.ui.Place
import de.schatter.android.ui.app
import de.schatter.android.ui.chat.Times
import de.schatter.android.ui.kindName
import de.schatter.android.ui.parts.Button
import de.schatter.android.ui.parts.Kind
import de.schatter.android.ui.parts.Say
import de.schatter.android.ui.people.shortId
import de.schatter.android.ui.t
import de.schatter.android.ui.theme.BodyStrong
import de.schatter.android.ui.theme.Mono
import de.schatter.android.ui.theme.RadiusL
import de.schatter.android.ui.theme.S2
import de.schatter.android.ui.theme.S3
import de.schatter.android.ui.theme.Small
import de.schatter.android.ui.theme.look
import de.schatter.android.ui.troubleText

/** One's own devices on a server with encrypted channels: each app and each browser is one (client/src/components/Devices.svelte). */
@Composable
internal fun DevicesSection(server: Server, several: Boolean) {
    val app = app
    Section(t("encrypted.own") + if (several) " · ${server.name}" else "") {
        Hint(t("encrypted.ownWhy", "count" to MAX_OWN))
        server.enc.trouble?.let { Wrong(troubleText(it)) }
        when (server.enc.out) {
            "full" -> Wrong(t("encrypted.ownFull", "count" to MAX_OWN))
            "removed" -> {
                Wrong(t("encrypted.ownGone"))
                Button(t("encrypted.ownAgain"), { app.core.encrypted.renew(server.address) })
            }
        }
        for (d in server.enc.devices.sortedWith(compareBy({ !it.here }, { -it.ts }))) Row(
            Modifier.fillMaxWidth(), Arrangement.spacedBy(S3), Alignment.CenterVertically,
        ) {
            Column(Modifier.weight(1f)) {
                Row(horizontalArrangement = Arrangement.spacedBy(S2)) {
                    Say(kindName(d.kind), Modifier.alignByBaseline())
                    Say(shortId(d.key), Modifier.alignByBaseline(), Mono, look.text3)
                }
                Say(
                    if (d.here) t("encrypted.ownThis") else if (d.seen != null) t("encrypted.ownSeen", "date" to Times.day(d.seen)) else t("encrypted.ownSince", "date" to Times.day(d.ts)),
                    style = Small, color = look.text3,
                )
            }
            if (!d.here) Button(t("common.remove"), {
                app.nav.up(
                    Place.Confirm(t("encrypted.ownRemove") + ": ${kindName(d.kind)} ${shortId(d.key)}", t("encrypted.ownRemoveWhy"), t("encrypted.ownRemove")) {
                        app.core.encrypted.removeDevice(server.address, d.key)
                    },
                )
            }, Modifier.semantics { contentDescription = t("encrypted.ownRemove") + ": ${kindName(d.kind)} ${shortId(d.key)}" }, Kind.QUIET, server.ready)
        }
    }
}

/**
 * What a person has to hear of their devices, over whatever is on the screen: that there is a new one,
 * which may be somebody else's hand (client/src/components/Pokes.svelte), and that this phone lost
 * what it could read. True while there is such a word.
 */
@OptIn(ExperimentalLayoutApi::class)
@Composable
fun BoxScope.DeviceNews(): Boolean {
    val app = app
    val servers by app.core.servers.collectAsStateWithLifecycle()
    var lost by remember { mutableStateOf(app.store.devicesLost) }
    val news = servers.flatMap { s -> s.freshDevices.map { s to it } }
    // Of importance only where there are such channels, or were.
    val losing = lost && servers.any { it.has("mls") }
    if (news.isEmpty() && !losing) return false

    @Composable
    fun card(title: String, why: String, open: (() -> Unit)?, dismiss: () -> Unit) = Column(
        Modifier.fillMaxWidth().clip(RoundedCornerShape(RadiusL)).background(look.fill).border(1.dp, look.ring, RoundedCornerShape(RadiusL))
            .pointerInput(Unit) { detectTapGestures { } }.padding(S3),
        Arrangement.spacedBy(S2),
    ) {
        Column(Modifier.padding(horizontal = S2).semantics(mergeDescendants = true) { liveRegion = LiveRegionMode.Assertive }, Arrangement.spacedBy(S2)) {
            Say(title, style = BodyStrong)
            Say(why, style = Small, color = look.text2)
        }
        FlowRow(Modifier.align(Alignment.End), Arrangement.spacedBy(S2), Arrangement.spacedBy(S2)) {
            Button(t("sidebar.dismiss"), dismiss, kind = Kind.QUIET)
            if (open != null) Button(t("encrypted.own"), open)
        }
    }
    Column(Modifier.align(Alignment.TopCenter).statusBarsPadding().padding(S3).widthIn(max = 480.dp).fillMaxWidth(), Arrangement.spacedBy(S2)) {
        for ((s, d) in news.take(2)) card(
            t("encrypted.ownNew", "kind" to kindName(d.kind)) + if (servers.size > 1) " · ${s.name}" else "", t("encrypted.ownNewWhy"),
            { app.core.sawDevice(s.address, d.key); app.nav.to(Place.Settings("profile")) },
        ) { app.core.sawDevice(s.address, d.key) }
        if (news.isEmpty()) card(t("android.encrypted.lost"), t("android.encrypted.lostWhy"), null) { app.store.devicesLost = false; lost = false }
    }
    return true
}
