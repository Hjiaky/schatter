package de.schatter.android.ui.settings

import de.schatter.android.ui.cards.SkinBand
import de.schatter.android.ui.cards.cardArt
import android.content.ActivityNotFoundException
import android.content.ClipData
import android.content.ClipboardManager
import android.content.Context
import android.graphics.BitmapFactory
import android.net.Uri
import androidx.activity.compose.ManagedActivityResultLauncher
import androidx.activity.compose.rememberLauncherForActivityResult
import androidx.activity.result.PickVisualMediaRequest
import androidx.activity.result.contract.ActivityResultContracts
import androidx.compose.foundation.Image
import androidx.compose.foundation.background
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.FlowRow
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.aspectRatio
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.widthIn
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.foundation.shape.RoundedCornerShape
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
import androidx.compose.ui.draw.clip
import androidx.compose.ui.graphics.ImageBitmap
import androidx.compose.ui.graphics.asImageBitmap
import androidx.compose.ui.layout.ContentScale
import androidx.compose.ui.semantics.LiveRegionMode
import androidx.compose.ui.semantics.liveRegion
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.input.ImeAction
import androidx.compose.ui.text.input.KeyboardCapitalization
import androidx.compose.ui.unit.Dp
import androidx.compose.ui.unit.dp
import androidx.lifecycle.compose.collectAsStateWithLifecycle
import de.schatter.android.AppState
import de.schatter.android.MAX_IDENTITIES
import de.schatter.android.core.InFile
import de.schatter.android.core.Member
import de.schatter.android.core.Own
import de.schatter.android.core.Said
import de.schatter.android.core.Server
import de.schatter.android.fileNameOf
import de.schatter.android.forgetIdentity
import de.schatter.android.keepIdentity
import de.schatter.android.nameLimit
import de.schatter.android.platform.NoPicture
import de.schatter.android.platform.OwnPictures
import de.schatter.android.platform.prepareAvatar
import de.schatter.android.platform.prepareCard
import de.schatter.android.rename
import de.schatter.android.ui.NAME_MOST
import de.schatter.android.ui.Place
import de.schatter.android.ui.app
import de.schatter.android.ui.cleanName
import de.schatter.android.ui.fingerprint
import de.schatter.android.ui.nameProblem
import de.schatter.android.ui.parts.Avatar
import de.schatter.android.ui.parts.Button
import de.schatter.android.ui.parts.Field
import de.schatter.android.ui.parts.Kind
import de.schatter.android.ui.parts.Label
import de.schatter.android.ui.parts.Say
import de.schatter.android.ui.parts.Toggle
import de.schatter.android.ui.parts.picture
import de.schatter.android.ui.t
import de.schatter.android.ui.tn
import de.schatter.android.ui.theme.*
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.launch
import kotlinx.coroutines.withContext
import java.io.IOException

/** What was done, or why it was not. */
private data class Note(val text: String, val wrong: Boolean = false)

@Composable
private fun Told(note: Note?) {
    if (note == null) return
    val live = Modifier.semantics { liveRegion = LiveRegionMode.Polite }
    if (note.wrong) Wrong(note.text, live) else Say(note.text, live, Small, look.text2)
}

@Composable
internal fun nameOf(own: Own): String = own.name.ifBlank { t("settings.identity.unnamed") }

/** The profile of an identity; [id] null: of the one the server on the screen knows, with the others below it. */
@Composable
internal fun ProfilePage(id: String?) {
    val app = app
    val identities by app.identities.collectAsStateWithLifecycle()
    val servers by app.core.servers.collectAsStateWithLifecycle()
    val own = identities.firstOrNull { it.id == id } ?: (if (id == null) app.nav.server?.let(app::goesTo) ?: identities.firstOrNull() else null)
    // Forgotten while its page was open: the way back is all that is left.
    if (own == null) return SettingsFrame(t("settings.tab.profile")) { }
    val on = servers.filter { it.ready && it.me?.id == own.id }
    SettingsFrame(if (id == null) t("settings.tab.profile") else nameOf(own)) {
        Section { NameField(own) }
        Section { PictureChoice(own, on) }
        CardChoice(own, on)
        IdentityFile(own, identities.size > 1)
        on.filter { it.has("mls") }.let { all -> for (s in all) DevicesSection(s, all.size > 1) }
        if (identities.size > 1) Goes(own, identities.first(), servers)
        if (id == null) Identities(own, identities, servers)
        else if (own.id != identities.first().id) Forget(own, identities.first())
    }
}

