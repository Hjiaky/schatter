package de.schatter.android.ui.server

import android.content.ClipData
import android.content.ClipboardManager
import android.content.Context
import android.content.Intent
import androidx.compose.foundation.background
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.lazy.rememberLazyListState
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.foundation.text.selection.SelectionContainer
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableIntStateOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.platform.LocalContext
import de.schatter.android.core.Core
import de.schatter.android.core.Server
import de.schatter.android.core.WireJson
import de.schatter.android.core.text
import de.schatter.android.ui.Place
import de.schatter.android.ui.Words
import de.schatter.android.ui.app
import de.schatter.android.ui.parts.Button
import de.schatter.android.ui.parts.Chips
import de.schatter.android.ui.parts.Heading
import de.schatter.android.ui.parts.Hint
import de.schatter.android.ui.parts.Kind
import de.schatter.android.ui.parts.PageList
import de.schatter.android.ui.parts.QrCode
import de.schatter.android.ui.parts.Say
import de.schatter.android.ui.parts.Section
import de.schatter.android.ui.parts.TwoButtons
import de.schatter.android.ui.parts.press
import de.schatter.android.ui.t
import de.schatter.android.ui.theme.*
import de.schatter.android.ui.tn
import kotlinx.coroutines.CoroutineStart
import kotlinx.coroutines.async
import kotlinx.coroutines.coroutineScope
import kotlinx.coroutines.flow.first
import kotlinx.coroutines.launch
import kotlinx.coroutines.withTimeoutOrNull
import kotlinx.serialization.SerialName
import kotlinx.serialization.Serializable
import kotlinx.serialization.json.JsonArray
import kotlinx.serialization.json.decodeFromJsonElement
import kotlinx.serialization.json.put
import java.text.DateFormat
import java.util.Date
import kotlin.math.abs

/** An invite as the server lists it (core/src/wire.rs, `InviteInfo`). */
@Serializable
data class Invite(
    val code: String,
    @SerialName("created_by") val by: String,
    @SerialName("created_at") val at: Long,
    @SerialName("max_uses") val maxUses: Int? = null,
    val uses: Int = 0,
    @SerialName("expires_at") val expiresAt: Long? = null,
)

/** What a code is made of, and how long it can be, as a link is read (android/rust/src/pure.rs). */
private val CODE = Regex("[A-Za-z0-9_.~-]{1,128}")

/** The link to give to someone; null for a code no client would read out of it again. */
fun inviteLink(address: String, code: String): String? = if (CODE.matches(code)) "$address/#invite=$code" else null

/** The open invites one may see: a moderator all, everyone else their own. Null if no answer came. */
suspend fun Core.invites(server: String): List<Invite>? = askFor(server, "invite_list", "invites")?.let { frame ->
    (frame["invites"] as? JsonArray).orEmpty().take(1000)
        .mapNotNull { runCatching { WireJson.decodeFromJsonElement<Invite>(it) }.getOrNull() }.distinctBy { it.code }
}

/** Makes an invite: its code, or in the failure what the server said. [life] in seconds, 0 for ever; [uses] 0 for any number. */
suspend fun Core.makeInvite(server: String, life: Long, uses: Int): Result<String> = coroutineScope {
    // The code comes in a frame of its own, before the action is said to be done.
    val code = async(start = CoroutineStart.UNDISPATCHED) { frames.first { it.server == server && it.t == "invite" }.frame.text("code") }
    val said = act(server, "invite_create") {
        if (uses > 0) put("max_uses", uses)
        if (life > 0) put("expires_in", life)
    }
    val made = if (said == null) withTimeoutOrNull(5000) { code.await() } else null
    code.cancel()
    if (made != null) Result.success(made) else Result.failure(Exception(said ?: "core.conn.noResponse"))
}

/**
 * One of [mine] that was made with the same options and still has most of its time: it is shown
 * again, as every link made is a door that stays open. Never one that works a set number of times.
 */
fun reusable(all: List<Invite>, mine: String?, life: Long, uses: Int, now: Long): String? = if (uses > 0) null else all.firstOrNull { i ->
    i.by == mine && i.maxUses == null &&
        if (life == 0L) i.expiresAt == null
        else i.expiresAt != null && abs(i.expiresAt - i.at - life * 1000) < 60_000 && i.expiresAt - now > life * 500
}?.code

private const val WEEK = 604_800L

