package de.schatter.android.ui.settings

import androidx.compose.foundation.background
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.FlowRow
import androidx.compose.foundation.layout.IntrinsicSize
import androidx.compose.foundation.layout.PaddingValues
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.WindowInsets
import androidx.compose.foundation.layout.asPaddingValues
import androidx.compose.foundation.layout.fillMaxHeight
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.navigationBars
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.items
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.foundation.text.BasicText
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableIntStateOf
import androidx.compose.runtime.produceState
import androidx.compose.runtime.remember
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.draw.rotate
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.semantics.stateDescription
import androidx.compose.ui.text.AnnotatedString
import androidx.compose.ui.text.LinkAnnotation
import androidx.compose.ui.text.SpanStyle
import androidx.compose.ui.text.TextLinkStyles
import androidx.compose.ui.text.buildAnnotatedString
import androidx.compose.ui.text.font.FontFamily
import androidx.compose.ui.text.font.FontStyle
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.style.TextDecoration
import androidx.compose.ui.text.withLink
import androidx.compose.ui.text.withStyle
import androidx.compose.ui.unit.dp
import androidx.core.content.pm.PackageInfoCompat
import de.schatter.android.core.Core
import de.schatter.android.core.Node
import de.schatter.android.ui.Place
import de.schatter.android.ui.app
import de.schatter.android.ui.parts.Icon
import de.schatter.android.ui.parts.Say
import de.schatter.android.ui.parts.press
import de.schatter.android.ui.t
import de.schatter.android.ui.theme.*
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.withContext

/** Where the source of this app is. Whoever passes on a changed one owes its people the changed source (AGPL). */
private const val SOURCE = "https://github.com/hjiaky/schatter"

/** The tab `about` of SettingsDialog.svelte: the version, its source, whose software is in it, and what changed. */
@Composable
internal fun AboutPage() {
    val app = app
    val info = remember { app.context.packageManager.getPackageInfo(app.context.packageName, 0) }
    val mono = Mark.Written(SpanStyle(look.text, fontFamily = FontFamily.Monospace))
    SettingsFrame(t("settings.tab.about")) {
        Section {
            Marked(t("android.settings.about.version", "version" to info.versionName, "build" to PackageInfoCompat.getLongVersionCode(info)), mapOf("mono" to mono), style = Body, color = look.text2)
            Marked(t("settings.about.source"), mapOf("source" to Mark.Link(SOURCE)))
            Say(SOURCE.removePrefix("https://"), style = Mono, color = look.text2)
            Opens(t("android.settings.about.notices"), { app.nav.to(Place.Settings("notices")) }, icon = "file", now = t("android.settings.about.noticesHint"))
        }
        Section(t("settings.about.changes")) {
            Hint(t("android.settings.about.changesHint"))
            Notes()
        }
    }
}

/** Reads a file of the app's own, away from the thread that draws. */
@Composable
private fun <T> asset(name: String, none: T, read: (String) -> T): T {
    val context = app.context
    return produceState(none, name) {
        value = withContext(Dispatchers.Default) { read(context.assets.open(name).bufferedReader().use { it.readText() }) }
    }.value
}

/** The patch notes (Changelog.svelte), newest first. What this app was built with is all in them, the newest included: that one is marked and open. */
@Composable
private fun Notes() {
    val releases = asset("CHANGELOG.md", emptyList(), ::parseChangelog)
    var open by rememberSaveable { mutableIntStateOf(0) }
    Column(verticalArrangement = Arrangement.spacedBy(S2)) {
        for ((i, r) in releases.withIndex()) Notes(r, newest = i == 0, open = i == open) { open = if (open == i) -1 else i }
    }
}

@Composable
private fun Notes(r: Release, newest: Boolean, open: Boolean, onPress: () -> Unit) {
    val l = look
    Row(Modifier.fillMaxWidth().height(IntrinsicSize.Min).clip(RoundedCornerShape(RadiusS)).background(if (newest) l.chipOn else l.fill)) {
        Box(Modifier.width(3.dp).fillMaxHeight().background(if (newest) l.accent else l.fill))
        Column(Modifier.weight(1f)) {
            val state = t(if (open) "android.settings.about.unfolded" else "android.settings.about.folded")
            Row(
                Modifier.fillMaxWidth().press(onPress).semantics { stateDescription = state }.heightIn(min = Touch).padding(horizontal = S3, vertical = S2),
                Arrangement.spacedBy(S2), Alignment.CenterVertically,
            ) {
                FlowRow(Modifier.weight(1f), Arrangement.spacedBy(S2), itemVerticalAlignment = Alignment.CenterVertically) {
                    Say(if (r.unreleased) t("settings.about.unreleased") else r.version, style = BodyStrong)
                    if (r.date != null) Say(r.date, style = Small, color = l.text2)
                    if (newest) Say(t("android.settings.about.included"), Modifier.clip(CircleShape).background(l.accent).padding(horizontal = S2), Small, l.onAccent)
                }
                Icon("chevron", Modifier.rotate(if (open) 180f else 0f))
            }
            if (open) Column(Modifier.padding(start = S3, end = S3, bottom = S3), Arrangement.spacedBy(S2)) {
                for (g in r.groups) {
                    if (g.title != null) BasicText(written(g.title), Modifier.padding(top = S1), SmallStrong.copy(l.text))
                    for (note in g.notes) BasicText(written(note), style = Small.copy(l.text2))
                    for (item in g.items) Row(horizontalArrangement = Arrangement.spacedBy(S2)) {
                        Say("•", style = Small, color = l.text3)
                        BasicText(written(item), Modifier.weight(1f), Small.copy(l.text2))
                    }
                }
            }
        }
    }
}

/** A line of the patch notes with the marks of messages; it is this repository's own text. */
@Composable
private fun written(text: String): AnnotatedString {
    val core: Core = app.core
    val link = TextLinkStyles(SpanStyle(look.accent, textDecoration = TextDecoration.Underline))
    return remember(text, link) { buildAnnotatedString { put(core.markup(text).flatMap(Node::c), link) } }
}

private fun AnnotatedString.Builder.put(nodes: List<Node>, link: TextLinkStyles) {
    for (n in nodes) when (n.t) {
        "b" -> withStyle(SpanStyle(fontWeight = FontWeight.Medium)) { put(n.c, link) }
        "i" -> withStyle(SpanStyle(fontStyle = FontStyle.Italic)) { put(n.c, link) }
        "code" -> withStyle(SpanStyle(fontFamily = FontFamily.Monospace)) { append(n.text) }
        "link" -> withLink(LinkAnnotation.Url(n.text, link)) { append(n.text) }
        else -> if (n.c.isEmpty()) append(n.text) else put(n.c, link)
    }
}

/** The licences of what others wrote and this app contains, as the build gathered them (`Notices` in app/build.gradle.kts). */
@Composable
internal fun NoticesPage() {
    // Piece by piece: it is long, and only what is in view is laid out.
    val parts = asset("notices.txt", emptyList()) { it.split("\n\n") }
    SettingsFrame(t("android.settings.about.notices"), scrolls = false) {
        val below = WindowInsets.navigationBars.asPaddingValues().calculateBottomPadding()
        LazyColumn(
            Modifier.fillMaxSize(), contentPadding = PaddingValues(S4, S2, S4, S6 + below),
            verticalArrangement = Arrangement.spacedBy(S2),
        ) { items(parts) { Say(it, style = Small, color = look.text2) } }
    }
}