@Composable
private fun NameField(own: Own) {
    val app = app
    var name by rememberSaveable(own.id, own.name) { mutableStateOf(own.name) }
    val clean = cleanName(name)
    val changed = clean.isNotEmpty() && clean != own.name
    val most = app.nameLimit(own.id)
    val problem = if (changed) nameProblem(clean, most) else null
    fun save() { if (changed && problem == null && !app.rename(own.id, name)) app.nav.remark = "android.settings.identity.locked" }
    Column(verticalArrangement = Arrangement.spacedBy(S2)) {
        Field(
            name, { name = it.take(200) }, label = t("common.name"),
            keyboard = KeyboardOptions(KeyboardCapitalization.Words, autoCorrectEnabled = false, imeAction = ImeAction.Done),
            actions = KeyboardActions(onDone = { save() }),
        )
        if (problem != null) Wrong(t(problem, "max" to most), Modifier.semantics { liveRegion = LiveRegionMode.Polite })
        if (changed) Button(t("common.save"), ::save, Modifier.fillMaxWidth(), Kind.PRIMARY, enabled = problem == null)
    }
}

// ------------------------------------------------------------------- pictures

/** The most of a file that is read to make a picture of it. */
private const val MOST_READ = 32 * 1024 * 1024

/** What [uri] holds, or null where it is more than [most]. */
private fun read(context: Context, uri: Uri, most: Int): ByteArray? {
    val stream = context.contentResolver.openInputStream(uri) ?: throw IOException()
    // One byte more tells that there is more.
    return stream.use { it.readNBytesUpTo(most + 1) }.takeIf { it.size <= most }
}

/** `readNBytes`, which phones have only since Android 13. */
private fun java.io.InputStream.readNBytesUpTo(most: Int): ByteArray {
    val out = java.io.ByteArrayOutputStream()
    val piece = ByteArray(16 * 1024)
    while (out.size() < most) {
        val n = read(piece, 0, minOf(piece.size, most - out.size()))
        if (n < 0) break
        out.write(piece, 0, n)
    }
    return out.toByteArray()
}

/** Makes a picture of the file at [uri] and wears it. The words for why not, or null. */
private suspend fun AppState.wear(own: Own, what: String, uri: Uri): String? = try {
    val limit = ownPictures.limits(own.id, what)
    val made = withContext(Dispatchers.Default) {
        val file = read(context, uri, MOST_READ) ?: throw NoPicture("core.picture.tooLarge", "size" to MOST_READ / 1024)
        if (what == OwnPictures.AVATAR) prepareAvatar(file, limit) else prepareCard(file, limit)
    }
    ownPictures.set(own.id, what, made)
    null
} catch (e: NoPicture) {
    t(e.key, *e.values)
} catch (_: IOException) {
    t("core.picture.notRead")
} catch (_: SecurityException) {
    t("core.picture.notRead")
}

/** Opens the phone's pictures, for [what] of [own]. */
@Composable
private fun picking(own: Own, what: String, told: (String?) -> Unit): () -> Unit {
    val app = app
    val launcher = rememberLauncherForActivityResult(ActivityResultContracts.PickVisualMedia()) { uri ->
        // In the app's own scope: leaving the page does not undo the choice.
        if (uri != null) app.scope.launch { told(app.wear(own, what, uri)) }
    }
    return {
        told(null)
        open(launcher, PickVisualMediaRequest(ActivityResultContracts.PickVisualMedia.ImageOnly)) { told(it) }
    }
}

