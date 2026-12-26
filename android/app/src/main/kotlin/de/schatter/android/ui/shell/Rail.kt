package de.schatter.android.ui.shell

import androidx.compose.animation.animateColorAsState
import androidx.compose.animation.core.animateDpAsState
import androidx.compose.animation.core.tween
import androidx.compose.foundation.Image
import androidx.compose.foundation.background
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.BoxScope
import androidx.compose.foundation.layout.PaddingValues
import androidx.compose.foundation.layout.fillMaxHeight
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.navigationBarsPadding
import androidx.compose.foundation.layout.offset
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.statusBarsPadding
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.items
import androidx.compose.foundation.lazy.rememberLazyListState
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.runtime.Composable
import androidx.compose.runtime.CompositionLocalProvider
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.snapshotFlow
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.alpha
import androidx.compose.ui.layout.ContentScale
import androidx.compose.ui.platform.LocalDensity
import androidx.compose.ui.semantics.selected
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.unit.Density
import androidx.compose.ui.unit.Dp
import androidx.compose.ui.unit.dp
import de.schatter.android.core.Server
import de.schatter.android.core.putAway
import de.schatter.android.ui.Place
import de.schatter.android.ui.app
import de.schatter.android.ui.parts.Count
import de.schatter.android.ui.parts.Dot
import de.schatter.android.ui.parts.Icon
import de.schatter.android.ui.parts.Say
import de.schatter.android.ui.parts.initials
import de.schatter.android.ui.parts.picture
import de.schatter.android.ui.parts.press
import de.schatter.android.ui.t
import de.schatter.android.ui.theme.*
import de.schatter.android.ui.tn
import kotlinx.coroutines.flow.first

/** What waits in a server's own channels; the conversations have a place of their own. */
internal fun Server.ownMentions(): Int = channels.sumOf { if (hasChat(it)) it.mentions.toLong().coerceAtLeast(0) else 0L }.coerceAtMost(9999).toInt()
internal fun Server.ownUnread(): Boolean = channels.any(::unread)

/** The conversations and the servers, one below the other (client/src/components/ServerRail.svelte). */
@Composable
fun Rail(servers: List<Server>, edge: Dp = 0.dp) {
    val app = app
    val nav = app.nav
    val list = rememberLazyListState()
    // The server that is open is in sight, however many there are.
    LaunchedEffect(nav.server) {
        val at = servers.indexOfFirst { it.address == nav.server }
        val info = snapshotFlow { list.layoutInfo }.first { it.visibleItemsInfo.isNotEmpty() }
        val seen = info.visibleItemsInfo.any { it.key == nav.server && it.offset >= 0 && it.offset + it.size <= info.viewportEndOffset }
        if (at >= 0 && !seen) list.scrollToItem(at + BEFORE - 1)
    }
    AsDrawn { LazyColumn(
        Modifier.background(look.surfaceRail).padding(start = edge).width(RAIL).fillMaxHeight().statusBarsPadding().navigationBarsPadding(),
        list, PaddingValues(vertical = S2), verticalArrangement = Arrangement.spacedBy(S2), horizontalAlignment = Alignment.CenterHorizontally,
    ) {
        item("dms") {
            val mentions = servers.sumOf { s -> s.dmMentions.values.sumOf { it.toLong() } }.coerceIn(0, 9999).toInt()
            // One that was put away counts again once something new is in it.
            val unread = servers.any { s -> s.dms.any { d -> s.unread(d) && !d.putAway } }
            Entry(t("sidebar.section.directMessages"), nav.dms, app::openDms, mentions, unread) {
                Icon("chat", color = if (nav.dms) look.onAccent else look.text2)
            }
        }
        // Between the conversations and the servers.
        item("rule") { Box(Modifier.size(24.dp, 2.dp).background(look.fill, RoundedCornerShape(RadiusXs))) }
        items(servers, key = { it.address }) { s ->
            val on = !nav.dms && s.address == nav.server
            Entry(s.name, on, { app.show(s.address) }, s.ownMentions(), s.ownUnread(), onLong = { nav.up(Place.ServerMenu(s.address)) }) {
                val icon = picture(s, "icon", s.info?.icon)
                val away = Modifier.alpha(if (s.ready) 1f else 0.45f)
                if (icon != null) Image(icon, null, away.fillMaxSize(), contentScale = ContentScale.Crop)
                else Say(initials(s.name), away, SmallStrong, if (on) look.onAccent else look.text2, lines = 1)
            }
        }
        item("add") {
            Box(Modifier.size(Touch).press({ nav.up(Place.AddServer) }, radius = ROUND, label = t("sidebar.addServer")), Alignment.Center) { Icon("plus", color = look.text3) }
        }
    } }
}

/**
 * Two letters in a disc and a count on its rim are a picture: they do not grow out of it with the
 * phone's size of type. What they say is said in words to a screen reader, and written beside it.
 */
@Composable
internal fun AsDrawn(content: @Composable () -> Unit) {
    val density = LocalDensity.current
    CompositionLocalProvider(LocalDensity provides Density(density.density, density.fontScale.coerceAtMost(1.15f)), content = content)
}

/** Items of the list above the first server. */
private const val BEFORE = 2
private val ROUND = Touch / 2

/** Round on the fill; the one in view a square with round corners in the accent. What waits rides its rim. */
@Composable
private fun Entry(name: String, on: Boolean, onClick: () -> Unit, mentions: Int, unread: Boolean, onLong: (() -> Unit)? = null, content: @Composable BoxScope.() -> Unit) {
    val dur = if (LocalCalm.current) 0 else DUR
    val radius by animateDpAsState(if (on) RadiusL else ROUND, tween(dur), label = "radius")
    val ground by animateColorAsState(if (on) look.accent else look.fill, tween(dur), label = "ground")
    // The one in view needs no dot: what is new in it stands in the list beside it.
    val dot = unread && !on && mentions == 0
    val label = listOfNotNull(name, if (mentions > 0) tn("sidebar.mentions", mentions) else if (dot) t("sidebar.rail.unread") else null).joinToString(", ")
    Box {
        Box(
            Modifier.size(Touch).press(onClick, radius = radius, ground = ground, pressed = if (on) look.accentStrong else look.fillHover, label = label, onLong = onLong).semantics { selected = on },
            Alignment.Center, content = content,
        )
        if (mentions > 0) Riding(Modifier.align(Alignment.BottomEnd).offset(5.dp, 5.dp)) { Count(mentions) }
        if (dot) Riding(Modifier.align(Alignment.TopEnd)) { Dot(Modifier.size(8.dp)) }
    }
}

/** Cut out of the rail it lies on (docs/design/identity.md, §9). */
@Composable
private fun Riding(modifier: Modifier, content: @Composable () -> Unit) =
    Box(modifier.background(look.surfaceRail, CircleShape).padding(2.dp)) { content() }
