package de.schatter.android.ui.server

import androidx.compose.foundation.layout.Column
import androidx.compose.runtime.Composable
import de.schatter.android.ui.app
import de.schatter.android.ui.parts.Bar
import de.schatter.android.ui.parts.IconButton
import de.schatter.android.ui.t

/** NOT BUILT YET. */
@Composable
fun ChannelSettingsPage(server: String, channel: String?) = Column { Bar { IconButton("left", t("android.back"), app.nav::back) } }
