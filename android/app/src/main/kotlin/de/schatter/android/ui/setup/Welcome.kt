package de.schatter.android.ui.setup

import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.safeDrawingPadding
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.text.KeyboardActions
import androidx.compose.foundation.text.KeyboardOptions
import androidx.compose.foundation.verticalScroll
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Modifier
import androidx.compose.ui.text.input.ImeAction
import de.schatter.android.ui.app
import de.schatter.android.ui.parts.Button
import de.schatter.android.ui.parts.Field
import de.schatter.android.ui.parts.Kind
import de.schatter.android.ui.parts.Say
import de.schatter.android.ui.t
import de.schatter.android.ui.theme.*

/** The first start: a name, and a key is made (client/src/components/Welcome.svelte). */
@Composable
fun Welcome() {
    val app = app
    var name by remember { mutableStateOf("") }
    fun go() {
        val clean = name.trim()
        if (clean.isNotEmpty()) app.core.newIdentity(clean).onSuccess { app.setIdentities(listOf(it)) }
    }
    Column(
        Modifier.fillMaxSize().safeDrawingPadding().verticalScroll(rememberScrollState()).padding(horizontal = S6, vertical = S7),
        Arrangement.spacedBy(S4, androidx.compose.ui.Alignment.CenterVertically),
    ) {
        Say("Schatter", style = Large)
        Field(
            name, { name = it.take(32) }, label = t("sidebar.welcome.name"),
            keyboard = KeyboardOptions(imeAction = ImeAction.Go), actions = KeyboardActions(onGo = { go() }),
        )
        Button(t("sidebar.welcome.continue"), ::go, Modifier.fillMaxWidth(), Kind.PRIMARY, enabled = name.isNotBlank())
    }
}
