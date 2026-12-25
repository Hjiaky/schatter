package de.schatter.android

import android.content.Intent
import android.os.Bundle
import androidx.activity.ComponentActivity
import androidx.activity.compose.setContent
import androidx.activity.enableEdgeToEdge
import de.schatter.android.ui.Place
import androidx.activity.result.contract.ActivityResultContracts
import de.schatter.android.ui.Root
import de.schatter.android.ui.files.sharedFiles

class MainActivity : ComponentActivity() {
    private val state get() = (application as SchatterApp).state
    private val permissions = registerForActivityResult(ActivityResultContracts.RequestMultiplePermissions()) { state.phone.answered() }
    private val ask: (Array<String>) -> Unit = { permissions.launch(it) }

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
        state.connected.wake()
        state.phone.ask = ask
        state.phone.front()
    }

    override fun onDestroy() {
        super.onDestroy()
        if (isFinishing && state.phone.ask === ask) state.phone.ask = null
    }

    override fun onStop() {
        super.onStop()
        state.core.front(false)
    }

    /** An invite or files shared to the app, or a notification that was tapped. */
    private fun take(intent: Intent?) {
        val server = intent?.getStringExtra(EXTRA_SERVER)
        if (server != null) return state.notifier.open(server, intent.getStringExtra(EXTRA_CHANNEL), intent.getStringExtra(EXTRA_MESSAGE))
        val files = intent?.let(::sharedFiles).orEmpty()
        if (files.isNotEmpty()) return state.nav.up(Place.SendTo(files))
        val text = if (intent?.action == Intent.ACTION_SEND) intent.getStringExtra(Intent.EXTRA_TEXT) else intent?.dataString
        if (text != null) state.nav.shared = text.take(4000)
    }

    companion object {
        const val EXTRA_SERVER = "server"
        const val EXTRA_CHANNEL = "channel"
        const val EXTRA_MESSAGE = "message"
    }
}