/** Asks the system for a file; a phone without an app for it says so instead of ending this one. */
private fun <I> open(launcher: ManagedActivityResultLauncher<I, *>, what: I, wrong: (String) -> Unit) = try {
    launcher.launch(what)
} catch (_: ActivityNotFoundException) {
    wrong(t("android.settings.noPicker"))
}

@Composable
private fun decoded(file: ByteArray?): ImageBitmap? = remember(file) { file?.let { BitmapFactory.decodeByteArray(it, 0, it.size)?.asImageBitmap() } }

/** What an identity looks like: what the server on the screen has of it, else what was chosen here, else its face. */
@Composable
internal fun OwnFace(own: Own, size: Dp) {
    val app = app
    val kept by app.ownPictures.kept.collectAsStateWithLifecycle()
    val servers by app.core.servers.collectAsStateWithLifecycle()
    val here = app.server(servers)?.takeIf { it.me?.id == own.id }
    val shown = picture(here, "avatar", here?.me?.avatar) ?: decoded(kept[own.id]?.avatar)
    if (shown != null) Image(shown, null, Modifier.size(size).clip(CircleShape), contentScale = ContentScale.Crop)
    // It may be on no server that is connected: its name is known all the same.
    else Avatar(Server("", members = mapOf(own.id to Member(own.id, own.name))), own.id, size)
}

@Composable
private fun PictureChoice(own: Own, on: List<Server>) {
    val app = app
    val kept by app.ownPictures.kept.collectAsStateWithLifecycle()
    val identities by app.identities.collectAsStateWithLifecycle()
    var wrong by remember(own.id) { mutableStateOf<String?>(null) }
    val choose = picking(own, OwnPictures.AVATAR) { wrong = it }
    val guest = on.isNotEmpty() && on.all { it.isGuest }
    Row(horizontalArrangement = Arrangement.spacedBy(S4), verticalAlignment = Alignment.CenterVertically) {
        OwnFace(own, 72.dp)
        FlowRow(horizontalArrangement = Arrangement.spacedBy(S2), verticalArrangement = Arrangement.spacedBy(S2)) {
            if (!guest) Button(t("settings.picture.choose"), choose)
            if (kept[own.id]?.avatar != null || on.any { it.me?.avatar != null }) {
                Button(t("common.remove"), { wrong = null; app.scope.launch { app.ownPictures.set(own.id, OwnPictures.AVATAR, null) } }, kind = Kind.QUIET)
            }
        }
    }
    wrong?.let { Told(Note(it, true)) }
    Hint(if (guest) t("settings.picture.guest") else if (identities.size > 1) t("android.settings.pictureHint") else t("settings.picture.hint"))
}

/** The picture behind the top of one's card: chosen, seen, removed, as the picture above; where a server takes one. */
@Composable
private fun CardChoice(own: Own, on: List<Server>) {
    val app = app
    if (on.none { it.takes(OwnPictures.CARD) }) return
    val kept by app.ownPictures.kept.collectAsStateWithLifecycle()
    var wrong by remember(own.id) { mutableStateOf<String?>(null) }
    val choose = picking(own, OwnPictures.CARD) { wrong = it }
    val here = on.firstOrNull { it.address == app.nav.server }
    val shown = picture(here, "card", here?.me?.card) ?: decoded(kept[own.id]?.card)
    val set = shown != null || on.any { it.me?.card != null }
    Section(t("settings.card.title")) {
        Box(
            Modifier.widthIn(max = 400.dp).fillMaxWidth().aspectRatio(300f / 96f).clip(RoundedCornerShape(RadiusS)).background(look.surfaceRail),
        ) {
            if (shown != null) Image(shown, null, Modifier.fillMaxSize(), contentScale = ContentScale.Crop)
            else SkinBand(cardArt(own.id, here?.me?.skin), Modifier.fillMaxSize())
        }
        FlowRow(horizontalArrangement = Arrangement.spacedBy(S2), verticalArrangement = Arrangement.spacedBy(S2)) {
            Button(t("settings.card.choose"), choose)
            if (set) Button(t("common.remove"), { wrong = null; app.scope.launch { app.ownPictures.set(own.id, OwnPictures.CARD, null) } }, kind = Kind.QUIET)
        }
        wrong?.let { Told(Note(it, true)) }
        Hint(if (set) t("settings.card.hintSet") else t("settings.card.hint"))
    }
}

