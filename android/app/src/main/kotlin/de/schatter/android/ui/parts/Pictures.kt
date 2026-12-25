package de.schatter.android.ui.parts

import androidx.compose.runtime.Composable
import androidx.compose.ui.graphics.ImageBitmap
import de.schatter.android.core.Server

/**
 * A picture of a server's by its hash: `avatar`, `card` or `icon`; null while there is none (yet).
 *
 * NOT BUILT YET (package "pictures"): asks [de.schatter.android.core.Media.picture] for it, takes
 * the path from `mediaNews`, decodes it off this thread within bounds, and keeps the last ones.
 */
@Composable
fun picture(server: Server?, kind: String, hash: String?): ImageBitmap? = null
