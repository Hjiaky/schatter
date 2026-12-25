package de.schatter.android.ui.people

import androidx.compose.foundation.layout.BoxScope
import androidx.compose.runtime.Composable
import de.schatter.android.ui.app
import de.schatter.android.ui.parts.Sheet

/** NOT BUILT YET. */
@Composable
fun BoxScope.PokeSheet(server: String, user: String) = Sheet(app.nav::down, "PokeSheet") { }