private fun Server.takes(what: String) = has(what) && !isGuest

// ------------------------------------------------------------------- the key

@Composable
private fun IdentityFile(own: Own, several: Boolean) {
    val app = app
    var note by remember(own.id) { mutableStateOf<Note?>(null) }
    var copied by remember(own.id) { mutableStateOf(false) }
    // What goes into the file, while the person chooses where. Never kept with the screen: where the
    // process ended meanwhile, nothing is written, and that is said.
    var file by remember(own.id) { mutableStateOf<String?>(null) }
    val save = rememberLauncherForActivityResult(ActivityResultContracts.CreateDocument("application/octet-stream")) { uri ->
        val what = file
        file = null
        if (uri != null) app.scope.launch { note = app.export(what, uri) }
    }
    Section(t("settings.identity.title")) {
        Marked(t(if (several) "android.settings.identity.about" else "settings.identity.about"), mapOf("key" to Mark.Tip(t("settings.identity.keyTip"))))
        Column {
            Label(t("settings.identity.pubKey"))
            Row(Modifier.fillMaxWidth(), Arrangement.spacedBy(S2), Alignment.CenterVertically) {
                Say(fingerprint(own.id), Modifier.weight(1f), Mono, look.text2)
                Button(if (copied) t("common.copied") else t("common.copy"), {
                    app.context.getSystemService(ClipboardManager::class.java).setPrimaryClip(ClipData.newPlainText("Schatter", own.id))
                    copied = true
                }, kind = Kind.QUIET)
            }
            Hint(t("settings.identity.pubKeyTip"))
        }
        Button(t("settings.identity.export"), {
            note = null
            app.nav.up(
                Place.ExportIdentity(own) {
                    file = it
                    open(save, fileNameOf(own)) { why -> note = Note(why, true) }
                },
            )
        }, Modifier.fillMaxWidth(), icon = "download")
        Told(note)
    }
}

/** Writes the [file] of an identity where the person chose, and nowhere else: not to a log, not to the clipboard. */
private suspend fun AppState.export(file: String?, to: Uri): Note {
    val done = try {
        withContext(Dispatchers.IO) { file != null && context.contentResolver.openOutputStream(to, "wt")?.use { it.write(file.toByteArray()) } != null }
    } catch (_: IOException) {
        false
    } catch (_: SecurityException) {
        false
    }
    return if (done) Note(t("android.settings.identity.exported")) else Note(t("android.settings.identity.exportFailed"), true)
}

/** Which servers an identity goes to. Each server knows one of them. */
@Composable
private fun Goes(own: Own, first: Own, servers: List<Server>) {
    val app = app
    if (servers.isEmpty()) return
    Section(t("android.settings.identity.goes")) {
        Column {
            for (s in servers) {
                val who = app.goesTo(s.address)
                val here = who?.id == own.id
                Toggle(
                    s.name, here, { app.use(s.address, if (it) own.id else null) },
                    hint = when {
                        here -> null
                        who == null -> t("android.identity.notOpened")
                        else -> t("android.settings.identity.goesAs", "name" to nameOf(who))
                    },
                    // Away from the first there is nowhere to go: another is chosen on its own page.
                    enabled = !here || own.id != first.id,
                )
            }
        }
        Hint(t(if (own.id == first.id) "android.settings.identity.firstTip" else "android.settings.identity.goesTip"))
    }
}

