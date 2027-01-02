package de.schatter.android.platform

import android.Manifest
import android.content.Context
import android.content.pm.PackageManager
import android.media.AudioAttributes
import android.media.AudioFormat
import android.media.AudioRecord
import android.media.AudioRouting
import android.media.AudioTrack
import android.media.MediaRecorder
import android.media.audiofx.AcousticEchoCanceler
import android.media.audiofx.AudioEffect
import android.media.audiofx.AutomaticGainControl
import android.media.audiofx.NoiseSuppressor
import android.os.Handler
import android.os.Looper
import android.os.Process
import android.util.Log
import androidx.core.content.ContextCompat
import de.schatter.android.core.Native
import java.util.concurrent.CountDownLatch
import java.util.concurrent.TimeUnit
import java.util.concurrent.atomic.AtomicInteger
import kotlin.concurrent.thread

/** Samples in 20 ms of one channel at 48 kHz: what goes through the door at once (`FRAME` in android/rust/src/voice.rs). */
const val FRAME = 960
private const val RATE = 48_000

/** Where the sound of the call goes in and out; a test brings its own. Called from the threads of the sound. */
interface SoundDoor {
    /** 20 ms of the microphone, one channel. */
    fun mic(samples: FloatArray)
    /** What comes from now on is another microphone. */
    fun newMic()
    /** Fills [out], 20 ms of two channels, with what is to be heard now. */
    fun speaker(out: FloatArray)
}

object NativeSound : SoundDoor {
    override fun mic(samples: FloatArray) = Native.mic(samples)
    override fun newMic() = Native.newMic()
    override fun speaker(out: FloatArray) = Native.speaker(out)
}

/** What the phone itself does to the microphone (the settings of the same names). */
data class MicSettings(val echo: Boolean = true, val noise: Boolean = true)

/** A recorder or a player that is open. */
internal interface Line {
    /** Records into [frame], or plays it, taking as long as it lasts. False: this line is dead. */
    fun pass(frame: FloatArray): Boolean
    /** Makes a [pass] that waits return. The only thing called from another thread. */
    fun halt()
    fun close()
}

/**
 * Keeps a line going on a thread of its own until [end]: opens it, does [turn] with it again and
 * again, and opens another when it died, because a device went away or another app had it.
 */
internal class Pump(
    name: String,
    private val open: () -> Line?,
    private val turn: (Line) -> Boolean,
    /** Told when it could not be had for a while, once each time. It goes on trying. */
    private val stuck: () -> Unit = {},
) {
    private val ended = CountDownLatch(1)
    private val going get() = ended.count != 0L
    @Volatile private var line: Line? = null

    private val runner = thread(name = name, isDaemon = true) {
        try {
            Process.setThreadPriority(Process.THREAD_PRIORITY_URGENT_AUDIO)
        } catch (_: SecurityException) {
            // Then at the priority there is.
        }
        run()
    }

    /** Does not wait: the thread lets go of its line and is gone in a moment. */
    fun end() {
        ended.countDown()
        line?.halt()
    }

    internal fun join(millis: Long): Boolean {
        runner.join(millis)
        return !runner.isAlive
    }

    private fun run() {
        var failed = 0
        while (going) {
            val turns = try {
                open()?.let(::use) ?: 0
            } catch (e: RuntimeException) {
                // A phone's sound fails in ways of its own, and none of them may end the app.
                Log.w("schatter", "the sound failed", e)
                0
            }
            if (!going) return
            // One that worked for a second broke now; one that never did is not tried in a hurry.
            failed = if (turns >= SECOND) 1 else failed + 1
            if (failed == STUCK) stuck()
            ended.await(minOf(50L shl minOf(failed, 6), 2000L), TimeUnit.MILLISECONDS)
        }
    }

    private fun use(l: Line): Int {
        var turns = 0
        line = l
        try {
            var since = System.nanoTime()
            // [end] either saw the line and halts it, or was first and is seen here.
            while (going && turn(l)) {
                turns++
                if (turns % SECOND == 0) {
                    // A line that does not wait for the sound (some do not after their device went)
                    // would keep a core busy: what comes twice as fast as it lasts is held up.
                    val took = (System.nanoTime() - since) / 1_000_000
                    if (took < 500) ended.await(1000 - took, TimeUnit.MILLISECONDS)
                    since = System.nanoTime()
                }
            }
        } finally {
            line = null
            l.close()
        }
        return turns
    }

    private companion object {
        /** Turns in a second. */
        const val SECOND = 50
        const val STUCK = 5
    }
}

/**
 * The sound of a call: what the phone records goes to [door], and what the door has is played.
 * One thread for each, from [start] to [stop].
 */
class Sound(private val context: Context, private val door: SoundDoor = NativeSound) {
    private var recorder: Pump? = null
    private var player: Pump? = null

    /** The microphone recorded last: a new [AudioRecord], as after an unmute, can be the same one. */
    private val microphone = AtomicInteger()

    /** May change while it records. */
    @Volatile var settings = MicSettings()

    /** Called from the recorder's thread when no microphone could be had for a while. */
    var onNoMic: () -> Unit = {}

    val recording: Boolean get() = recorder != null
    val playing: Boolean get() = player != null

    /** Plays, and records if [mic]; may be called again when that changed. */
    fun start(mic: Boolean) {
        if (player == null) {
            val out = FloatArray(FRAME * 2)
            player = Pump("schatter-player", ::openPlayer, { line ->
                door.speaker(out)
                line.pass(out)
            })
        }
        if (mic && recorder == null) {
            val frame = FloatArray(FRAME)
            recorder = Pump("schatter-recorder", ::openRecorder, { line -> line.pass(frame).also { if (it) door.mic(frame) } }, { onNoMic() })
        } else if (!mic) {
            recorder?.end()
            recorder = null
        }
    }

