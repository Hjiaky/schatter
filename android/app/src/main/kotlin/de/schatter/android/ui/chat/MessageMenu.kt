package de.schatter.android.ui.chat

import androidx.compose.foundation.layout.BoxScope
import androidx.compose.runtime.Composable
import de.schatter.android.ui.app
import de.schatter.android.ui.parts.Sheet
import de.schatter.android.core.Message

/** NOT BUILT YET. */
@Composable
fun BoxScope.MessageMenuSheet(server: String, message: Message) = Sheet(app.nav::down, "MessageMenuSheet") { }
