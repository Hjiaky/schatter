package de.schatter.android.core

import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.flow.MutableSharedFlow
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.SharedFlow
import kotlinx.coroutines.flow.StateFlow
import kotlinx.coroutines.flow.asSharedFlow
import kotlinx.coroutines.flow.asStateFlow
import kotlinx.coroutines.flow.combine
import kotlinx.coroutines.flow.distinctUntilChanged
import kotlinx.coroutines.launch
import kotlinx.serialization.json.JsonObject
import kotlinx.serialization.json.put

/** The tones of a call, and the knock of a poke (`cue` in client/src/lib/voice.svelte.ts). */
enum class Tone {
    JOIN, LEAVE,
    /** Someone shares their screen. */
    STREAM,
    POKE, MUTE, UNMUTE, DEAFEN, UNDEAFEN;

    val wire = name.lowercase()
}

/** What sounds beside the voices: the soundboard, and tones through the call (android/rust/src/sounds.rs). */
class Sounds internal constructor(private val core: Core) {
    private val _playing = MutableStateFlow<String?>(null)
    /** The [key] of the sound that plays or is on its way. */
    val playing: StateFlow<String?> = _playing.asStateFlow()

    private val _failed = MutableSharedFlow<String>(extraBufferCapacity = 8)
    /** A sound that could not be played, by its key. */
    val failed: SharedFlow<String> = _failed.asSharedFlow()

    internal fun take(u: JsonObject) {
        val key = u.text("key")
        when (u.text("t")) {
            "playing" -> _playing.value = key
            "failed" -> if (key != null) _failed.tryEmit(key)
        }
    }

    /** What a sound of a server is called here; its file's hash is all it is. */
    fun key(server: String, sound: Sound) = "$server ${sound.file}"

    /** Plays a server's sound, or stops it if it is the one that plays. */
    fun play(server: String, sound: Sound, volume: Float) = core.send("sounds", "play") {
        put("key", key(server, sound)); put("server", server); put("file", sound.file); put("volume", volume)
    }

    /** The same for a file of the app's own, which is its own key. */
    fun play(path: String, volume: Float) = core.send("sounds", "play") { put("key", path); put("path", path); put("volume", volume) }

    fun stop() = core.send("sounds", "stop")

    /** 0 to 1, for the others and oneself; what plays takes it at once. */
    fun volume(volume: Float) = core.send("sounds", "volume") { put("volume", volume) }

    /** A sound is gone: it stops, and is not kept. */
    fun forget(key: String) = core.send("sounds", "forget") { put("key", key) }

    /** A tone through the call one is in, heard here only. */
    fun tone(tone: Tone, volume: Float) = core.send("sounds", "tone") { put("tone", tone.wire); put("volume", volume) }

    /** Nobody hears one in this call: the channel lets one only listen, or a moderator muted one. */
    fun silenced(call: CallState, server: Server): Boolean {
        val v = server.voice[server.me?.id] ?: return false
        return call.server == server.address && v.channel == call.channel &&
            (v.listenOnly || v.gagged || !server.can("speak", call.channel))
    }

    /** Whether the soundboard of [server] can play: one is in a call there, and heard. */
    fun canPlay(call: CallState, server: Server): Boolean =
        call.status == CallStatus.CONNECTED && call.server == server.address && !silenced(call, server)

    /** A sound ends with the call, and when nobody hears one any more. */
    internal fun watch(scope: CoroutineScope) = scope.launch {
        combine(core.call, core.servers, playing) { call, servers, key ->
            key != null && servers.none { canPlay(call, it) }
        }.distinctUntilChanged().collect { unheard -> if (unheard) stop() }
    }
}
