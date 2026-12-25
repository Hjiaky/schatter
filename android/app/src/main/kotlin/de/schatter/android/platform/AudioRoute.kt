package de.schatter.android.platform

import android.content.BroadcastReceiver
import android.content.Context
import android.content.Intent
import android.content.IntentFilter
import android.media.AudioDeviceCallback
import android.media.AudioDeviceInfo
import android.media.AudioManager
import android.os.Build
import android.os.Handler
import android.os.Looper
import android.util.Log
import androidx.annotation.RequiresApi
import androidx.core.content.ContextCompat
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.StateFlow
import kotlinx.coroutines.flow.asStateFlow

/**
 * A place a call can be heard at, and spoken into. [word] is what it is called, a key of the
 * words; [name] what a Bluetooth device calls itself, empty for the others.
 */
data class Route(val id: Int, val kind: Kind, val name: String = "") {
    enum class Kind(val word: String) {
        SPEAKER("android.route.speaker"),
        EARPIECE("android.route.earpiece"),
        WIRED("android.route.wired"),
        BLUETOOTH("android.route.bluetooth"),
    }

    /** Worn, and so heard by one person alone. */
    val worn: Boolean get() = kind == Kind.WIRED || kind == Kind.BLUETOOTH
}

/**
 * [all]: what there is, empty while there is no call. [used]: where the call is heard now.
 * [wanted]: where it is to be heard; not [used] while Bluetooth is still connecting.
 */
data class Routes(val all: List<Route> = emptyList(), val used: Route? = null, val wanted: Route? = null)

/**
 * Which of the routes a call takes. What the person picked holds until it goes away or until they
 * put on something new, which says more than what they picked before. By itself a call is on what
 * is worn, a cable before Bluetooth (which may be a watch), or on the loudspeaker. When what was
 * worn goes away it is not suddenly heard by the whole train: then the earpiece takes over.
 */
internal class Choice {
    private var all: List<Route>? = null
    private var picked: Int? = null
    /** The loudspeaker or the earpiece, as the person picked last, in this call or one before. */
    private var bare: Route.Kind? = null
    private var tookOff = false
    /** What the phone did not switch to when it was told to; tried again when something changes. */
    private var refused = emptySet<Int>()
    var wanted: Route? = null
        private set

    fun begin() {
        all = null
        picked = null
        tookOff = false
        refused = emptySet()
        wanted = null
    }

    fun devices(now: List<Route>): Route? {
        val before = all
        if (now == before) return wanted
        if (before != null) {
            now.lastOrNull { it.worn && before.none { b -> b.id == it.id } }?.let { picked = it.id }
            if (wanted?.worn == true && now.none { it.id == wanted?.id }) tookOff = true
        }
        all = now
        refused = emptySet()
        return decide()
    }

    fun pick(id: Int): Route? {
        val route = all?.firstOrNull { it.id == id } ?: return wanted
        picked = id
        if (!route.worn) bare = route.kind
        refused = emptySet()
        return decide()
    }

    /** The phone did not take [route]: what to try next. */
    fun refused(route: Route): Route? {
        refused = refused + route.id
        return decide()
    }

    private fun decide(): Route? {
        val can = all.orEmpty().filter { it.id !in refused }
        fun of(kind: Route.Kind) = can.firstOrNull { it.kind == kind }
        wanted = can.firstOrNull { it.id == picked }
            ?: of(Route.Kind.WIRED)
            ?: of(Route.Kind.BLUETOOTH)
            ?: of(bare ?: if (tookOff) Route.Kind.EARPIECE else Route.Kind.SPEAKER)
            ?: can.firstOrNull()
        return wanted
    }
}

/** How a phone is told where a call is heard; Android 12 did it all anew. */
internal interface Switch {
    /** [changed] is called on the main thread, whenever [devices] or [used] may say something else. */
    fun start(changed: () -> Unit)
    fun stop()
    fun devices(): List<Route>
    fun used(): Route?
    /** False if it will not. True is no promise: [used] says when it did. */
    fun use(route: Route): Boolean
}

/** Where the call is heard. Used from the main thread. */
class AudioRoute internal constructor(private val switch: Switch) {
    constructor(context: Context) : this(
        context.getSystemService(AudioManager::class.java).let { if (Build.VERSION.SDK_INT >= 31) NewSwitch(it, ContextCompat.getMainExecutor(context)) else OldSwitch(context, it) },
    )

    private val choice = Choice()
    private var on = false
    private var told: Route? = null

    private val _routes = MutableStateFlow(Routes())
    val routes: StateFlow<Routes> = _routes.asStateFlow()

    /** A call begins; [again] when it was only on hold, and what was picked still holds. */
    fun start(again: Boolean = false) {
        if (on) return
        on = true
        if (!again) choice.begin()
        told = null
        switch.start(::look)
        look()
    }

    fun stop() {
        if (!on) return
        on = false
        switch.stop()
        _routes.value = Routes()
    }

    /** The person picks one of [Routes.all], by its id. */
    fun pick(route: Route) {
        if (!on) return
        choice.pick(route.id)
        // Also when it is the one wanted already: Bluetooth may have failed to connect.
        told = null
        look()
    }

    private fun look() {
        if (!on) return
        val all = switch.devices()
        var to = choice.devices(all)
        while (to != null && to.id != told?.id) {
            told = to
            if (!switch.use(to)) to = choice.refused(to)
        }
        _routes.value = Routes(all, switch.used(), to)
    }
}

