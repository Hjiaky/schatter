package de.schatter.android.ui.setup

import androidx.compose.foundation.layout.BoxScope
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Modifier
import de.schatter.android.core.Said
import de.schatter.android.ui.app
import de.schatter.android.ui.parts.Button
import de.schatter.android.ui.parts.Field
import de.schatter.android.ui.parts.Kind
import de.schatter.android.ui.parts.Say
import de.schatter.android.ui.parts.Sheet
import de.schatter.android.ui.parts.SheetBody
import de.schatter.android.ui.t
import de.schatter.android.ui.theme.Small
import de.schatter.android.ui.theme.look

/** An address or an invite link, typed, pasted or shared to the app. */
@Composable
fun BoxScope.AddServerSheet() {
    val app = app
    var text by remember { mutableStateOf(app.nav.shared.orEmpty().also { app.nav.shared = null }) }
    var wrong by remember { mutableStateOf<String?>(null) }
    Sheet(app.nav::down, t("sidebar.addServer")) {
        SheetBody {
            Field(text, { text = it; wrong = null }, label = t("dialogs.addServer.label"))
            wrong?.let { Say(t(it), style = Small, color = look.danger) }
            Button(
                t("common.add"),
                {
                    app.core.link(text).onSuccess { app.nav.down(); app.join(it.address, it.invite, it.claim) }
                        .onFailure { wrong = (it as? Said)?.key ?: "core.add.notAddress" }
                },
                Modifier.fillMaxWidth(), Kind.PRIMARY, enabled = text.isNotBlank(),
            )
        }
    }
}
