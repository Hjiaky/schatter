package de.schatter.android.ui.chat

import androidx.compose.foundation.layout.BoxScope
import androidx.compose.runtime.Composable
import de.schatter.android.ui.app
import de.schatter.android.ui.parts.Sheet

/** NOT BUILT YET. */
@Composable
fun BoxScope.EmojiSheet(pick: (String) -> Unit) = Sheet(app.nav::down, "EmojiSheet") { }