private fun AudioDeviceInfo.route(): Route? {
    val kind = when (type) {
        AudioDeviceInfo.TYPE_BUILTIN_SPEAKER -> Route.Kind.SPEAKER
        AudioDeviceInfo.TYPE_BUILTIN_EARPIECE -> Route.Kind.EARPIECE
        AudioDeviceInfo.TYPE_WIRED_HEADSET, AudioDeviceInfo.TYPE_WIRED_HEADPHONES, AudioDeviceInfo.TYPE_LINE_ANALOG,
        AudioDeviceInfo.TYPE_USB_HEADSET, AudioDeviceInfo.TYPE_USB_DEVICE, AudioDeviceInfo.TYPE_USB_ACCESSORY -> Route.Kind.WIRED
        // Not A2DP: that is for music, and has no way back for a voice.
        AudioDeviceInfo.TYPE_BLUETOOTH_SCO, AudioDeviceInfo.TYPE_HEARING_AID,
        AudioDeviceInfo.TYPE_BLE_HEADSET, AudioDeviceInfo.TYPE_BLE_SPEAKER -> Route.Kind.BLUETOOTH
        else -> return null
    }
    // A device names itself, at any length it likes. The phone's own parts are called like the phone.
    val name = if (kind == Route.Kind.BLUETOOTH) productName?.toString().orEmpty().trim().take(60) else ""
    return Route(id, kind, name)
}

/** One of each: a USB headset may be there twice, and Bluetooth as a headset and as low energy. */
private fun Iterable<AudioDeviceInfo>.routes(): List<Route> =
    mapNotNull { it.route() }.distinctBy { it.kind to it.name }.sortedBy { it.kind }

private abstract class Watching(protected val audio: AudioManager) : Switch {
    protected var changed: () -> Unit = {}
    private val devices = object : AudioDeviceCallback() {
        override fun onAudioDevicesAdded(added: Array<out AudioDeviceInfo>) = changed()
        override fun onAudioDevicesRemoved(removed: Array<out AudioDeviceInfo>) = changed()
    }

    override fun start(changed: () -> Unit) {
        this.changed = changed
        audio.registerAudioDeviceCallback(devices, Handler(Looper.getMainLooper()))
    }

    override fun stop() {
        audio.unregisterAudioDeviceCallback(devices)
        changed = {}
    }
}

@RequiresApi(31)
private class NewSwitch(audio: AudioManager, private val main: java.util.concurrent.Executor) : Watching(audio) {
    private val listener = AudioManager.OnCommunicationDeviceChangedListener { changed() }

    override fun start(changed: () -> Unit) {
        super.start(changed)
        audio.addOnCommunicationDeviceChangedListener(main, listener)
    }

    override fun stop() {
        super.stop()
        audio.removeOnCommunicationDeviceChangedListener(listener)
        audio.clearCommunicationDevice()
    }

    override fun devices() = audio.availableCommunicationDevices.routes()

    override fun used(): Route? {
        val now = audio.communicationDevice?.route() ?: return null
        // The list may have the same thing under its other id.
        return devices().firstOrNull { it.id == now.id || (it.kind == now.kind && it.name == now.name) } ?: now
    }

    override fun use(route: Route): Boolean {
        val device = audio.availableCommunicationDevices.firstOrNull { it.id == route.id } ?: return false
        return try {
            audio.setCommunicationDevice(device)
        } catch (e: IllegalArgumentException) {
            // It went away between the two lines.
            Log.w("schatter", "a route is gone", e)
            false
        }
    }
}

/** Android 8 to 11: a loudspeaker that is on or off, and a Bluetooth line that is asked for and comes when it does. */
@Suppress("DEPRECATION")
private class OldSwitch(private val context: Context, audio: AudioManager) : Watching(audio) {
    private var to: Route? = null
    private var sco = false
    private var asked = false

    private val receiver = object : BroadcastReceiver() {
        override fun onReceive(context: Context, intent: Intent) {
            sco = intent.getIntExtra(AudioManager.EXTRA_SCO_AUDIO_STATE, -1) == AudioManager.SCO_AUDIO_STATE_CONNECTED
            audio.isBluetoothScoOn = sco && to?.kind == Route.Kind.BLUETOOTH
            changed()
        }
    }

    override fun start(changed: () -> Unit) {
        super.start(changed)
        // Only the system can send this one.
        context.registerReceiver(receiver, IntentFilter(AudioManager.ACTION_SCO_AUDIO_STATE_UPDATED))
    }

    override fun stop() {
        super.stop()
        context.unregisterReceiver(receiver)
        bluetooth(false)
        audio.isSpeakerphoneOn = false
        to = null
        sco = false
    }

    override fun devices(): List<Route> {
        val all = audio.getDevices(AudioManager.GET_DEVICES_OUTPUTS).asIterable().routes()
        // With a cable in, these phones have no way to the earpiece.
        return if (all.any { it.kind == Route.Kind.WIRED }) all.filter { it.kind != Route.Kind.EARPIECE } else all
    }

    override fun used(): Route? {
        val all = devices()
        fun of(kind: Route.Kind) = all.firstOrNull { it.kind == kind }
        return when {
            to?.kind == Route.Kind.BLUETOOTH && sco -> of(Route.Kind.BLUETOOTH)
            audio.isSpeakerphoneOn -> of(Route.Kind.SPEAKER)
            else -> of(Route.Kind.WIRED) ?: of(Route.Kind.EARPIECE) ?: of(Route.Kind.SPEAKER)
        }
    }

    override fun use(route: Route): Boolean {
        val on = route.kind == Route.Kind.BLUETOOTH
        if (on && !audio.isBluetoothScoAvailableOffCall) return false
        to = route
        audio.isSpeakerphoneOn = route.kind == Route.Kind.SPEAKER
        bluetooth(on)
        return true
    }

    private fun bluetooth(on: Boolean) {
        if (on) {
            asked = true
            audio.startBluetoothSco()
        } else if (asked) {
            asked = false
            audio.isBluetoothScoOn = false
            audio.stopBluetoothSco()
        }
    }
}
