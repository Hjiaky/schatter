package de.schatter.android.ui.files

import androidx.compose.foundation.layout.Column
import androidx.compose.runtime.Composable
import de.schatter.android.ui.app
import de.schatter.android.ui.parts.Bar
import de.schatter.android.ui.parts.IconButton
import de.schatter.android.ui.t
import de.schatter.android.core.Message

/** NOT BUILT YET. */
@Composable
fun PicturePage(server: String, message: Message, file: String) = Column { Bar { IconButton("left", t("android.back"), app.nav::back) } }
