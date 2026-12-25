package de.schatter.android.ui.cards

import androidx.compose.foundation.background
import androidx.compose.foundation.border
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.statusBarsPadding
import androidx.compose.foundation.layout.widthIn
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.input.pointer.pointerInput
import androidx.compose.ui.semantics.LiveRegionMode
import androidx.compose.ui.semantics.liveRegion
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.unit.dp
import androidx.lifecycle.compose.collectAsStateWithLifecycle
import de.schatter.android.core.casesOn
import de.schatter.android.ui.Place
import de.schatter.android.ui.app
import de.schatter.android.ui.parts.Button
import de.schatter.android.ui.parts.Kind
import de.schatter.android.ui.parts.Say
import de.schatter.android.ui.t
import de.schatter.android.ui.theme.*
import de.schatter.android.ui.tn

/**
 * Cases that came, for time in voice or from the owner (client/src/components/Pokes.svelte): said
 * once, quietly, with the way to them. Looked at or put away, the word is gone until more come.
 */
@Composable
fun CaseNews(modifier: Modifier = Modifier) {
    val app = app
    val servers by app.core.servers.collectAsStateWithLifecycle()
    val news = servers.filter { it.caseGain != null && it.casesOn }
    if (news.isEmpty()) return
    Column(modifier.statusBarsPadding().padding(S3).widthIn(max = 480.dp).fillMaxWidth(), Arrangement.spacedBy(S2)) {
        for (s in news) {
            val gain = s.caseGain ?: continue
            val what = if (gain.gift) "cases.news.gift" else "cases.news.time"
            Column(
                Modifier.fillMaxWidth().clip(RoundedCornerShape(RadiusL)).background(look.fill).border(1.dp, look.ring, RoundedCornerShape(RadiusL))
                    .pointerInput(Unit) { }.padding(S3),
                Arrangement.spacedBy(S2),
            ) {
                Say(
                    if (servers.size > 1) tn("${what}On", gain.n, "server" to s.name) else tn(what, gain.n),
                    Modifier.padding(horizontal = S2, vertical = S1).semantics { liveRegion = LiveRegionMode.Polite },
                )
                Row(Modifier.align(Alignment.End), Arrangement.spacedBy(S2)) {
                    Button(t("sidebar.dismiss"), { app.core.sawCases(s.address) }, kind = Kind.QUIET)
                    Button(t("cases.news.show"), { app.core.sawCases(s.address); app.show(s.address); app.nav.to(Place.Collection(s.address)) }, kind = Kind.PRIMARY)
                }
            }
        }
    }
}
