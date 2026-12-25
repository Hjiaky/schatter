package de.schatter.android.ui.setup

import android.content.ClipboardManager
import android.content.pm.PackageManager
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.BoxScope
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.FlowRow
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.selection.selectableGroup
import androidx.compose.foundation.text.KeyboardActions
import androidx.compose.foundation.text.KeyboardOptions
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.semantics.selected
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.input.ImeAction
import androidx.compose.ui.text.input.KeyboardType
import androidx.compose.ui.unit.dp
import androidx.lifecycle.compose.collectAsStateWithLifecycle
import de.schatter.android.AppState
import de.schatter.android.core.Own
import de.schatter.android.core.Said
import de.schatter.android.ui.Nav
import de.schatter.android.ui.app
import de.schatter.android.ui.fingerprint
import de.schatter.android.ui.parts.Avatar
import de.schatter.android.ui.parts.Button
import de.schatter.android.ui.parts.Field
import de.schatter.android.ui.parts.Icon
import de.schatter.android.ui.parts.Kind
import de.schatter.android.ui.parts.Label
import de.schatter.android.ui.parts.Say
import de.schatter.android.ui.parts.Sheet
import de.schatter.android.ui.parts.SheetBody
import de.schatter.android.ui.parts.press
import de.schatter.android.ui.t
import de.schatter.android.ui.theme.*

/** The longest text looked through for a link. */
private const val MOST = 4000

/**
 * An address or an invite link: typed, pasted, shared to the app or read from a QR code
 * (client/src/components/Dialogs.svelte, `add-server`). Whatever brought it only fills the field:
 * nobody goes to a server without having pressed the button under what it gets to see.
 */
@Composable
fun BoxScope.AddServerSheet() {
    val app = app
    val identities by app.identities.collectAsStateWithLifecycle()
    var text by rememberSaveable { mutableStateOf(app.nav.shared?.let(app::linkIn).orEmpty().also { app.nav.shared = null }) }
    var wrong by remember { mutableStateOf<String?>(null) }
    var who by rememberSaveable { mutableStateOf<String?>(null) }
    var scanning by remember { mutableStateOf(false) }
    val take = { found: String -> text = app.linkIn(found); wrong = null }
    val add = {
        wrong = app.addServer(text, who)
        if (wrong == null) app.nav.down()
    }
    Sheet(app.nav::down, t("dialogs.addServer.title")) {
        SheetBody {
            if (scanning) {
                Scan({ scanning = false; take(it) }, { app.core.link(it).isSuccess }, { scanning = false })
                return@SheetBody
            }
            Field(
                text, { text = it.take(MOST); wrong = null }, label = t("dialogs.addServer.label"), placeholder = "chat.example.org",
                keyboard = KeyboardOptions(autoCorrectEnabled = false, keyboardType = KeyboardType.Uri, imeAction = ImeAction.Go),
                actions = KeyboardActions(onGo = { if (text.isNotBlank()) add() }),
            )
            FlowRow(Modifier.fillMaxWidth(), Arrangement.spacedBy(S3), Arrangement.spacedBy(S3)) {
                Button(t("android.add.paste"), {
                    val clip = app.context.getSystemService(ClipboardManager::class.java)?.primaryClip
                    val found = clip?.takeIf { it.itemCount > 0 }?.getItemAt(0)?.coerceToText(app.context)?.toString()
                    if (found.isNullOrBlank()) wrong = "android.add.nothing" else take(found)
                })
                if (remember { app.context.packageManager.hasSystemFeature(PackageManager.FEATURE_CAMERA_ANY) }) {
                    Button(t("android.scan.start"), { scanning = true; wrong = null })
                }
            }
            if (identities.size > 1) Identities(identities, who ?: identities.first().id) { who = it }
            Say(t("dialogs.addServer.sees"), style = Small, color = look.text3)
            wrong?.let { Wrong(t(it)) }
            Button(t("common.add"), add, Modifier.fillMaxWidth(), Kind.PRIMARY, enabled = text.isNotBlank())
        }
    }
}

/** Which of one's identities goes there. */
@Composable
private fun Identities(all: List<Own>, chosen: String, onChoose: (String) -> Unit) = Column(Modifier.selectableGroup()) {
    Label(t("android.add.who"), Modifier.padding(bottom = S2))
    for (own in all) {
        val on = own.id == chosen
        Row(
            Modifier.fillMaxWidth().press({ onChoose(own.id) }, ground = if (on) look.fill else look.surface, role = Role.RadioButton)
                .semantics { selected = on }.heightIn(min = 52.dp).padding(horizontal = S3, vertical = S2),
            Arrangement.spacedBy(S3), Alignment.CenterVertically,
        ) {
            Avatar(null, own.id, 32.dp)
            Column(Modifier.weight(1f)) {
                Say(own.name, lines = 1)
                Say(fingerprint(own.id), style = Mono, color = look.text3)
            }
            if (on) Icon("check", color = look.accent)
        }
    }
}

private val WRAPPED = charArrayOf('<', '>', '(', ')', '[', ']', '"', '\'', '“', '”', '„', '«', '»', '‘', '’', ',', '.', ';', ':', '!', '?', '*')

/**
 * The link in a text that says more ("Come over: https://…"), as it is shared or copied from
 * another app: an invite before any other. A text without one is given back as it is.
 */
internal fun AppState.linkIn(text: String): String {
    val whole = text.take(MOST).trim()
    val links = whole.split(Regex("\\s+")).map { it.trim(*WRAPPED) }.filter { "://" in it && core.link(it).isSuccess }
    return links.firstOrNull { core.link(it).getOrNull()?.run { invite != null || claim != null } == true } ?: links.firstOrNull() ?: whole
}

/**
 * Goes to the server [text] names, as [who] (null: as before, or as the first identity). A key of
 * the words saying why not, or null. One that is there already is only shown, or tried again.
 */
internal fun AppState.addServer(text: String, who: String? = null): String? {
    val link = core.link(text).getOrElse { return (it as? Said)?.key ?: "core.add.notAddress" }
    val known = core.server(link.address)
    if (known?.ready == true && (who == null || who == known.me?.id)) show(link.address)
    else join(link.address, link.invite, link.claim, who)
    nav.drawer = Nav.Drawer.NONE
    return null
}