/** Making an invite, and the ones that are open (`Dialogs.svelte` → invite, `Moderation.svelte` → invites). */
@Composable
fun InvitesPage(server: String) {
    val s = serverFor(Place.Invites(server), server) { it.canInvite } ?: return
    val core = app.core
    val scope = rememberCoroutineScope()
    val making = rememberAsking()
    val ending = rememberAsking()
    // A link that never expires is a standing door; a week is the default.
    var life by rememberSaveable { mutableStateOf(WEEK) }
    var uses by rememberSaveable { mutableIntStateOf(0) }
    /** The one that is shown: made just now, or chosen from the list. */
    var shown by rememberSaveable { mutableStateOf<String?>(null) }
    var all by remember { mutableStateOf<List<Invite>?>(null) }
    var silent by remember { mutableStateOf(false) }
    suspend fun load() {
        val list = core.invites(server)
        silent = list == null && all == null
        if (list != null) all = list
    }
    val listed = s.has("mod")
    val place = rememberLazyListState()
    val calm = LocalCalm.current
    LaunchedEffect(s.ready) { if (s.ready && listed) load() }
    fun options(nextLife: Long, nextUses: Int) {
        life = nextLife
        uses = nextUses
        shown = null
        making.refused = null
    }
    val now = System.currentTimeMillis()
    val code = shown ?: reusable(all.orEmpty(), s.me?.id, life, uses, now)

    PageList(t("dialogs.invite.title"), state = place) {
        item("make") {
            Column(Modifier.fillMaxWidth(), Arrangement.spacedBy(S5)) {
                Section(t("dialogs.invite.expiresLabel")) {
                    Chips(
                        listOf(3600L to t("dialogs.invite.expiresHour"), 86_400L to t("dialogs.invite.expiresDay"), WEEK to t("dialogs.invite.expiresWeek"), 0L to t("dialogs.invite.expiresNever")),
                        life, { options(it, uses) }, enabled = !making.busy,
                    )
                }
                Section(t("dialogs.invite.usesLabel")) {
                    Chips(
                        listOf(0 to t("dialogs.invite.usesAny"), 1 to t("dialogs.invite.usesOnce"), 10 to t("dialogs.invite.usesTen")),
                        uses, { options(life, it) }, enabled = !making.busy,
                    )
                }
                Refused(making)
                val link = code?.let { inviteLink(server, it) }
                if (link != null) LinkCard(s, link)
                else Button(
                    if (making.busy) t("dialogs.invite.creating") else t("dialogs.invite.create"),
                    {
                        making.run {
                            core.makeInvite(server, life, uses).fold({ shown = it; null }, { it.message ?: "" })
                                .also { if (it == null && listed) scope.launch { load() } }
                        }
                    },
                    Modifier.fillMaxWidth(), Kind.PRIMARY, s.ready && !making.busy,
                )
            }
        }
        if (listed) {
            item("open") {
                Column(Modifier.padding(top = S6, bottom = S1), Arrangement.spacedBy(S2)) {
                    Heading(t("android.invite.open"))
                    Refused(ending)
                    if (silent) Hint(t("core.conn.noResponse")) else if (all?.isEmpty() == true) Hint(t("dialogs.modInvites.empty"))
                }
            }
            val list = all.orEmpty()
            items(list.size, { "i:" + list[it].code }) { n ->
                val i = list[n]
                Row(Modifier.fillMaxWidth().padding(vertical = S1), Arrangement.spacedBy(S3), Alignment.CenterVertically) {
                    val good = (i.expiresAt == null || i.expiresAt > now) && inviteLink(server, i.code) != null
                    Column(
                        // Its link once more, above.
                        Modifier.weight(1f).press({ shown = i.code; scope.launch { if (calm) place.scrollToItem(0) else place.animateScrollToItem(0) } }, good).heightIn(min = Touch).padding(vertical = S2),
                        Arrangement.Center,
                    ) {
                        Say(i.code, style = Mono, color = if (i.code == code) look.accent else look.text, lines = 2)
                        Hint(inviteLine(s, i, now))
                    }
                    Button(
                        t("dialogs.modInvites.revoke"),
                        {
                            ending.run {
                                core.act(server, "invite_revoke") { put("code", i.code) }.also { said ->
                                    if (said == null) {
                                        all = all?.filter { it.code != i.code }
                                        if (shown == i.code) shown = null
                                    }
                                }
                            }
                        },
                        kind = Kind.DANGER, enabled = s.ready && !ending.busy,
                    )
                }
            }
        }
    }
}

/** The link of an invite, to show, to copy and to send. */
@Composable
private fun LinkCard(server: Server, link: String) {
    val context = LocalContext.current
    var copied by remember(link) { mutableStateOf(false) }
    Column(Modifier.fillMaxWidth(), Arrangement.spacedBy(S3), Alignment.CenterHorizontally) {
        Say(t("dialogs.invite.lead", "name" to server.name), Modifier.fillMaxWidth(), color = look.text2)
        QrCode(link, t("android.invite.code"))
        Box(Modifier.fillMaxWidth().clip(RoundedCornerShape(RadiusS)).background(look.fill).padding(S3)) {
            SelectionContainer { Say(link, style = Mono, lines = 6) }
        }
        TwoButtons(
            { Button(t("android.share"), { share(context, link) }, it, Kind.PRIMARY) },
            { Button(if (copied) t("common.copied") else t("common.copy"), { copied = copy(context, link) }, it, icon = if (copied) "check" else "copy") },
        )
    }
}

private fun copy(context: Context, text: String): Boolean = runCatching {
    context.getSystemService(ClipboardManager::class.java).setPrimaryClip(ClipData.newPlainText("", text))
}.isSuccess

/** Through the system, to whatever takes a text. */
private fun share(context: Context, text: String) {
    val send = Intent(Intent.ACTION_SEND).setType("text/plain").putExtra(Intent.EXTRA_TEXT, text)
    runCatching { context.startActivity(Intent.createChooser(send, null).addFlags(Intent.FLAG_ACTIVITY_NEW_TASK)) }
}

/** One line about an invite: who made it, how often it was used, when it ends. */
fun inviteLine(server: Server, i: Invite, now: Long): String {
    val uses = if (i.maxUses != null) tn("dialogs.modInvites.usedOf", i.uses, "max" to i.maxUses) else tn("dialogs.modInvites.used", i.uses)
    val end = when {
        i.expiresAt == null -> t("dialogs.modInvites.never")
        i.expiresAt < now -> t("dialogs.modInvites.expired")
        else -> t("dialogs.modInvites.expires", "date" to DateFormat.getDateTimeInstance(DateFormat.MEDIUM, DateFormat.SHORT, Words.locale).format(Date(i.expiresAt)))
    }
    return t("dialogs.modInvites.line", "name" to server.nameOf(i.by), "uses" to uses, "expiry" to end)
}
