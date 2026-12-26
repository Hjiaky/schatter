package de.schatter.android.ui.settings

import android.Manifest
import android.content.Context
import android.content.Intent
import android.os.Build
import android.provider.Settings.ACTION_APP_NOTIFICATION_SETTINGS
import android.provider.Settings.EXTRA_APP_PACKAGE
import androidx.activity.compose.LocalActivity
import androidx.activity.compose.rememberLauncherForActivityResult
import androidx.activity.result.contract.ActivityResultContracts.RequestPermission
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.BoxScope
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.padding
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableIntStateOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.semantics.selected
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.semantics.stateDescription
import androidx.compose.ui.unit.dp
import androidx.core.app.NotificationManagerCompat
import androidx.lifecycle.compose.LifecycleResumeEffect
import androidx.lifecycle.compose.collectAsStateWithLifecycle
import de.schatter.android.core.Channel
import de.schatter.android.core.ChannelKind
import de.schatter.android.core.Server
import de.schatter.android.platform.hasChat
import de.schatter.android.ui.Place
import de.schatter.android.ui.app
import de.schatter.android.ui.parts.Button
import de.schatter.android.ui.parts.Icon
import de.schatter.android.ui.parts.Kind
import de.schatter.android.ui.parts.Label
import de.schatter.android.ui.parts.Say
import de.schatter.android.ui.parts.Sheet
import de.schatter.android.ui.parts.SheetBody
import de.schatter.android.ui.parts.Toggle
import de.schatter.android.ui.parts.press
import de.schatter.android.ui.t
import de.schatter.android.ui.theme.*
import kotlinx.serialization.json.put

// ------------------------------------------------- levels, which a server keeps

private val LEVELS = listOf("all" to "dialogs.notify.all", "mentions" to "dialogs.notify.mentions", "none" to "dialogs.notify.none")
/** In a conversation every message is meant for us: there is nothing between all and nothing. */
private val DM_LEVELS = listOf("all" to "dialogs.notify.all", "none" to "dialogs.notify.none")

/**
 * When to notify: for a server and each of its channels, or for one [channel] or conversation
 * alone (client/src/components/Dialogs.svelte, `notifications`).
 */
@Composable
fun BoxScope.NotificationsSheet(server: String, channel: String?) {
    val app = app
    val servers by app.core.servers.collectAsStateWithLifecycle()
    val s = servers.firstOrNull { it.address == server }
    fun set(scope: String, level: String?) = app.core.ask(server, "notify_set") { put("scope", scope); put("level", level) }
    Sheet(app.nav::down, t("dialogs.notify.title")) {
        SheetBody {
            if (s == null) return@SheetBody
            val usual = listOf<Pair<String?, String>>(null to "dialogs.notify.sameAsServer") + LEVELS
            val dm = channel?.let(s::dm)
            val one = channel?.let(s::channel)
            when {
                dm != null -> {
                    Label(s.nameOf(dm.peer))
                    Levels(DM_LEVELS, s.prefs[channel].takeIf { it == "none" } ?: "all", s.ready) { set(channel, it) }
                }
                one != null -> {
                    Label(nameOf(one))
                    Levels(usual, s.prefs[channel], s.ready) { set(channel, it) }
                }
                else -> {
                    Say(t("dialogs.notify.lead", "name" to s.name), style = Small, color = look.text2)
                    Label(t("dialogs.notify.serverLabel"))
                    Levels(LEVELS, s.prefs["server"] ?: "mentions", s.ready) { set("server", it) }
                    if (s.has("dm")) Toggle(t("dialogs.notify.dmOpen"), s.dmOpen, { on -> app.core.ask(server, "dm_policy") { put("allow", if (on) "everyone" else "nobody") } }, enabled = s.ready)
                    ChannelLevels(s, usual, ::set)
                }
            }
        }
    }
}

@Composable
private fun nameOf(c: Channel) = if (c.kind == ChannelKind.VOICE) t("dialogs.notify.voiceChannel", "name" to c.name) else "# ${c.name}"

/** Every channel with its level; pressed, it unfolds what there is to choose. */
@Composable
private fun ChannelLevels(s: Server, usual: List<Pair<String?, String>>, set: (String, String?) -> Unit) = Column {
    var open by remember { mutableStateOf<String?>(null) }
    val there = s.channels.filter { s.hasChat(it.id) }
    for (c in there.filter { it.kind == ChannelKind.TEXT } + there.filter { it.kind == ChannelKind.VOICE }) {
        val now = t(usual.firstOrNull { it.first == s.prefs[c.id] }?.second ?: usual[0].second)
        Row(
            Modifier.fillMaxWidth().press({ open = if (open == c.id) null else c.id }).semantics { stateDescription = now }.heightIn(min = Touch).padding(vertical = S2),
            Arrangement.spacedBy(S3), Alignment.CenterVertically,
        ) {
            Say(nameOf(c), Modifier.weight(1f), lines = 1)
            Say(now, style = Small, color = look.text3, lines = 1)
            Icon("chevron", size = 16.dp, color = look.text3)
        }
        if (open == c.id) Column(Modifier.padding(start = S4, bottom = S3)) { Levels(usual, s.prefs[c.id], s.ready) { set(c.id, it) } }
    }
}

