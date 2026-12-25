package de.schatter.android.ui.chat

import android.content.ClipData
import android.content.ClipboardManager
import android.content.Context
import android.os.Build
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.BoxScope
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.ColumnScope
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.sizeIn
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.text.selection.SelectionContainer
import androidx.compose.foundation.verticalScroll
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.unit.dp
import androidx.lifecycle.compose.collectAsStateWithLifecycle
import de.schatter.android.AppState
import de.schatter.android.core.Message
import de.schatter.android.core.Node
import de.schatter.android.core.Role
import de.schatter.android.core.Server
import de.schatter.android.core.text
import de.schatter.android.ui.Place
import de.schatter.android.ui.Words
import de.schatter.android.ui.app
import de.schatter.android.ui.parts.Avatar
import de.schatter.android.ui.parts.Icon
import de.schatter.android.ui.parts.IconButton
import de.schatter.android.ui.parts.MenuItem
import de.schatter.android.ui.parts.Say
import de.schatter.android.ui.parts.Sheet
import de.schatter.android.ui.parts.press
import de.schatter.android.ui.t
import de.schatter.android.ui.theme.*
import de.schatter.android.ui.tn
import java.text.DateFormat
import java.util.Date

/** The first of what the web client's picker offers (client/src/components/EmojiPicker.svelte, `QUICK`): as many as fit. */
private val QUICK = listOf("👍", "❤️", "😂", "🎉", "😮", "😢")

/** What one may do with a message: what its buttons and its menu in the web client ask (Chat.svelte, `canDelete` in server.svelte.ts). */
internal class May(server: Server, message: Message, now: Long = System.currentTimeMillis()) {
    private val mine = message.author == server.me?.id
    private val active = server.ready && (server.me?.mutedUntil ?: 0) <= now
    private val write = active && server.can("send", message.channel)
    val react = active && server.can("react", message.channel) && server.has("react")
    val reply = write && server.has("reply")
    val edit = write && server.has("edit") && mine
    val delete = server.ready && server.has("mod") && (mine || over(server, message))
    /** Its text is folded away where one has blocked its author, and is not handed out here either. */
    val copy = message.content.isNotEmpty() && message.author !in server.blocked

    /** Whoever may manage messages here may delete those of anyone who does not outrank them. */
    private fun over(server: Server, message: Message): Boolean {
        val own = rank(server.me?.role)
        val theirs = rank(server.members[message.author]?.role)
        if (!server.has("acl")) return own >= rank(Role.MOD) && own > theirs
        return server.can("manage_messages", message.channel) && (theirs < own || (own < rank(Role.MOD) && theirs == own))
    }

    private fun rank(role: Role?) = (role ?: Role.MEMBER).coerceAtLeast(Role.MEMBER).ordinal
}

/**
 * What a long press on a message brings up: quick reactions, and below them what the web client
 * has as the buttons and the menu of a message, as far as one may.
 */
@Composable
fun BoxScope.MessageMenuSheet(server: String, message: Message) {
    val app = app
    val nav = app.nav
    val servers by app.core.servers.collectAsStateWithLifecycle()
    val on = servers.firstOrNull { it.address == server }
    // As it is now, for as long as it is among those that are loaded.
    val m = on?.logs?.get(message.channel)?.messages?.firstOrNull { it.id == message.id } ?: message
    LaunchedEffect(server, message.id) {
        app.core.frames.collect { if (it.server == server && it.t == "deleted" && it.frame.text("id") == message.id) nav.down() }
    }
    if (on == null) return
    val may = May(on, m)
    var selecting by remember { mutableStateOf(false) }
    Sheet(nav::down, t("chat.menu", "name" to on.nameOf(m.author)), heading = false) {
        Column(Modifier.weight(1f, fill = false).verticalScroll(rememberScrollState()).padding(bottom = S3)) {
            Head(on, m)
            if (selecting) return@Column Selecting(wordsOf(m.blocks, on))
            if (may.react) Quick(on, m)
            if (may.reply) MenuItem(t("chat.reply"), { nav.down(); app.startReply(server, m) }, "reply")
            if (may.edit) MenuItem(t("chat.editMessage"), { nav.down(); app.startEdit(server, m) }, "pencil")
            if (may.copy) {
                val context = LocalContext.current
                MenuItem(t("chat.copyText"), {
                    nav.down()
                    copyText(context, wordsOf(m.blocks, on))
                    // From Android 13 the system says so itself.
                    if (Build.VERSION.SDK_INT < 33) nav.remark = "common.copied"
                }, "copy")
                MenuItem(t("android.message.select"), { selecting = true }, "format")
            }
            if (m.reactions.isNotEmpty() && on.has("react")) {
                MenuItem(t("android.message.reactions"), { nav.instead(Place.Reactions(server, m)) }, "smile")
            }
            if (m.files.isNotEmpty() && on.has("files") && on.dm(m.channel) == null) {
                MenuItem(tn("files.count", m.files.size), { nav.to(Place.Files(server, m.channel)) }, "file")
            }
            if (may.delete) MenuItem(t("chat.deleteMessage"), { nav.instead(deleting(app, on, m)) }, "trash", danger = true)
        }
    }
}

