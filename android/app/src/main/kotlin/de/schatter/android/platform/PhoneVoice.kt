package de.schatter.android.platform

import android.Manifest
import android.annotation.SuppressLint
import android.content.Context
import android.content.Intent
import android.content.pm.PackageManager
import android.media.AudioFocusRequest
import android.media.AudioManager
import android.os.Build
import android.os.PowerManager
import android.util.Log
import androidx.core.content.ContextCompat
import de.schatter.android.core.CallState
import de.schatter.android.core.Core
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Job
import kotlinx.coroutines.delay
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.StateFlow
import kotlinx.coroutines.flow.asStateFlow
import kotlinx.coroutines.flow.combine
import kotlinx.coroutines.flow.distinctUntilChanged
import kotlinx.coroutines.flow.map
import kotlinx.coroutines.launch

/**
 * What the phone does for a call: the microphone's permission, sound in and out, where it is
 * heard, other calls on the phone, the screen at the ear, and the service that keeps it going
 * ([VoiceService]). All of it follows [Core.call]: whoever joins and leaves needs to say nothing
 * here. Used from the main thread.
 */
class PhoneVoice(
    private val context: Context,
    internal val core: Core,
    internal val settings: StateFlow<Settings>,
    private val scope: CoroutineScope,
    door: SoundDoor = NativeSound,
    private val route: AudioRoute = AudioRoute(context),
    private val remark: (String) -> Unit = {},
) {
    private val audio = context.getSystemService(AudioManager::class.java)
    private val sound = Sound(context, door)

    /** What the call can be heard at, and where it is heard; empty while there is none. */
    val routes: StateFlow<Routes> = route.routes

    private val _held = MutableStateFlow(false)
    /** The call waits: the phone rings, or is used for another call. To the others one is deafened. */
    val held: StateFlow<Boolean> = _held.asStateFlow()

    internal val ear = context.getSystemService(PowerManager::class.java)
        .takeIf { it.isWakeLockLevelSupported(PowerManager.PROXIMITY_SCREEN_OFF_WAKE_LOCK) }
        ?.newWakeLock(PowerManager.PROXIMITY_SCREEN_OFF_WAKE_LOCK, "schatter:ear")?.apply { setReferenceCounted(false) }
    private val awake = context.getSystemService(PowerManager::class.java)
        .newWakeLock(PowerManager.PARTIAL_WAKE_LOCK, "schatter:call").apply { setReferenceCounted(false) }

    /** In a call, as far as the phone knows. */
    private var on = false
    /** Sound goes in and out: [on] and not [held]. */
    private var live = false
    /** It did before, in this call. */
    private var lived = false
    private var watch: Job? = null

    init {
        current = this
        sound.onNoMic = { scope.launch { if (live) remark(if (hasMicrophone()) "voice.media.inUse" else "voice.media.noDevice") } }
        scope.launch { core.call.collect(::follow) }
        scope.launch {
            settings.map { MicSettings(it.echoCancellation, it.noiseSuppression, it.autoGainControl) }.distinctUntilChanged().collect { sound.settings = it }
        }
        scope.launch {
            // What of the microphone is sent is the core's to decide, and it is told with every call.
            combine(core.call.map { it.on }, settings.map { Triple(it.mode, it.noiseSuppression, it.gateThreshold) }) { on, gate -> gate.takeIf { on } }
                .distinctUntilChanged().collect { gate ->
                    val (mode, suppress, threshold) = gate ?: return@collect
                    core.voice.gate(when (mode) { "open" -> "open"; "ptt" -> "push"; else -> "voice" }, suppress, threshold)
                }
        }
        scope.launch { routes.collect { atEar() } }
    }

    // ------------------------------------------------------------ joining

    /** Shows the system's question for these permissions; set while there is a screen to ask on. It ends in [answered]. */
    var ask: ((Array<String>) -> Unit)? = null
        set(value) {
            field = value
            // The screen is gone, and the question with it.
            if (value == null) waiting = null
        }
    private var waiting: (() -> Unit)? = null

    val mayRecord: Boolean get() = allowed(Manifest.permission.RECORD_AUDIO)

    private fun allowed(permission: String) = ContextCompat.checkSelfPermission(context, permission) == PackageManager.PERMISSION_GRANTED
    private fun hasMicrophone() = context.packageManager.hasSystemFeature(PackageManager.FEATURE_MICROPHONE)

    /**
     * Joins a voice channel, asking for the microphone first if one may speak there. Without it
     * one listens, muted, so that nobody waits for an answer.
     */
    fun join(server: String, channel: String) {
        val now = core.call.value
        if (now.on && now.server == server && now.channel == channel) return
        val join = {
            val call = core.call.value
            core.voice.join(server, channel, muted = !mayRecord || call.muted || (!call.on && settings.value.joinMuted))
        }
        if (core.server(server)?.can("speak", channel) == false) join() else withMicrophone(join)
    }

    /** Mutes, or unmutes: then the microphone is asked for if it is not allowed yet, and a call on hold comes back. */
    fun mute(on: Boolean) {
        if (on) return core.voice.mute(true)
        withMicrophone {
            if (!mayRecord) return@withMicrophone
            comeBack()
            core.voice.mute(false)
        }
    }

    private fun withMicrophone(then: () -> Unit) {
        val ask = ask
        if (mayRecord || ask == null) return then()
        val asked = waiting != null
        waiting = then
        // It is on the screen already, and a second one would be taken for a no.
        if (asked) return
        ask(
            buildList {
                add(Manifest.permission.RECORD_AUDIO)
                // The notification of the call is where it is muted and left from outside the app.
                if (Build.VERSION.SDK_INT >= 33 && !allowed(Manifest.permission.POST_NOTIFICATIONS)) add(Manifest.permission.POST_NOTIFICATIONS)
            }.toTypedArray(),
        )
    }

    /** The question was answered, whichever way. */
    fun answered() {
        val then = waiting ?: return
        waiting = null
        if (!mayRecord) remark("android.voice.noMic")
        then()
        if (live) {
            sound.start(mayRecord)
            keep()
        }
    }

    /** Hears the call at one of [Routes.all]. */
    fun pick(to: Route) = route.pick(to)

    /** The app is on the screen: what a phone refuses to an app that is not is asked for again. */
    fun front() {
        if (on) keep()
    }

    // ----------------------------------------------------------- the call

    private fun follow(call: CallState) {
        if (call.on != on) {
            on = call.on
            if (on) begin() else end()
        } else if (_held.value) {
            if (call.deafened) heardDeaf = true
            // The person wants to hear again before the phone gave the call back.
            else if (heardDeaf) comeBack()
        }
    }

    // It lasts as long as the call, however long that is.
    @SuppressLint("WakelockTimeout")
    private fun begin() {
        keep()
        awake.acquire()
        lived = false
        busy = phoneBusy()
        focus()
        watch = scope.launch {
            while (true) {
                delay(1000)
                val now = phoneBusy()
                if (now == busy) continue
                busy = now
                // Whoever phoned may have taken the sound for good.
                if (!now) focus()
                settle()
            }
        }
        settle()
    }

    private fun end() {
        watch?.cancel()
        watch = null
        close()
        giveBack()
        _held.value = false
        audio.abandonAudioFocusRequest(request)
        awake.release()
        context.stopService(Intent(context, VoiceService::class.java))
    }

    private fun keep() {
        try {
            // Not startForegroundService: that ends the app if the service then may not come to the front.
            context.startService(Intent(context, VoiceService::class.java))
        } catch (e: RuntimeException) {
            // The app is not on the screen. The call goes on for as long as the phone lets it; see [front].
            Log.w("schatter", "the service of the call may not start", e)
        }
    }

    /** Ends what the phone does for a call, if there is one. Nothing is followed any more once the scope is gone. */
    fun stop() {
        if (on) {
            on = false
            end()
        }
        if (current === this) current = null
    }

    // ------------------------------------------- other calls on the phone

    /** Another app has the sound for a while: it rings, or records. */
    private var away = false
    /** The phone rings or is in a call. Focus alone does not tell: music that began during the call has it then. */
    private var busy = false
    /** Whether one was muted before the hold, which deafened; null where one was deafened anyway. */
    private var mutedBefore: Boolean? = null
    private var heardDeaf = false

    private val request: AudioFocusRequest by lazy {
        // "Transient", so that music comes back by itself after the call.
        AudioFocusRequest.Builder(AudioManager.AUDIOFOCUS_GAIN_TRANSIENT)
            .setAudioAttributes(CallAudio)
            .setAcceptsDelayedFocusGain(true)
            .setOnAudioFocusChangeListener { change ->
                when (change) {
                    AudioManager.AUDIOFOCUS_LOSS_TRANSIENT -> away = true
                    // Gone for good is music or a film the person started: heard beside the call.
                    AudioManager.AUDIOFOCUS_GAIN, AudioManager.AUDIOFOCUS_GAIN_TRANSIENT, AudioManager.AUDIOFOCUS_LOSS -> away = false
                }
                settle()
            }.build()
    }

    /** Whether the phone itself is in a call; its own app's, not one like this. */
    private fun phoneBusy() = when (audio.mode) {
        AudioManager.MODE_IN_CALL, AudioManager.MODE_RINGTONE, AudioManager.MODE_CALL_SCREENING -> true
        else -> false
    }

    private fun focus() {
        // Delayed: someone has it who does not share, and it is told when it is free.
        away = audio.requestAudioFocus(request) == AudioManager.AUDIOFOCUS_REQUEST_DELAYED
    }

    /** The person wants the call now: takes the sound back. A phone that is still in a call takes it again. */
    private fun comeBack() {
        if (!on || !_held.value) return
        focus()
        away = false
        busy = false
        settle()
    }

    private fun settle() {
        val hold = away || busy
        if (!on || (hold == _held.value && live == !hold)) return
        if (hold) {
            close()
            _held.value = true
            heardDeaf = core.call.value.deafened
            if (!core.call.value.deafened) {
                mutedBefore = core.call.value.muted
                core.voice.deafen(true)
            }
        } else {
            _held.value = false
            open()
            giveBack()
        }
    }

    private fun giveBack() {
        val muted = mutedBefore ?: return
        mutedBefore = null
        core.voice.deafen(false)
        core.voice.mute(muted)
    }

    private fun open() {
        live = true
        audio.mode = AudioManager.MODE_IN_COMMUNICATION
        route.start(again = lived)
        lived = true
        sound.start(mayRecord)
        atEar()
    }

    private fun close() {
        if (!live) return
        live = false
        sound.stop()
        route.stop()
        atEar()
        audio.mode = AudioManager.MODE_NORMAL
    }

    /** With the phone at the ear the screen goes off, so that a cheek presses nothing. */
    @SuppressLint("WakelockTimeout", "Wakelock")
    private fun atEar() {
        val lock = ear ?: return
        if (live && routes.value.used?.kind == Route.Kind.EARPIECE) lock.acquire()
        // Comes back on once the phone is away from the ear, not against it.
        else if (lock.isHeld) lock.release(PowerManager.RELEASE_FLAG_WAIT_FOR_NO_PROXIMITY)
    }

    companion object {
        /**
         * For [VoiceService], which the system makes. Null in a process that has no app in it yet,
         * and then there is no call. Its context is the application's, which lasts as long.
         */
        @SuppressLint("StaticFieldLeak")
        internal var current: PhoneVoice? = null
            private set
    }
}