/** All identities, and how there come to be more. */
@Composable
private fun Identities(shown: Own, identities: List<Own>, servers: List<Server>) {
    val app = app
    var note by remember { mutableStateOf<Note?>(null) }
    fun keep(own: Own, done: String) {
        val wrong = app.keepIdentity(own)
        note = if (wrong == null) Note(done) else Note(t(wrong, "name" to own.name), true)
    }
    /** Asks whether to keep who was found in a file. */
    fun offer(found: Own) {
        val name = nameIn(found)
        val has = identities.firstOrNull { it.id == found.id }
        if (has != null) note = Note(t("android.settings.identity.already", "name" to has.name), true)
        else app.nav.up(
            Place.Confirm(
                t("android.settings.identity.importTitle", "name" to name), t("android.settings.identity.importBody", "short" to fingerprint(found.id)),
                t("android.settings.identity.import"), danger = false,
            ) { keep(found, t("android.settings.identity.added", "name" to name)) },
        )
    }
    val pick = rememberLauncherForActivityResult(ActivityResultContracts.OpenDocument()) { uri ->
        if (uri != null) app.scope.launch {
            app.identityIn(uri).onFailure { note = Note(t((it as? Said)?.key ?: "core.identity.notFile"), true) }.onSuccess { inFile ->
                if (inFile is InFile.Locked) app.nav.up(Place.UnlockIdentity(inFile, ::offer)) else offer((inFile as InFile.Open).own)
            }
        }
    }
    Section(t("android.settings.identity.all")) {
        if (app.store.unreadable) Wrong(t("android.settings.identity.locked"))
        if (identities.size > 1) Column {
            for (own in identities) {
                val on = servers.count { app.goesTo(it.address)?.id == own.id }
                val where = if (on == 0) t("android.settings.identity.nowhere") else tn("android.settings.identity.servers", on)
                Opens(
                    nameOf(own), { app.nav.to(Place.Settings("identity/${own.id}")) },
                    now = if (own.id == shown.id) "${t("android.settings.identity.here")} · $where" else "${fingerprint(own.id)} · $where",
                ) { OwnFace(own, 40.dp) }
            }
        }
        Button(t("android.settings.identity.new"), {
            note = null
            app.core.newIdentity(shown.name).onSuccess { keep(it, t("android.settings.identity.made", "short" to fingerprint(it.id))) }
        }, Modifier.fillMaxWidth(), enabled = identities.size < MAX_IDENTITIES, icon = "plus")
        // Any file may be picked: what is in it decides, not what it is called.
        Button(t("settings.identity.import"), { note = null; open(pick, arrayOf("*/*")) { note = Note(it, true) } }, Modifier.fillMaxWidth(), icon = "upload")
        Told(note)
        Hint(t("android.settings.identity.allHint"))
    }
}

/** The name in an identity's file as it can be shown: a file may say anything. */
private fun nameIn(own: Own): String = cleanName(own.name).takeIf { nameProblem(it, NAME_MOST) == null } ?: t("settings.identity.unnamed")

/** `IDENTITY_MOST` in client/src/lib/identity.ts. */
private const val IDENTITY_MOST = 64 * 1024

private suspend fun AppState.identityIn(uri: Uri): Result<InFile> = try {
    val file = withContext(Dispatchers.IO) { read(context, uri, IDENTITY_MOST) }
    if (file == null) Result.failure(Said("core.identity.notFile")) else core.importIdentity(file.decodeToString())
} catch (_: IOException) {
    Result.failure(Said("android.settings.fileUnread"))
} catch (_: SecurityException) {
    Result.failure(Said("android.settings.fileUnread"))
}

@Composable
private fun Forget(own: Own, first: Own) {
    val app = app
    val title = t("android.settings.identity.removeTitle", "name" to nameOf(own))
    val body = t("android.settings.identity.removeBody", "short" to fingerprint(own.id), "first" to nameOf(first))
    Button(t("android.settings.identity.remove"), {
        app.nav.up(Place.Confirm(title, body, t("common.remove")) { app.nav.back(); app.forgetIdentity(own.id) })
    }, Modifier.fillMaxWidth(), Kind.DANGER, icon = "trash")
}
