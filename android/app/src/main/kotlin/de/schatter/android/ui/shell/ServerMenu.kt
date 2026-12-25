package de.schatter.android.ui.shell

import androidx.compose.foundation.layout.BoxScope
import androidx.compose.runtime.Composable
import de.schatter.android.ui.app
import de.schatter.android.ui.parts.Sheet

/** NOT BUILT YET. */
@Composable
fun BoxScope.ServerMenuSheet(server: String) = Sheet(app.nav::down, "ServerMenuSheet") { }
