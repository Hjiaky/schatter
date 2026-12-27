package de.schatter.android.ui.chat

import android.content.ClipData
import android.content.ClipboardManager
import android.content.Context
import android.os.PersistableBundle
import androidx.compose.foundation.background
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.items
import androidx.compose.foundation.lazy.rememberLazyListState
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableLongStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.drawBehind
import androidx.compose.ui.geometry.Size
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.platform.LocalDensity
import androidx.compose.ui.platform.LocalWindowInfo
import androidx.compose.ui.semantics.clearAndSetSemantics
import androidx.compose.ui.unit.dp
import androidx.lifecycle.Lifecycle
import androidx.lifecycle.compose.LocalLifecycleOwner
import androidx.lifecycle.compose.collectAsStateWithLifecycle
import androidx.lifecycle.compose.currentStateAsState
import de.schatter.android.core.EphItem
import de.schatter.android.core.Seal
import de.schatter.android.core.Server
import de.schatter.android.ui.Place
import de.schatter.android.ui.app
import de.schatter.android.ui.parts.Avatar
import de.schatter.android.ui.parts.Icon
import de.schatter.android.ui.parts.IconButton
import de.schatter.android.ui.parts.Say
import de.schatter.android.ui.parts.Secret
import de.schatter.android.ui.parts.press
import de.schatter.android.ui.said
import de.schatter.android.ui.t
import de.schatter.android.ui.theme.*
import de.schatter.android.ui.tn
import kotlinx.coroutines.delay
import java.util.Locale

/**
 * The ephemeral messages of a channel, between its messages and where one writes, each with the
 * time it has left (client/src/components/Ephemeral.svelte). They stand apart from the others
 * because they go: nothing one scrolls to later was ever there.
 */
@Composable
fun EphemeralStrip(server: Server, channel: String) {
    val app = app
    val all by app.core.ephemeral.all.collectAsStateWithLifecycle()
    val here = all[server.address].orEmpty().filter { it.channel == channel }
    if (here.isEmpty()) return
    val now = ticking()
    // The core lets go of them too, but a clock of its own can be late when the phone slept.
    val items = here.filter { it.until > now }
    if (items.isEmpty()) return
    Secret()
    val unseen by app.core.ephemeral.unseen.collectAsStateWithLifecycle()
    val looking = LocalLifecycleOwner.current.lifecycle.currentStateAsState().value.isAtLeast(Lifecycle.State.RESUMED)
    val fresh = (server.address to channel) in unseen
    LaunchedEffect(fresh, looking) { if (fresh && looking) app.core.ephemeral.looked(server.address, channel) }
    val most = with(LocalDensity.current) { (LocalWindowInfo.current.containerSize.height * 0.45f).toDp() }
    // The newest is what one is to see, from its beginning: whose it is and how long it lasts.
    val list = rememberLazyListState()
    LaunchedEffect(items.last().id) { list.scrollToItem(items.lastIndex) }
    LazyColumn(Modifier.fillMaxWidth().heightIn(max = most), list, verticalArrangement = Arrangement.spacedBy(S1)) {
        items(items, key = { it.id }) { EphemeralCard(server, it, now) }
    }
}