/** One of a few, each on a line of its own. What is marked is what the server keeps, not what was pressed. */
@Composable
private fun <T> Levels(options: List<Pair<T, String>>, chosen: T, enabled: Boolean, onChoose: (T) -> Unit) = Column {
    for ((level, words) in options) {
        val on = level == chosen
        Row(
            Modifier.fillMaxWidth().press({ if (!on) onChoose(level) }, enabled, role = Role.RadioButton).semantics { selected = on }.heightIn(min = Touch),
            Arrangement.spacedBy(S3), Alignment.CenterVertically,
        ) {
            Say(t(words), Modifier.weight(1f), if (on) BodyStrong else Body, if (on) look.text else look.text2)
            if (on) Icon("check", color = look.accent)
        }
    }
}

// ------------------------------------------------------------- this phone

/** What this phone does, whatever the server: from the bell, and a part of the settings ("Messages"). */
@Composable
fun BoxScope.NotifySheet() = Sheet(app.nav::down, t("android.notify.phone")) { SheetBody { NotifySettings() } }

/** The settings of notifications on this phone: for the sheet of the bell, and for the page of settings. */
@Composable
fun NotifySettings() = Column(verticalArrangement = Arrangement.spacedBy(S2)) {
    val app = app
    val context = LocalContext.current
    val settings by app.store.settings.collectAsStateWithLifecycle()
    val allowed = rememberAllowed()
    Toggle(t("android.notify.on"), settings.notifications, { on ->
        app.store.set { it.copy(notifications = on) }
        if (on && !allowed.yes) allowed.ask()
    })
    if (settings.notifications && !allowed.yes) {
        Say(t("android.notify.denied"), style = Small, color = look.text3)
        Button(t("android.notify.allow"), allowed.ask, Modifier.fillMaxWidth(), Kind.PRIMARY)
    }
    Toggle(t("settings.messages.preview"), settings.notifyPreview, { on -> app.store.set { it.copy(notifyPreview = on) } }, enabled = settings.notifications)
    Toggle(t("settings.messages.reactions"), settings.notifyReactions, { on -> app.store.set { it.copy(notifyReactions = on) } }, enabled = settings.notifications)
    Toggle(t("sidebar.user.dndOn"), settings.dnd, { on -> app.store.set { it.copy(dnd = on) } })
    Toggle(
        t("android.stay.title"), settings.stayConnected, { on ->
            app.store.set { it.copy(stayConnected = on) }
            if (on && settings.notifications && !allowed.yes) allowed.ask()
        },
        hint = t(if (settings.stayConnected) "android.stay.onHint" else "android.stay.offHint"),
    )
    if (settings.stayConnected && !allowed.spared) {
        Say(t("android.stay.battery"), style = Small, color = look.text3)
        Button(t("android.stay.spare"), { app.connected.askToBeSpared(context) }, Modifier.fillMaxWidth())
    }
    Button(t("android.notify.system"), { openSystem(context) }, Modifier.fillMaxWidth(), Kind.QUIET)
}

/** Told once, when someone wrote while the app was closed: how that is, and what can be done about it. */
@Composable
fun BoxScope.WhileAwaySheet() {
    val app = app
    val allowed = rememberAllowed()
    Sheet(app.nav::down, t("android.away.title")) {
        SheetBody {
            Say(t("android.away.lead"), color = look.text2)
            Choice(t("android.away.stay"), t("android.away.stayHint"), Kind.PRIMARY) {
                app.store.set { it.copy(stayConnected = true, notifications = true) }
                if (!allowed.yes) allowed.ask()
                // There it says what else holds the app back.
                app.nav.instead(Place.Notify)
            }
            Choice(t("android.away.leave"), t("android.away.leaveHint"), Kind.PLAIN, app.nav::down)
            Say(t("android.away.later"), style = Small, color = look.text3)
        }
    }
}

@Composable
private fun Choice(text: String, hint: String, kind: Kind, onClick: () -> Unit) = Column(verticalArrangement = Arrangement.spacedBy(S2)) {
    Button(text, onClick, Modifier.fillMaxWidth(), kind)
    Say(hint, style = Small, color = look.text3)
}

private class Allowed(val yes: Boolean, val spared: Boolean, val ask: () -> Unit)

/** What Android allows this app, looked at again whenever the person comes back from where they can change it. */
@Composable
private fun rememberAllowed(): Allowed {
    val app = app
    val context = LocalContext.current
    var looked by remember { mutableIntStateOf(0) }
    LifecycleResumeEffect(Unit) {
        looked++
        onPauseOrDispose { }
    }
    val activity = LocalActivity.current
    fun refused() = activity != null && Build.VERSION.SDK_INT >= 33 && activity.shouldShowRequestPermissionRationale(Manifest.permission.POST_NOTIFICATIONS)
    var before by remember { mutableStateOf(false) }
    val launcher = rememberLauncherForActivityResult(RequestPermission()) { yes ->
        looked++
        // Refused for good, Android asks no more and answers by itself: then its own settings are the only way.
        if (!yes && !before && !refused()) openSystem(context)
    }
    return remember(looked) {
        Allowed(NotificationManagerCompat.from(context).areNotificationsEnabled(), app.connected.spared) {
            before = refused()
            if (Build.VERSION.SDK_INT >= 33) launcher.launch(Manifest.permission.POST_NOTIFICATIONS) else openSystem(context)
        }
    }
}

private fun openSystem(context: Context) = try {
    context.startActivity(Intent(ACTION_APP_NOTIFICATION_SETTINGS).putExtra(EXTRA_APP_PACKAGE, context.packageName))
} catch (_: RuntimeException) {
    // A phone without that page.
}
