package de.schatter.android.platform

import de.schatter.android.ui.theme.Accent
import kotlinx.serialization.Serializable

/**
 * What the person chose, named and with defaults as in the web client
 * (client/src/lib/settings.svelte.ts). A field needs a default: what was kept before does not have it.
 */
@Serializable
data class Settings(
    /** An id of the themes, or `system`. */
    val theme: String = "system",
    val accent: Accent? = null,
    val faces: Boolean = true,
    val lessMotion: Boolean = false,
    /** `en`, `de` or `system`. */
    val language: String = "system",
    /** `vad`: only while speaking. `open`: always. `ptt`: while the button is held. */
    val mode: String = "vad",
    /** The level in dBFS above which the microphone counts as speech, and for how many milliseconds it stays open after it. */
    val gateThreshold: Float = -45f,
    val gateHold: Int = 300,
    val echoCancellation: Boolean = true,
    val noiseSuppression: Boolean = true,
    val autoGainControl: Boolean = true,
    val joinMuted: Boolean = false,
    val volumes: Map<String, Float> = emptyMap(),
    val screenVolumes: Map<String, Float> = emptyMap(),
    val sounds: Boolean = true,
    val cueVolume: Float = 0.6f,
    val soundVolume: Float = 0.6f,
    val notifications: Boolean = true,
    val notifyPreview: Boolean = true,
    val notifyReactions: Boolean = false,
    val dnd: Boolean = false,
    /** Keep the connections while the app is closed (platform/Connected.kt). */
    val stayConnected: Boolean = false,
    val stripLocation: Boolean = true,
    /** The members beside the chat are folded away (a wide window; a narrow one has them in a drawer). */
    val membersFolded: Boolean = false,
    /** The server's picture above the channels is folded away. */
    val bannerFolded: Boolean = false,
    val dmsFolded: Boolean = false,
    val archiveFolded: Boolean = true,
) {
    /** What of the microphone is sent, as the core takes it. */
    data class Gate(val mode: String, val suppress: Boolean, val threshold: Float, val hold: Int, val level: Boolean)

    val gate: Gate
        get() = Gate(
            mode = when (mode) { "open" -> "open"; "ptt" -> "push"; else -> "voice" },
            suppress = noiseSuppression,
            threshold = gateThreshold.coerceIn(GATE_MIN, GATE_MAX),
            hold = gateHold.coerceIn(HOLD_MIN, HOLD_MAX),
            level = autoGainControl,
        )

    companion object {
        /** The range of the threshold in dBFS; the level meter has the same scale. */
        const val GATE_MIN = -70f
        const val GATE_MAX = -10f
        const val HOLD_MIN = 100
        const val HOLD_MAX = 1500
    }
}
