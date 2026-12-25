package de.schatter.android.ui.settings

import android.text.format.DateFormat
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.safeDrawingPadding
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.items
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.ui.Modifier
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.unit.dp
import androidx.lifecycle.compose.collectAsStateWithLifecycle
import de.schatter.android.core.Server
import de.schatter.android.platform.InboxEntry
import de.schatter.android.platform.InboxKind
import de.schatter.android.ui.Place
import de.schatter.android.ui.Words
import de.schatter.android.ui.app
import de.schatter.android.ui.parts.Avatar
import de.schatter.android.ui.parts.Bar
import de.schatter.android.ui.parts.Button
import de.schatter.android.ui.parts.Dot
import de.schatter.android.ui.parts.IconButton
import de.schatter.android.ui.parts.Kind
import de.schatter.android.ui.parts.Say
import de.schatter.android.ui.parts.press
import de.schatter.android.ui.t
import de.schatter.android.ui.theme.*
import java.text.SimpleDateFormat
import java.time.Instant
import java.time.LocalDate
import java.time.ZoneId
import java.util.Date

/** The bell: what was said to us, or done to what we wrote, on every server (client/src/components/Inbox.svelte). */
@Composable
fun InboxPage() = Column(Modifier.fillMaxSize().safeDrawingPadding()) {
    val app = app
    val servers by app.core.servers.collectAsStateWithLifecycle()
    val settings by app.store.settings.collectAsStateWithLifecycle()
    val inbox = app.inbox
    Bar {
        IconButton("left", t("android.back"), app.nav::back)
        Say(t("chat.inbox.title"), Modifier.weight(1f).padding(start = S1), BodyStrong, lines = 1)
        IconButton("sliders", t("android.notify.phone"), { app.nav.up(Place.Notify) })
    }
    Row(Modifier.fillMaxWidth().padding(horizontal = S1), Arrangement.SpaceBetween) {
        Button(t("chat.inbox.readAll"), app.notifier::readAll, kind = Kind.QUIET, enabled = inbox.unread > 0)
        Button(t("chat.inbox.clear"), app.notifier::clear, kind = Kind.QUIET, enabled = inbox.entries.isNotEmpty())
    }
    if (inbox.entries.isEmpty()) Say(t("chat.inbox.empty"), Modifier.padding(horizontal = S5, vertical = S4), color = look.text3)
    else LazyColumn(Modifier.fillMaxWidth().weight(1f).padding(horizontal = S2)) {
        items(inbox.entries, key = InboxEntry::key) { e -> Entry(e, servers.firstOrNull { it.address == e.base }, settings.faces) { app.notifier.open(e) } }
    }
}

@Composable
private fun Entry(e: InboxEntry, server: Server?, faces: Boolean, onOpen: () -> Unit) {
    val name = server?.nameOf(e.from) ?: e.from.take(8)
    val what = when (e.kind) {
        InboxKind.MENTION -> t("chat.inbox.mention", "name" to name)
        InboxKind.DM -> t("chat.inbox.dm", "name" to name)
        InboxKind.POKE -> t("chat.inbox.poke", "name" to name)
        InboxKind.REACTION -> t("chat.inbox.reaction", "name" to name, "emoji" to e.emoji)
    }
    Row(
        Modifier.fillMaxWidth().press(onOpen).heightIn(min = Touch).padding(horizontal = S3, vertical = S3),
        Arrangement.spacedBy(S3),
    ) {
        Avatar(server, e.from, 36.dp, faces = faces)
        Column(Modifier.weight(1f), Arrangement.spacedBy(2.dp)) {
            Say(what, style = BodyStrong, color = if (e.read) look.text2 else look.text, lines = 2)
            Say(listOfNotNull(where(e, server), moment(e.at)).joinToString(" · "), style = Small, color = look.text3, lines = 2)
            if (e.text.isNotEmpty()) Say(e.text, style = Small, color = if (e.read) look.text2 else look.text, lines = 2)
        }
        if (!e.read) t("chat.inbox.unreadMark").let { mark -> Dot(Modifier.padding(top = S2).semantics { contentDescription = mark }) }
    }
}

@Composable
private fun where(e: InboxEntry, server: Server?): String? = when {
    server == null -> null
    e.kind == InboxKind.POKE -> t("chat.inbox.onServer", "server" to server.name)
    server.dm(e.channel) != null -> t("core.notify.inDm", "server" to server.name)
    else -> t("core.notify.inChannel", "channel" to (server.channel(e.channel)?.name ?: "…"), "server" to server.name)
}

/** The time; of another day, the day too. */
private fun moment(at: Long): String {
    val today = Instant.ofEpochMilli(at).atZone(ZoneId.systemDefault()).toLocalDate() == LocalDate.now()
    return SimpleDateFormat(DateFormat.getBestDateTimePattern(Words.locale, if (today) "jjmm" else "dMMMjjmm"), Words.locale).format(Date(at))
}
