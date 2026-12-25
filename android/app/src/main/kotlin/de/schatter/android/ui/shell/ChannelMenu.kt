package de.schatter.android.ui.shell

import androidx.compose.foundation.layout.BoxScope
import androidx.compose.runtime.Composable
import de.schatter.android.ui.app
import de.schatter.android.ui.parts.Sheet

/** NOT BUILT YET. */
@Composable
fun BoxScope.ChannelMenuSheet(server: String, channel: String) = Sheet(app.nav::down, "ChannelMenuSheet") { }
