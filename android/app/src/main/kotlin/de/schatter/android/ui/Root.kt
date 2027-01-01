package de.schatter.android.ui

import androidx.activity.compose.BackHandler
import androidx.compose.foundation.background
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.WindowInsets
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.statusBars
import androidx.compose.foundation.layout.windowInsetsPadding
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.runtime.Composable
import androidx.compose.runtime.CompositionLocalProvider
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.key
import androidx.compose.runtime.staticCompositionLocalOf
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.foundation.gestures.detectTapGestures
import androidx.compose.ui.input.pointer.pointerInput
import androidx.compose.ui.semantics.LiveRegionMode
import androidx.compose.ui.semantics.clearAndSetSemantics
import androidx.compose.ui.semantics.liveRegion
import androidx.compose.ui.semantics.semantics
import androidx.lifecycle.compose.collectAsStateWithLifecycle
import de.schatter.android.AppState
import de.schatter.android.ui.cards.CaseNews
import de.schatter.android.ui.parts.Say
import de.schatter.android.ui.people.PokeNotes
import de.schatter.android.ui.settings.DeviceNews
import de.schatter.android.ui.setup.Welcome
import de.schatter.android.ui.shell.Shell
import de.schatter.android.ui.theme.Radius
import de.schatter.android.ui.theme.S3
import de.schatter.android.ui.theme.S4
import de.schatter.android.ui.theme.SchatterTheme
import de.schatter.android.ui.theme.look
import kotlinx.coroutines.delay

/** The app, for whatever is drawn in it. */
val LocalApp = staticCompositionLocalOf<AppState> { error("no app") }
val app: AppState @Composable get() = LocalApp.current

@Composable
fun Root(state: AppState) {
    val settings by state.store.settings.collectAsStateWithLifecycle()
    val identities by state.identities.collectAsStateWithLifecycle()
    LaunchedEffect(settings.language) { Words.use(settings.language) }
    CompositionLocalProvider(LocalApp provides state) {
        SchatterTheme(settings.theme, settings.accent, settings.lessMotion, settings.faces) {
            Box(Modifier.fillMaxSize().background(look.surface)) {
                val nav = state.nav
                // What lies under a page is not there for a screen reader, and no tap falls through to it.
                Box(Modifier.under(nav.pages.isNotEmpty())) { if (identities.isEmpty()) Welcome() else Shell() }
                for ((at, page) in nav.pages.withIndex()) key(at, page) {
                    BackHandler(onBack = nav::back)
                    Box(
                        Modifier.fillMaxSize().under(at < nav.pages.lastIndex).background(look.surface)
                            .pointerInput(Unit) { detectTapGestures { } },
                    ) { Page(page) }
                }
                for ((at, sheet) in nav.sheets.withIndex()) key(at, sheet) { SheetOf(sheet) }
                // They have one place: a stranger's device comes first, and someone who asks for one before what can wait.
                if (!DeviceNews()) {
                    PokeNotes()
                    if (state.pokes.notes.isEmpty()) CaseNews(Modifier.align(Alignment.TopCenter))
                }
                Remark(nav)
            }
        }
    }
}

private fun Modifier.under(another: Boolean) = if (another) clearAndSetSemantics { } else this

@Composable
private fun androidx.compose.foundation.layout.BoxScope.Remark(nav: Nav) {
    val text = nav.remark ?: return
    LaunchedEffect(text) {
        delay(5000)
        nav.remark = null
    }
    Say(
        said(text),
        Modifier.align(Alignment.TopCenter).windowInsetsPadding(WindowInsets.statusBars).padding(S4)
            .clip(RoundedCornerShape(Radius)).background(look.fillHover).padding(horizontal = S4, vertical = S3)
            .semantics { liveRegion = LiveRegionMode.Polite },
    )
}
