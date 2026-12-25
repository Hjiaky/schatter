package de.schatter.android.platform

import android.annotation.SuppressLint
import android.media.AudioFormat
import android.media.AudioRecord
import android.media.MediaRecorder
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.currentCoroutineContext
import kotlinx.coroutines.flow.Flow
import kotlinx.coroutines.flow.conflate
import kotlinx.coroutines.flow.flow
import kotlinx.coroutines.flow.flowOn
import kotlinx.coroutines.isActive
import kotlin.math.PI
import kotlin.math.cos
import kotlin.math.log10
import kotlin.math.max
import kotlin.math.sin
import kotlin.math.sqrt

/** Nothing at all, in dBFS. */
const val SILENT = -100f

/** 20 ms at 48 kHz, as in a call. */
private const val FRAME = 960
private const val RATE = 48_000

/**
 * How loud the microphone is right now, in dBFS, twenty times a second, for the meter in the
 * settings. It records for as long as it is collected and no longer, keeps nothing and sends
 * nothing; the call has a recorder of its own (Sound.kt). Ends when the microphone cannot be
 * had. Ask for the permission first.
 */
@SuppressLint("MissingPermission")
fun micLevel(): Flow<Float> = flow {
    // The source a call uses, so that the level is the one the gate will see.
    val recorder = try {
        AudioRecord(
            MediaRecorder.AudioSource.VOICE_COMMUNICATION, RATE, AudioFormat.CHANNEL_IN_MONO, AudioFormat.ENCODING_PCM_FLOAT,
            max(AudioRecord.getMinBufferSize(RATE, AudioFormat.CHANNEL_IN_MONO, AudioFormat.ENCODING_PCM_FLOAT), FRAME * 4 * 4),
        )
    } catch (_: Exception) {
        return@flow
    }
    try {
        if (recorder.state != AudioRecord.STATE_INITIALIZED) return@flow
        recorder.startRecording()
        val frame = FloatArray(FRAME)
        val meter = Loudness()
        var loudest = SILENT
        var n = 0
        while (currentCoroutineContext().isActive) {
            val read = recorder.read(frame, 0, FRAME, AudioRecord.READ_BLOCKING)
            if (read <= 0) return@flow
            loudest = max(loudest, meter.of(frame, read))
            if (++n % 3 == 0) {
                emit(loudest)
                loudest = SILENT
            }
        }
    } catch (_: IllegalStateException) {
        // Taken away by another app or a call: the flow ends, and the page says so.
    } finally {
        recorder.release()
    }
}.conflate().flowOn(Dispatchers.IO)

/** The loudness of a sound without what lies below a voice: the rumble of a bus says nothing about how loud someone speaks. */
class Loudness {
    // A second-order high-pass at 100 Hz.
    private val w = 2 * PI * 100 / RATE
    private val alpha = sin(w) / sqrt(2.0)
    private val a0 = 1 + alpha
    private val b = (1 + cos(w)) / 2 / a0
    private val a1 = -2 * cos(w) / a0
    private val a2 = (1 - alpha) / a0
    private var x1 = 0.0
    private var x2 = 0.0
    private var y1 = 0.0
    private var y2 = 0.0

    /** The next [n] samples of [frame], in dBFS. */
    fun of(frame: FloatArray, n: Int): Float {
        var sum = 0.0
        for (i in 0 until n) {
            val x = frame[i].toDouble().takeIf { it.isFinite() } ?: 0.0
            val y = b * (x - 2 * x1 + x2) - a1 * y1 - a2 * y2
            x2 = x1; x1 = x
            y2 = y1; y1 = y
            sum += y * y
        }
        return if (sum <= 0) SILENT else max(SILENT.toDouble(), 10 * log10(sum / n)).toFloat()
    }
}
