package de.schatter.android.ui.chat

import androidx.compose.runtime.Composable
import de.schatter.android.core.Node
import de.schatter.android.core.Server
import de.schatter.android.ui.parts.Say

/** A marked up text (client/src/components/Rich.svelte). NOT BUILT YET (package "message row"). */
@Composable
fun RichText(server: Server, blocks: List<Node>) = Say(blocks.joinToString("\n") { plain(it, server) })

/** What a text says without its marks. */
fun plain(node: Node, server: Server): String = when (node.t) {
    "mention" -> "@" + server.nameOf(node.id)
    else -> node.text + node.c.joinToString("") { plain(it, server) }
}