@Composable
private fun EphemeralCard(server: Server, item: EphItem, now: Long) {
    val app = app
    val context = LocalContext.current
    val mark = look.text3
    val name = server.nameOf(item.author)
    Column(
        Modifier.fillMaxWidth().background(look.surfaceSide).drawBehind { drawRect(mark, size = Size(3.dp.toPx(), size.height)) }
            .padding(start = S4, bottom = S3),
    ) {
        Row(Modifier.fillMaxWidth(), verticalAlignment = Alignment.CenterVertically) {
            Row(Modifier.weight(1f), verticalAlignment = Alignment.CenterVertically) {
                Row(
                    Modifier.weight(1f, fill = false).press({ app.nav.up(Place.Person(server.address, item.author)) }).heightIn(min = Touch),
                    Arrangement.spacedBy(S2), Alignment.CenterVertically,
                ) {
                    Avatar(server, item.author, 28.dp)
                    Say(name, Modifier.weight(1f, fill = false), BodyStrong, lines = 1)
                    SameNames.tag(server, item.author)?.let { Say(it, style = Mono, color = look.text3, lines = 1) }
                    if (server.isBot(item.author)) Say(t("people.bot"), style = Small, color = look.text3, lines = 1)
                }
                TimeLeft(item, now)
            }
            if (item.content.isNotEmpty()) IconButton("copy", t("chat.copyText"), {
                copySecret(context, copied(item.blocks, server))
                app.nav.remark = "common.copied"
            }, size = 18.dp)
            IconButton("x", t("chat.eph.dismiss"), { app.core.ephemeral.dismiss(server.address, item.id) }, size = 18.dp)
        }
        Column(Modifier.padding(end = S4), Arrangement.spacedBy(S2)) {
            if (item.seal == Seal.SHUT) Shut() else if (item.content.isNotEmpty()) RichText(server, item.blocks)
            if (item.seal == Seal.PLAIN && item.channel in server.sealed) Say(t("chat.sealed.clearWhy"), style = Small, color = look.text3)
            for (at in item.files.indices) EphemeralFile(server, item, at)
            when {
                item.failed != null -> Row(horizontalArrangement = Arrangement.spacedBy(S2), verticalAlignment = Alignment.CenterVertically) {
                    Icon("warning", size = 14.dp, color = look.danger)
                    Say(said(item.failed), style = Small, color = look.danger)
                }
                item.mine -> Row(verticalAlignment = Alignment.CenterVertically) {
                    Say(status(item), Modifier.weight(1f), Small, look.text3)
                    if (item.sending && item.files.isNotEmpty()) {
                        Box(Modifier.press({ app.core.ephemeral.stop(server.address, item.id) }).heightIn(min = Touch).padding(horizontal = S2), Alignment.Center) {
                            Say(t("chat.eph.stop"), style = SmallStrong, lines = 1)
                        }
                    }
                }
            }
        }
    }
}

/** How long it is still here; a press says what that means. */
@Composable
internal fun TimeLeft(item: EphItem, now: Long) {
    val app = app
    val left = ephLeft(item.until - now)
    val spoken = t("chat.eph.label") + ", " + t("chat.eph.left", "time" to left)
    Row(
        Modifier.press({ app.nav.remark = "android.eph.explain" }, label = spoken).heightIn(min = Touch).padding(horizontal = S2),
        Arrangement.spacedBy(S1), Alignment.CenterVertically,
    ) {
        Icon("timer", size = 14.dp, color = look.text3)
        Say(t("chat.eph.label"), Modifier.clearAndSetSemantics { }, Small, look.text3, lines = 1)
        Say(left, Modifier.clearAndSetSemantics { }, Small.copy(fontFeatureSettings = "tnum"), look.text3, lines = 1)
    }
}

/** The time, told anew every second. */
@Composable
internal fun ticking(): Long {
    var now by remember { mutableLongStateOf(System.currentTimeMillis()) }
    LaunchedEffect(Unit) {
        while (true) {
            now = System.currentTimeMillis()
            delay(1000 - now % 1000)
        }
    }
    return now
}

private fun status(item: EphItem): String {
    val to = item.to
    return when {
        to == null -> t("chat.eph.sending")
        item.sending -> tn("chat.eph.sendingFiles", to, "done" to ephAmount(item.files.sumOf { it.got }), "size" to ephAmount(item.files.sumOf { it.size }))
        to == 0 -> t("chat.eph.reachedNobody")
        else -> tn("chat.eph.reached", to)
    }
}

/** Time left, as the web client counts it down: `4:07`, `1:00:00`. */
internal fun ephLeft(ms: Long): String {
    val s = ((ms + 999) / 1000).coerceAtLeast(0)
    val (h, m) = s / 3600 to s % 3600 / 60
    return if (h > 0) "%d:%02d:%02d".format(Locale.ROOT, h, m, s % 60) else "%d:%02d".format(Locale.ROOT, m, s % 60)
}

/** Copies what should not lie around: the system shows no preview of it. */
private fun copySecret(context: Context, text: String) {
    val clip = ClipData.newPlainText("", text)
    // ClipDescription.EXTRA_IS_SENSITIVE, by its name for the Androids before 13.
    clip.description.extras = PersistableBundle().apply { putBoolean("android.content.extra.IS_SENSITIVE", true) }
    context.getSystemService(ClipboardManager::class.java).setPrimaryClip(clip)
}