    fun stop() {
        recorder?.end()
        player?.end()
        recorder = null
        player = null
    }

    private fun openRecorder(): Line? {
        if (ContextCompat.checkSelfPermission(context, Manifest.permission.RECORD_AUDIO) != PackageManager.PERMISSION_GRANTED) return null
        val least = AudioRecord.getMinBufferSize(RATE, AudioFormat.CHANNEL_IN_MONO, AudioFormat.ENCODING_PCM_FLOAT)
        val record = AudioRecord.Builder()
            .setAudioSource(MediaRecorder.AudioSource.VOICE_COMMUNICATION)
            .setAudioFormat(format(AudioFormat.CHANNEL_IN_MONO))
            .setBufferSizeInBytes(maxOf(least, FRAME * Float.SIZE_BYTES * 4))
            .build()
        return opened(record::release) {
            if (record.state != AudioRecord.STATE_INITIALIZED) return@opened null
            record.addOnRoutingChangedListener({ r: AudioRouting ->
                val now = r.routedDevice?.id
                if (now != null && microphone.getAndSet(now) != now) door.newMic()
            }, Handler(Looper.getMainLooper()))
            record.startRecording()
            // Another app has it, one that may not share it.
            if (record.recordingState != AudioRecord.RECORDSTATE_RECORDING) null else Recorder(record) { settings }
        }
    }

    private fun openPlayer(): Line? {
        val least = AudioTrack.getMinBufferSize(RATE, AudioFormat.CHANNEL_OUT_STEREO, AudioFormat.ENCODING_PCM_FLOAT)
        val track = AudioTrack.Builder()
            .setAudioAttributes(CallAudio)
            .setAudioFormat(format(AudioFormat.CHANNEL_OUT_STEREO))
            .setTransferMode(AudioTrack.MODE_STREAM)
            .setPerformanceMode(AudioTrack.PERFORMANCE_MODE_LOW_LATENCY)
            .setBufferSizeInBytes(maxOf(least, FRAME * 2 * Float.SIZE_BYTES * 2))
            .build()
        return opened(track::release) {
            if (track.state != AudioTrack.STATE_INITIALIZED) return@opened null
            track.play()
            Player(track)
        }
    }

    private fun format(channels: Int) =
        AudioFormat.Builder().setSampleRate(RATE).setEncoding(AudioFormat.ENCODING_PCM_FLOAT).setChannelMask(channels).build()

    /** The line [make] makes; what it is made of is let go if there is none. */
    private inline fun opened(release: () -> Unit, make: () -> Line?): Line? {
        var line: Line? = null
        try {
            line = make()
        } finally {
            if (line == null) release()
        }
        return line
    }
}

/** How the call's sound is known to the phone: loud by the volume of calls, and on their way out. */
internal val CallAudio: AudioAttributes by lazy {
    AudioAttributes.Builder().setUsage(AudioAttributes.USAGE_VOICE_COMMUNICATION).setContentType(AudioAttributes.CONTENT_TYPE_SPEECH).build()
}

/** Does [step] until all of [size] is done; false when a step does nothing, or says that it failed. */
internal inline fun whole(size: Int, step: (from: Int, left: Int) -> Int): Boolean {
    var done = 0
    while (done < size) {
        val n = step(done, size - done)
        if (n <= 0) return false
        done += n
    }
    return true
}

private class Recorder(private val record: AudioRecord, private val wanted: () -> MicSettings) : Line {
    private val echo = effect { if (AcousticEchoCanceler.isAvailable()) AcousticEchoCanceler.create(record.audioSessionId) else null }
    private val noise = effect { if (NoiseSuppressor.isAvailable()) NoiseSuppressor.create(record.audioSessionId) else null }
    // Off, where the phone would do it by itself: it would raise a voice from the next room to the
    // level of one's own before the gate hears it. The gate raises what it lets through.
    private val gain = effect { if (AutomaticGainControl.isAvailable()) AutomaticGainControl.create(record.audioSessionId) else null }
        .also { it?.turn(false) }
    private var set: MicSettings? = null

    /** Null where the phone has none, or says that it has and then does not give it. */
    private fun <T : AudioEffect> effect(make: () -> T?): T? = try {
        make()
    } catch (_: RuntimeException) {
        null
    }

    private fun AudioEffect.turn(on: Boolean) {
        try {
            enabled = on
        } catch (_: IllegalStateException) {
            // The phone took it back; the call goes on without.
        }
    }

    override fun pass(frame: FloatArray): Boolean {
        val now = wanted()
        if (now != set) {
            echo?.turn(now.echo)
            noise?.turn(now.noise)
            set = now
        }
        return whole(frame.size) { from, left -> record.read(frame, from, left, AudioRecord.READ_BLOCKING) }
    }

    override fun halt() = try {
        record.stop()
    } catch (_: IllegalStateException) {
        // Already let go.
    }

    override fun close() {
        listOfNotNull(echo, noise, gain).forEach(AudioEffect::release)
        halt()
        record.release()
    }
}

private class Player(private val track: AudioTrack) : Line {
    override fun pass(frame: FloatArray) = whole(frame.size) { from, left -> track.write(frame, from, left, AudioTrack.WRITE_BLOCKING) }

    override fun halt() = try {
        // What is still in it is not to be heard after the call.
        track.pause()
        track.flush()
    } catch (_: IllegalStateException) {
        // Already let go.
    }

    override fun close() {
        halt()
        track.release()
    }
}
