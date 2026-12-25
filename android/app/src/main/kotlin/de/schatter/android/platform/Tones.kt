package de.schatter.android.platform

import android.media.AudioAttributes
import android.media.AudioFormat
import android.media.AudioTrack
import android.os.SystemClock
import android.util.Log
import de.schatter.android.core.CallState
import de.schatter.android.core.CallStatus
import de.schatter.android.core.Core
import de.schatter.android.core.Server
import de.schatter.android.core.Tone
import de.schatter.android.core.text
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.delay
import kotlinx.coroutines.flow.StateFlow
import kotlinx.coroutines.flow.combine
import kotlinx.coroutines.launch

/**
 * Short tones for what happens in the call (someone joins, leaves, shares their screen, one's own
 * microphone and sound go off and on) and for a poke, as the web client plays them (`cue` in
 * client/src/lib/voice.svelte.ts). They are made in the core. While in a call they are heard
 * through it, else as a notification is, so that a silenced phone keeps still.
 */
class Tones(
    private val core: Core,
    private val settings: StateFlow<Settings>,
    private val scope: CoroutineScope,
    /** Whether a poke is told by a notification, which has a sound of its own. */
    private val told: () -> Boolean = { false },
    private val ring: suspend (ShortArray) -> Unit = ::ring,
) {
    /** Plays one, unless tones are off or nothing is to disturb. */
    fun play(tone: Tone) {
        val s = settings.value
        if (!s.sounds || s.dnd) return
        if (core.call.value.on) core.sounds.tone(tone, s.cueVolume)
        else scope.launch(Dispatchers.Default) { core.tone(tone, s.cueVolume)?.let { ring(it) } }
    }

    fun watch() {
        scope.launch {
            val heard = Heard()
            combine(core.call, core.servers) { call, servers -> call to servers.firstOrNull { it.address == call.server } }
                .collect { (call, server) -> heard.next(call, server).forEach(::play) }
        }
        scope.launch {
            var last: Long? = null
            core.frames.collect { f ->
                if (f.t != "poke" || told() || f.frame.text("from") in core.server(f.server)?.blocked.orEmpty()) return@collect
                // Each is shown; heard is one every other second, however many a server passes on.
                val now = SystemClock.elapsedRealtime()
                if (last.let { it == null || now - it >= POKE_EVERY }) {
                    last = now
                    play(Tone.POKE)
                }
            }
        }
    }

    private companion object {
        const val POKE_EVERY = 2000L
    }
}

/** Which tones a change of the call and of who is in its channel asks for. */
internal class Heard {
    private var call = CallState()
    /** This call was connected, and said so. */
    private var announced = false
    /** Who else is in the channel, and whether they share; null until it is known. */
    private var others: Map<String, Boolean>? = null
    /** The server was there when they were last looked at. */
    private var ready = false

    fun next(now: CallState, server: Server?): Set<Tone> {
        val before = call
        call = now
        val tones = LinkedHashSet<Tone>()
        val same = before.on && now.on && before.server == now.server && before.channel == now.channel
        if (!same) {
            // Left by the person while it was connected, or ended by the server.
            if (announced && !now.on && (before.status == CallStatus.CONNECTED || now.why != null)) tones += Tone.LEAVE
            announced = false
            others = null
        }
        if (now.status == CallStatus.CONNECTED && !announced) {
            announced = true
            tones += Tone.JOIN
        }
        if (before.on && now.on) {
            if (now.deafened != before.deafened) tones += if (now.deafened) Tone.DEAFEN else Tone.UNDEAFEN
            else if (now.muted != before.muted) tones += if (now.muted) Tone.MUTE else Tone.UNMUTE
        }
        // While the server is away nobody comes or goes, and what it says when it is back is no news.
        val there = server?.takeIf { now.on }?.voice?.values
            ?.filter { it.channel == now.channel && it.user != server.me?.id }?.associate { it.user to it.screen }
        val was = others
        if (was != null && there != null && ready && server.ready) {
            if (there.keys.any { it !in was }) tones += Tone.JOIN
            if (was.keys.any { it !in there }) tones += Tone.LEAVE
            if (there.any { (user, shares) -> shares && was[user] == false }) tones += Tone.STREAM
        }
        others = there
        ready = server?.ready == true
        return tones
    }
}

/** Plays samples the way a notification sounds, and is done when they are over. */
private suspend fun ring(samples: ShortArray) {
    val track = try {
        AudioTrack.Builder()
            .setAudioAttributes(
                AudioAttributes.Builder().setUsage(AudioAttributes.USAGE_NOTIFICATION)
                    .setContentType(AudioAttributes.CONTENT_TYPE_SONIFICATION).build(),
            )
            .setAudioFormat(
                AudioFormat.Builder().setEncoding(AudioFormat.ENCODING_PCM_16BIT).setSampleRate(48_000)
                    .setChannelMask(AudioFormat.CHANNEL_OUT_MONO).build(),
            )
            .setTransferMode(AudioTrack.MODE_STATIC).setBufferSizeInBytes(samples.size * 2).build()
    } catch (e: Exception) {
        // A phone out of tracks: a tone is not worth more than this line.
        Log.w("schatter", "no tone", e)
        return
    }
    try {
        track.write(samples, 0, samples.size)
        track.play()
        delay(samples.size / 48L + 200)
    } catch (e: IllegalStateException) {
        Log.w("schatter", "no tone", e)
    } finally {
        track.release()
    }
}