// Package "composer": a reply and an edit are written there. Once `app.compose(server, channel)` is
// here, these two lines are all that has to change.
private fun AppState.startReply(server: String, message: Message) = Unit // compose(server, message.channel).replyTo(message)
private fun AppState.startEdit(server: String, message: Message) = Unit // compose(server, message.channel).edit(message)

private fun deleting(app: AppState, on: Server, m: Message) = Place.Confirm(
    t("chat.delete.title"),
    if (m.author == on.me?.id) t("chat.delete.own") else t("chat.delete.other", "name" to on.nameOf(m.author)),
    t("common.delete"),
) { app.core.chat.delete(on.address, m.channel, m.id) }

/** Whose it is and when, in full; and that nobody signed it, if so. */
@Composable
private fun Head(server: Server, m: Message) {
    val app = app
    val name = server.nameOf(m.author)
    Row(
        Modifier.fillMaxWidth().padding(horizontal = S3)
            .press({ app.nav.instead(Place.Person(server.address, m.author)) }).heightIn(min = 56.dp).padding(horizontal = S3, vertical = S1),
        Arrangement.spacedBy(S3), Alignment.CenterVertically,
    ) {
        Avatar(server, m.author, 36.dp)
        Column(Modifier.weight(1f)) {
            Say(name, style = BodyStrong, lines = 1)
            Say(full(m.at), style = Small, color = look.text3)
            m.edit?.let { Say(t("chat.editedAt", "time" to full(it.ts)), style = Small, color = look.text3) }
        }
        Icon("right", size = 16.dp, color = look.text3)
    }
    if (!m.verified) Row(Modifier.padding(horizontal = S5, vertical = S2), Arrangement.spacedBy(S2)) {
        Icon("warning", Modifier.padding(top = 2.dp), 16.dp, look.danger)
        Say(t("chat.signature.badTitle"), style = Small, color = look.danger)
    }
}

/** A time to the second, as `formatFull` in client/src/lib/util.ts. */
private fun full(ms: Long): String = DateFormat.getDateTimeInstance(DateFormat.MEDIUM, DateFormat.MEDIUM, Words.locale).format(Date(ms))

/** A press gives a reaction, or takes back one's own; the last one leads to all the others. */
@Composable
private fun Quick(server: Server, m: Message) {
    val app = app
    Row(Modifier.fillMaxWidth().padding(horizontal = S4, vertical = S2), Arrangement.SpaceBetween, Alignment.CenterVertically) {
        for (emoji in QUICK) {
            val known = m.reactions.firstOrNull { it.e == emoji }
            val mine = known?.me == true
            Box(
                Modifier.sizeIn(minWidth = Touch, minHeight = Touch).press(
                    {
                        app.core.chat.react(server.address, m.channel, m.id, emoji, !mine)
                        app.nav.down()
                    },
                    radius = Touch / 2, ground = if (mine) look.chipOn else Color.Transparent,
                    label = tn("chat.reactionCount", known?.n ?: 0, "emoji" to emoji),
                ),
                Alignment.Center,
            ) { Say(emoji, style = Large, lines = 1) }
        }
        IconButton("plus", t("chat.reactionAdd"), { app.nav.instead(Place.React(server.address, m)) })
    }
}

/** The text on its own, to mark a part of it and copy that: a long press on the message itself is this menu. */
@Composable
private fun ColumnScope.Selecting(text: String) = SelectionContainer(Modifier.padding(horizontal = S5, vertical = S3)) {
    Say(text, Modifier.fillMaxWidth())
}

/** A text as it reads, line by line: marks dropped, quotes kept as "> " (`blocksText` in client/src/lib/copy.ts). */
internal fun wordsOf(blocks: List<Node>, server: Server): String = blocks.joinToString("\n") { b ->
    val text = plain(b, server)
    if (b.t == "quote") text.lines().joinToString("\n") { if (it.isEmpty()) ">" else "> $it" } else text
}.trim()

private fun copyText(context: Context, text: String) =
    context.getSystemService(ClipboardManager::class.java).setPrimaryClip(ClipData.newPlainText("", text))
