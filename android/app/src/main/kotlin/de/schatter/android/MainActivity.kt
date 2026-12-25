package de.schatter.android

import android.content.Intent
import android.os.Bundle
import androidx.activity.ComponentActivity
import androidx.activity.compose.setContent
import androidx.activity.enableEdgeToEdge
import de.schatter.android.ui.Root

class MainActivity : ComponentActivity() {
    private val state get() = (application as SchatterApp).state

    override fun onCreate(savedInstanceState: Bundle?) {
        super.onCreate(savedInstanceState)
        enableEdgeToEdge()
        if (savedInstanceState == null) take(intent)
        setContent { Root(state) }
    }

    override fun onNewIntent(intent: Intent) {
        super.onNewIntent(intent)
        take(intent)
    }

    override fun onStart() {
        super.onStart()
        state.core.front(true)
        state.core.wake()
    }

    override fun onStop() {
        super.onStop()
        state.core.front(false)
    }

    /** An invite shared to the app, or a notification that was tapped. */
    private fun take(intent: Intent?) {
        val server = intent?.getStringExtra(EXTRA_SERVER)
        val channel = intent?.getStringExtra(EXTRA_CHANNEL)
        if (server != null && channel != null) return state.open(server, channel)
        val text = if (intent?.action == Intent.ACTION_SEND) intent.getStringExtra(Intent.EXTRA_TEXT) else intent?.dataString
        if (text != null) state.nav.shared = text.take(4000)
    }

    companion object {
        const val EXTRA_SERVER = "server"
        const val EXTRA_CHANNEL = "channel"
    }
}
