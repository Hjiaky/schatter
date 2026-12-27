package de.schatter.android.ui.setup

import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.BoxScope
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.text.KeyboardActions
import androidx.compose.foundation.text.KeyboardOptions
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.setValue
import androidx.compose.ui.Modifier
import androidx.compose.ui.text.input.ImeAction
import androidx.compose.ui.text.input.KeyboardType
import de.schatter.android.core.InFile
import de.schatter.android.core.Own
import de.schatter.android.core.Said
import de.schatter.android.ui.app
import de.schatter.android.ui.parts.Button
import de.schatter.android.ui.parts.Field
import de.schatter.android.ui.parts.Kind
import de.schatter.android.ui.parts.Say
import de.schatter.android.ui.parts.Sheet
import de.schatter.android.ui.parts.SheetBody
import de.schatter.android.ui.parts.Toggle
import de.schatter.android.ui.t
import de.schatter.android.ui.theme.*
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.launch
import kotlinx.coroutines.withContext
import java.text.Normalizer

// An identity as a file, with a password on it or without: IdentityExport.svelte and
// IdentityUnlock.svelte of the web client, in the same words. A password is held only while its
// sheet is up: never saved with the screen, never logged.

private fun wordsOf(e: Throwable) = t((e as? Said)?.key ?: "core.identity.damaged")

/** Keys for a password: nothing the keyboard should learn or finish. */
private fun keys(action: ImeAction) = KeyboardOptions(autoCorrectEnabled = false, keyboardType = KeyboardType.Password, imeAction = action)

/** Asks how [own] goes into a file and hands the file to [run]. */
@Composable
internal fun BoxScope.ExportIdentitySheet(own: Own, run: (String) -> Unit) {
    val app = app
    val scope = rememberCoroutineScope()
    var protect by remember { mutableStateOf(true) }
    var one by remember { mutableStateOf("") }
    var two by remember { mutableStateOf("") }
    var wrong by remember { mutableStateOf<String?>(null) }
    var busy by remember { mutableStateOf(false) }
    fun go() {
        if (busy) return
        // Compared as they are made into the key: the same letter typed two ways is the same.
        fun same(a: String) = Normalizer.normalize(a, Normalizer.Form.NFKC)
        if (protect && same(one) != same(two)) {
            wrong = t("settings.identity.passwordDiffers")
            return
        }
        busy = true
        wrong = null
        scope.launch {
            val file = withContext(Dispatchers.Default) {
                if (protect) app.core.lockIdentity(own, one) else app.core.exportIdentity(own)?.let { Result.success(it) } ?: Result.failure(Said("core.identity.damaged"))
            }
            busy = false
            file.onSuccess { app.nav.down(); run(it) }.onFailure { wrong = wordsOf(it) }
        }
    }
    Sheet(app.nav::down, t("settings.identity.exportTitle", "name" to own.name.ifBlank { t("settings.identity.unnamed") })) {
        SheetBody {
            Say(t("settings.identity.exportBody"), style = Small, color = look.text2)
            Toggle(t("settings.identity.protect"), protect, { protect = it; wrong = null }, enabled = !busy)
            if (protect) {
                Field(one, { one = it; wrong = null }, label = t("settings.identity.password"), keyboard = keys(ImeAction.Next), enabled = !busy, secret = true)
                Field(
                    two, { two = it; wrong = null }, label = t("settings.identity.passwordAgain"), keyboard = keys(ImeAction.Done),
                    actions = KeyboardActions(onDone = { go() }), enabled = !busy, secret = true,
                )
            }
            Say(t(if (protect) "settings.identity.passwordLost" else "settings.identity.unprotected"), style = Small, color = look.text3)
            wrong?.let { Wrong(it) }
            Answer(t(if (busy) "settings.identity.locking" else "android.settings.identity.exportGo"), !busy, ::go)
        }
    }
}

/** Asks for the password of [file] and hands who is in it to [run]. */
@Composable
internal fun BoxScope.UnlockIdentitySheet(file: InFile.Locked, run: (Own) -> Unit) {
    val app = app
    val scope = rememberCoroutineScope()
    var password by remember { mutableStateOf("") }
    var wrong by remember { mutableStateOf<String?>(null) }
    var busy by remember { mutableStateOf(false) }
    fun go() {
        if (busy || password.isEmpty()) return
        busy = true
        wrong = null
        scope.launch {
            val opened = withContext(Dispatchers.Default) { app.core.unlockIdentity(file, password) }
            busy = false
            // To be tried again as often as wanted: the file is on their own phone.
            opened.onSuccess { app.nav.down(); run(it) }.onFailure { wrong = wordsOf(it) }
        }
    }
    Sheet(app.nav::down, t("settings.identity.unlockTitle")) {
        SheetBody {
            Say(t("settings.identity.unlockBody", "name" to file.name.ifBlank { t("settings.identity.unnamed") }), style = Small, color = look.text2)
            Field(
                password, { password = it; wrong = null }, label = t("settings.identity.password"), keyboard = keys(ImeAction.Done),
                actions = KeyboardActions(onDone = { go() }), enabled = !busy, secret = true,
            )
            wrong?.let { Wrong(it) }
            Say(t("settings.identity.unlockLost"), style = Small, color = look.text3)
            Answer(t(if (busy) "settings.identity.unlocking" else "settings.identity.unlock"), !busy && password.isNotEmpty(), ::go)
        }
    }
}

@Composable
private fun Answer(go: String, can: Boolean, act: () -> Unit) {
    val nav = app.nav
    Row(Modifier.fillMaxWidth(), Arrangement.spacedBy(S3)) {
        Button(t("common.cancel"), nav::down, Modifier.weight(1f))
        Button(go, act, Modifier.weight(1f), Kind.PRIMARY, enabled = can)
    }
}
