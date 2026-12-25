package de.schatter.android.ui.voice

import de.schatter.android.AppState
import de.schatter.android.platform.Settings
import kotlinx.coroutines.flow.combine
import kotlinx.coroutines.flow.distinctUntilChanged

/** As loud as anybody can be made. */
const val MAX_VOLUME = 2f

/** How loud someone is to be: 1 as they are. */
fun Settings.volumeOf(user: String): Float = (volumes[user] ?: 1f).coerceIn(0f, MAX_VOLUME)

/** Keeps how loud someone is to be; the call follows ([keepVolumes]). */
fun AppState.setVolume(user: String, gain: Float) = store.set {
    val to = gain.coerceIn(0f, MAX_VOLUME)
    // As they are is what holds for whoever is not in the list.
    it.copy(volumes = if (to == 1f) it.volumes - user else it.volumes + (user to to))
}

/**
 * Tells the core how loud everyone in the call is to be, as the person chose it: at the start of
 * a call, for whoever comes later, and when it is changed. The core knows nothing of it by itself.
 */
suspend fun AppState.keepVolumes() {
    var place: Pair<String, String>? = null
    var told = emptyMap<String, Float>()
    combine(core.call, core.servers, store.settings) { call, servers, settings ->
        if (!call.on) null else {
            val folk = servers.firstOrNull { it.address == call.server }?.voice?.values.orEmpty().filter { it.channel == call.channel }
            (call.server to call.channel) to folk.associate { it.user to settings.volumeOf(it.user) }
        }
    }.distinctUntilChanged().collect { now ->
        if (now?.first != place) told = emptyMap()
        place = now?.first
        for ((user, gain) in now?.second.orEmpty()) if ((told[user] ?: 1f) != gain) {
            core.voice.volume(user, gain)
            told = told + (user to gain)
        }
    }
}
