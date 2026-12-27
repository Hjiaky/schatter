package de.schatter.android.ui.setup

import android.content.Context
import android.net.Uri
import androidx.activity.compose.rememberLauncherForActivityResult
import androidx.activity.result.contract.ActivityResultContracts
import androidx.compose.foundation.Image
import androidx.compose.foundation.background
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.safeDrawingPadding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.widthIn
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.foundation.text.KeyboardActions
import androidx.compose.foundation.text.KeyboardOptions
import androidx.compose.foundation.verticalScroll
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.res.painterResource
import androidx.compose.ui.semantics.LiveRegionMode
import androidx.compose.ui.semantics.heading
import androidx.compose.ui.semantics.liveRegion
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.input.ImeAction
import androidx.compose.ui.text.input.KeyboardCapitalization
import androidx.compose.ui.unit.dp
import de.schatter.android.AppState
import de.schatter.android.R
import de.schatter.android.core.InFile
import de.schatter.android.core.Own
import de.schatter.android.core.Said
import de.schatter.android.ui.NAME_FIELD
import de.schatter.android.ui.NAME_MOST
import de.schatter.android.ui.Place
import de.schatter.android.ui.app
import de.schatter.android.ui.cleanName
import de.schatter.android.ui.fingerprint
import de.schatter.android.ui.nameError
import de.schatter.android.ui.nameProblem
import de.schatter.android.ui.parts.Button
import de.schatter.android.ui.parts.Field
import de.schatter.android.ui.parts.Kind
import de.schatter.android.ui.parts.Say
import de.schatter.android.ui.t
import de.schatter.android.ui.theme.*
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.launch
import kotlinx.coroutines.withContext
import java.io.InputStream

/** Larger than this, a file is not read to see whether it is an identity: one is a few hundred bytes. */
private const val IDENTITY_MOST = 64 * 1024

/** The first start: a name, and a key is made, or taken from a file (client/src/components/Welcome.svelte). */
@Composable
fun Welcome() {
    val app = app
    var name by rememberSaveable { mutableStateOf("") }
    var taken by remember { mutableStateOf(app.store.taken) }
    var wrong by remember { mutableStateOf<String?>(null) }
    var unreadable by remember { mutableStateOf(app.store.unreadable) }
    // What a server would refuse is said here, while it can still be changed.
    val problem = if (name.isBlank()) null else nameError(cleanName(name), NAME_MOST)
    val scope = rememberCoroutineScope()
    val context = app.context
    val choose = rememberLauncherForActivityResult(ActivityResultContracts.OpenDocument()) { uri ->
        if (uri != null) scope.launch {
            wrong = app.takeIdentity(withContext(Dispatchers.IO) { read(context, uri) }) { taken = app.store.taken }
        }
    }
    val go = { if (name.isNotBlank() && problem == null) wrong = app.begin(name) }

    Box(Modifier.fillMaxSize().safeDrawingPadding(), Alignment.Center) {
        Column(
            Modifier.verticalScroll(rememberScrollState()).padding(horizontal = S5, vertical = S6).widthIn(max = 360.dp).fillMaxWidth(),
            Arrangement.spacedBy(S4),
        ) {
            Image(painterResource(R.drawable.mark), null, Modifier.size(48.dp))
            Say("Schatter", Modifier.padding(bottom = S4).semantics { heading() }, Large)
            if (unreadable) Unreadable {
                app.readIdentities()
                unreadable = app.store.unreadable
            }
            Field(
                name, { name = it.take(NAME_FIELD); wrong = null }, label = t("sidebar.welcome.name"),
                keyboard = KeyboardOptions(KeyboardCapitalization.Words, autoCorrectEnabled = false, imeAction = ImeAction.Go),
                actions = KeyboardActions(onGo = { go() }),
            )
            problem?.let { Wrong(it) }
            Button(t("sidebar.welcome.continue"), go, Modifier.fillMaxWidth(), Kind.PRIMARY, enabled = name.isNotBlank() && problem == null)
            val own = taken
            Say(
                if (own != null) t("sidebar.welcome.taken", "key" to fingerprint(own.id)) else t("sidebar.welcome.hint"),
                Modifier.semantics { liveRegion = LiveRegionMode.Polite }, Small, look.text3,
            )
            Button(
                t("sidebar.welcome.file"),
                // Files of ours have an ending no phone knows a type for, so all of them are offered.
                { runCatching { choose.launch(arrayOf("*/*")) }.onFailure { wrong = t("android.file.noChooser") } },
                Modifier.fillMaxWidth(), Kind.QUIET,
            )
            wrong?.let { Wrong(it) }
        }
    }
}

/** What went wrong, read out as it comes. */
@Composable
internal fun Wrong(text: String) =
    Say(text, Modifier.semantics { liveRegion = LiveRegionMode.Assertive }, Small, look.danger)

/** An identity is kept that does not open: said before a new one is made, and it can be tried again. */
@Composable
private fun Unreadable(onAgain: () -> Unit) = Column(
    Modifier.fillMaxWidth().clip(RoundedCornerShape(Radius)).background(look.dangerSoft).padding(S4),
    Arrangement.spacedBy(S3),
) {
    Say(t("core.identity.setAsideTitle"), Modifier.semantics { heading() }, BodyStrong)
    Say(t("android.identity.setAside"), style = Small)
    Button(t("sidebar.conn.tryAgain"), onAgain)
}

/** Starts as [typed], with the key out of a file if there is one, or a new one. What went wrong, or null. */
internal fun AppState.begin(typed: String): String? {
    val clean = cleanName(typed)
    nameError(clean, NAME_MOST)?.let { return it }
    val own = store.taken?.copy(name = clean) ?: core.newIdentity(clean).getOrElse { return t((it as? Said)?.key ?: "core.identity.damaged") }
    store.taken = null
    setIdentities(listOf(own))
    return null
}

/**
 * Takes the identity in a file, once its password was asked for, if it has one: one with a name
 * starts at once, one without is asked for it ([de.schatter.android.platform.Store.taken]). What is
 * wrong with it, or null. [then]: it was taken.
 */
internal fun AppState.takeIdentity(file: String?, then: () -> Unit = {}): String? {
    fun take(own: Own) {
        if (nameProblem(own.name, NAME_MOST) == null) {
            store.taken = null
            setIdentities(listOf(own))
        } else {
            store.taken = own
        }
        then()
    }
    val found = file?.let(core::importIdentity)?.getOrElse { return t((it as? Said)?.key ?: "core.identity.notFile") }
        ?: return t("core.identity.notFile")
    when (found) {
        is InFile.Open -> take(found.own)
        is InFile.Locked -> nav.up(Place.UnlockIdentity(found, ::take))
    }
    return null
}

/** The text of a file, or null where it is too long to be an identity or cannot be read. */
private fun read(context: Context, uri: Uri): String? = try {
    context.contentResolver.openInputStream(uri)?.use(::readIdentity)
} catch (_: Exception) {
    null
}

internal fun readIdentity(from: InputStream): String? {
    val bytes = ByteArray(IDENTITY_MOST + 1)
    var n = 0
    while (n < bytes.size) {
        val more = from.read(bytes, n, bytes.size - n)
        if (more < 0) break
        n += more
    }
    return if (n > IDENTITY_MOST) null else String(bytes, 0, n)
}
